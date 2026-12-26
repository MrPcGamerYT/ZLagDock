//! The battery, for the battery widget and the tray's battery panel: charge, whether it charges,
//! time left / to full, the power it draws, energy saver, Windows 11's power mode (read and set),
//! uptime, and the processes using the most CPU now (what drains it: Windows' own per-app energy
//! numbers need admin), each with its exe and a readable name. `battery` is a few quick calls;
//! `top_apps` reads performance counters (~10 ms or more): call both from a worker thread.
use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::{Mutex, OnceLock};
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::Performance::*;
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::System::Threading::{OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW};
use windows::core::{GUID, HSTRING, PWSTR, s, w};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Battery {
    /// False on a PC without one (the rest is then empty).
    pub present: bool,
    pub pct: u8,
    pub plugged: bool,
    pub charging: bool,
    /// Seconds left on battery (None: plugged in, or Windows doesn't know yet).
    pub left: Option<u32>,
    /// Seconds until full while charging (None: unknown).
    pub to_full: Option<u32>,
    /// Power in mW: positive while charging, negative on battery, 0 unknown.
    pub rate: i32,
    /// Energy saver is on.
    pub saver: bool,
    /// Seconds since Windows started.
    pub uptime: u64,
    /// Windows 11's power mode (None: not available, e.g. with a custom power plan).
    pub mode: Option<PowerMode>,
}

/// Settings › System › Power › Power mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PowerMode {
    Efficiency,
    Balanced,
    Performance,
}

impl PowerMode {
    pub const ALL: [PowerMode; 3] = [PowerMode::Efficiency, PowerMode::Balanced, PowerMode::Performance];

    /// The power overlay Windows applies for it (Balanced is "no overlay").
    fn guid(self) -> GUID {
        match self {
            PowerMode::Efficiency => GUID::from_u128(0x961cc777_2547_4f9d_8174_7d86181b8a7a),
            PowerMode::Balanced => GUID::zeroed(),
            PowerMode::Performance => GUID::from_u128(0xded574b5_45a0_4f42_8737_46345c09c238),
        }
    }

    fn of(g: GUID) -> Option<PowerMode> {
        // Windows' third built-in overlay (Windows 10's slider used it on the battery end): the
        // efficient side too.
        if g == GUID::from_u128(0x3af9b8d9_7c97_431d_ad78_34a8bfea439f) {
            return Some(PowerMode::Efficiency);
        }
        PowerMode::ALL.into_iter().find(|m| m.guid() == g)
    }
}

/// SYSTEM_BATTERY_STATE (ntpoapi.h), as CallNtPowerInformation fills it: 32 bytes.
#[repr(C)]
#[derive(Default)]
#[allow(dead_code)] // the layout needs every field; only some are read
struct BatteryState {
    ac_on_line: u8,
    present: u8,
    charging: u8,
    discharging: u8,
    spare: [u8; 3],
    tag: u8,
    max_capacity: u32,
    remaining: u32,
    /// mW; signed: negative while discharging.
    rate: i32,
    estimated_time: u32,
    alert1: u32,
    alert2: u32,
}

const SYSTEM_BATTERY_STATE: i32 = 5;
/// "Unknown" in SYSTEM_POWER_STATUS / SYSTEM_BATTERY_STATE times.
const UNKNOWN: u32 = u32::MAX;

// powrprof.dll's CallNtPowerInformation, declared here (raw-dylib: no import library needed).
#[link(name = "powrprof", kind = "raw-dylib")]
unsafe extern "system" {
    #[link_name = "CallNtPowerInformation"]
    fn nt_power_information(level: i32, input: *const c_void, input_len: u32, output: *mut c_void, output_len: u32) -> i32;
}

type GetOverlay = unsafe extern "system" fn(*mut GUID) -> u32;
/// The GUID goes by value (x64 passes it by reference anyway; ARM64 in registers).
type SetOverlay = unsafe extern "system" fn(GUID) -> u32;

/// The power mode functions Windows' own Settings calls (not in the SDK headers), looked up once
/// at run time: a Windows without them only loses the power mode, the dock still starts.
/// Read: the "actual" overlay is the mode picked for the power source in use (plugged in and on
/// battery each keep their own), the one Settings shows; the "effective" one is what applies at
/// this moment and can differ from it (energy saver, for one): reading that, the panel showed
/// "Efficiency" while Settings said "Best performance". Builds without the first fall back to it.
fn overlay_fns() -> Option<(GetOverlay, SetOverlay)> {
    static F: OnceLock<Option<(GetOverlay, SetOverlay)>> = OnceLock::new();
    *F.get_or_init(|| unsafe {
        let m = LoadLibraryW(w!("powrprof.dll")).ok()?;
        let g = GetProcAddress(m, s!("PowerGetActualOverlayScheme")).or_else(|| GetProcAddress(m, s!("PowerGetEffectiveOverlayScheme")))?;
        let st = GetProcAddress(m, s!("PowerSetActiveOverlayScheme"))?;
        Some((std::mem::transmute::<unsafe extern "system" fn() -> isize, GetOverlay>(g), std::mem::transmute::<unsafe extern "system" fn() -> isize, SetOverlay>(st)))
    })
}

pub fn battery() -> Battery {
    let mut b = SYSTEM_POWER_STATUS::default();
    let ok = unsafe { GetSystemPowerStatus(&mut b) }.is_ok() && b.BatteryFlag != 128 && b.BatteryFlag != 255 && b.BatteryLifePercent <= 100;
    let uptime = unsafe { GetTickCount64() } / 1000;
    if !ok {
        return Battery { uptime, mode: power_mode(), ..Default::default() };
    }
    let mut st = BatteryState::default();
    let have = unsafe { nt_power_information(SYSTEM_BATTERY_STATE, std::ptr::null(), 0, &mut st as *mut BatteryState as *mut c_void, size_of::<BatteryState>() as u32) } == 0;
    let plugged = b.ACLineStatus == 1;
    // BatteryFlag 8: charging. The battery state says it too, and when it's plugged but full.
    let charging = plugged && (b.BatteryFlag & 8 != 0 || (have && st.charging != 0));
    let rate = if have { st.rate } else { 0 };
    let left = (!plugged)
        .then(|| {
            if b.BatteryLifeTime != UNKNOWN {
                Some(b.BatteryLifeTime)
            } else if have && st.estimated_time != UNKNOWN && st.estimated_time > 0 {
                Some(st.estimated_time)
            } else {
                hours_to(st.remaining as f64, rate)
            }
        })
        .flatten();
    let to_full = (charging && have && st.max_capacity > st.remaining).then(|| hours_to((st.max_capacity - st.remaining) as f64, rate)).flatten();
    Battery { present: true, pct: b.BatteryLifePercent, plugged, charging, left, to_full, rate, saver: b.SystemStatusFlag == 1, uptime, mode: power_mode() }
}

/// Seconds to move `mwh` at `rate` mW (either sign); None without a rate.
fn hours_to(mwh: f64, rate: i32) -> Option<u32> {
    (rate != 0 && mwh > 0.0).then(|| (mwh / rate.unsigned_abs() as f64 * 3600.0).round() as u32).filter(|&s| s < 100 * 3600)
}

/// The mode picked for the power source in use, as Windows' Settings shows it ("actual": the
/// "effective" overlay can be energy saver's forced one).
pub fn power_mode() -> Option<PowerMode> {
    let (get, _) = overlay_fns()?;
    let mut g = GUID::zeroed();
    (unsafe { get(&mut g) } == 0).then(|| PowerMode::of(g)).flatten()
}

/// Switch Windows' power mode (for the current power source, like its slider). True if it took.
pub fn set_power_mode(m: PowerMode) -> bool {
    let Some((_, set)) = overlay_fns() else { return false };
    unsafe { set(m.guid()) == 0 }
}

/* ---------------- what uses the CPU ---------------- */

/// A program (all its processes) and its share of the whole CPU, in %.
#[derive(Clone, Debug, PartialEq)]
pub struct App {
    /// Its exe's description ("Microsoft Edge"), else the counter's name capitalized ("Svchost").
    pub name: String,
    /// Its exe, for the icon (None: protected, or gone before it could be asked).
    pub path: Option<String>,
    pub cpu: f32,
}

struct Procs {
    q: PDH_HQUERY,
    /// % Processor Time of every process.
    c: PDH_HCOUNTER,
    /// ID Process of every process, same instances: the pid behind a name, for its exe.
    id: Option<PDH_HCOUNTER>,
}
unsafe impl Send for Procs {}
static PROCS: Mutex<Option<Procs>> = Mutex::new(None);

const FMT: PDH_FMT = PDH_FMT(PDH_FMT_DOUBLE.0 | 0x8000); // | PDH_FMT_NOCAP100: a process can use several cores

/// The `n` programs using the most CPU since the last call (None: the first call, nothing to
/// compare with yet; call again in a second or two). Keeps a counter query open until
/// [`stop_apps`]: only while something shows them.
pub fn top_apps(n: usize) -> Option<Vec<App>> {
    let mut g = PROCS.lock().unwrap_or_else(|e| e.into_inner());
    if g.is_none() {
        let mut q = PDH_HQUERY::default();
        let mut c = PDH_HCOUNTER::default();
        let mut id = PDH_HCOUNTER::default();
        unsafe {
            if PdhOpenQueryW(None, 0, &mut q) != 0 {
                return None;
            }
            if PdhAddEnglishCounterW(q, &HSTRING::from(r"\Process(*)\% Processor Time"), 0, &mut c) != 0 {
                PdhCloseQuery(q);
                return None;
            }
            // Without it the names stay the counter's, and no icons.
            let id = (PdhAddEnglishCounterW(q, &HSTRING::from(r"\Process(*)\ID Process"), 0, &mut id) == 0).then_some(id);
            PdhCollectQueryData(q);
            *g = Some(Procs { q, c, id });
        }
        return None;
    }
    let p = g.as_ref()?;
    unsafe { PdhCollectQueryData(p.q) };
    let cores = std::thread::available_parallelism().map_or(1, |c| c.get()) as f64;
    let mut top = rank(counter_items(p.c), cores, n);
    let pids: HashMap<String, u32> = p.id.map(counter_items).unwrap_or_default().into_iter().map(|(name, v)| (base(&name).to_string(), v as u32)).collect();
    drop(g);
    for a in &mut top {
        (a.name, a.path) = info(&a.name, pids.get(&a.name).copied());
    }
    Some(top)
}

/// Close the query `top_apps` keeps open.
pub fn stop_apps() {
    if let Some(p) = PROCS.lock().unwrap_or_else(|e| e.into_inner()).take() {
        unsafe { PdhCloseQuery(p.q) };
    }
}

/// Every instance of the counter: (instance name, value).
fn counter_items(h: PDH_HCOUNTER) -> Vec<(String, f64)> {
    let (mut size, mut n) = (0u32, 0u32);
    unsafe { PdhGetFormattedCounterArrayW(h, FMT, &mut size, &mut n, None) };
    if size == 0 {
        return vec![];
    }
    // u64 buffer: the items hold f64s and pointers, so it must be 8-aligned.
    let mut buf = vec![0u64; (size as usize).div_ceil(8)];
    let items = buf.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W;
    if unsafe { PdhGetFormattedCounterArrayW(h, FMT, &mut size, &mut n, Some(items)) } != 0 {
        return vec![];
    }
    (0..n as usize)
        .filter_map(|i| unsafe {
            let it = &*items.add(i);
            let ok = it.FmtValue.CStatus == PDH_CSTATUS_VALID_DATA || it.FmtValue.CStatus == PDH_CSTATUS_NEW_DATA;
            ok.then(|| (it.szName.to_string().unwrap_or_default(), it.FmtValue.Anonymous.doubleValue))
        })
        .collect()
}

/// The program of an instance: "chrome#3" is "chrome".
fn base(name: &str) -> &str {
    name.split('#').next().unwrap_or(name)
}

/// Instances ("chrome", "chrome#3"...) summed per program (`name` the counter's: "chrome"), as a
/// share of all `cores`, busiest first; the totals and idle left out, and what rounds to 0.
fn rank(items: Vec<(String, f64)>, cores: f64, n: usize) -> Vec<App> {
    let mut by: HashMap<String, f64> = HashMap::new();
    for (name, v) in items {
        let b = base(&name);
        if matches!(b, "_Total" | "Idle" | "") {
            continue;
        }
        *by.entry(b.to_string()).or_default() += v / cores.max(1.0);
    }
    let mut v: Vec<App> = by.into_iter().filter(|(_, c)| *c >= 0.05).map(|(name, cpu)| App { name, path: None, cpu: cpu as f32 }).collect();
    v.sort_by(|a, b| b.cpu.total_cmp(&a.cpu).then_with(|| a.name.cmp(&b.name)));
    v.truncate(n);
    v
}

/// What a counter name stands for: (shown name, exe), kept per name for the session (a few file
/// reads the first time; the same programs come back sample after sample). Misses aren't kept:
/// the process may just have ended, and asking again costs one OpenProcess.
static INFO: Mutex<Option<HashMap<String, (String, String)>>> = Mutex::new(None);

fn info(name: &str, pid: Option<u32>) -> (String, Option<String>) {
    let hit = INFO.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).get(name).cloned();
    if let Some((shown, path)) = hit {
        return (shown, Some(path));
    }
    let Some(path) = pid.filter(|&p| p != 0).and_then(exe).or_else(|| system_exe(name)) else { return (capitalized(name), None) };
    let shown = description(&path).unwrap_or_else(|| capitalized(name));
    INFO.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).insert(name.to_string(), (shown.clone(), path.clone()));
    (shown, Some(path))
}

/// "svchost" -> "Svchost".
fn capitalized(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or_else(String::new, |f| f.to_uppercase().chain(c).collect())
}

fn exe(pid: u32) -> Option<String> {
    unsafe {
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let r = QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len);
        _ = CloseHandle(p);
        r.ok()?;
        Some(String::from_utf16_lossy(&buf[..len as usize]))
    }
}

/// A process that can't be opened (protected, or another session's: dwm, csrss…) is most often
/// one of Windows' own: its exe in System32, if there is one by that name.
fn system_exe(name: &str) -> Option<String> {
    if name.is_empty() || name.contains(['\\', '/', '.', ':']) {
        return None;
    }
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    let p = format!(r"{root}\System32\{name}.exe");
    std::path::Path::new(&p).is_file().then_some(p)
}

// version.dll, declared here (raw-dylib: no import library needed).
#[link(name = "version", kind = "raw-dylib")]
unsafe extern "system" {
    #[link_name = "GetFileVersionInfoSizeW"]
    fn version_size(file: *const u16, handle: *mut u32) -> u32;
    #[link_name = "GetFileVersionInfoW"]
    fn version_info(file: *const u16, handle: u32, len: u32, data: *mut c_void) -> i32;
    #[link_name = "VerQueryValueW"]
    fn version_value(block: *const c_void, sub: *const u16, out: *mut *mut c_void, len: *mut u32) -> i32;
}

/// The exe's FileDescription ("Microsoft Edge"), in its first language (US English as a fallback).
fn description(path: &str) -> Option<String> {
    let file: Vec<u16> = path.encode_utf16().chain(Some(0)).collect();
    unsafe {
        let size = version_size(file.as_ptr(), std::ptr::null_mut());
        if size == 0 {
            return None;
        }
        // u32s: the block's values are read in place as u16s.
        let mut buf = vec![0u32; (size as usize).div_ceil(4)];
        if version_info(file.as_ptr(), 0, size, buf.as_mut_ptr().cast()) == 0 {
            return None;
        }
        let value = |sub: &str| -> Option<(*const u16, usize)> {
            let sub: Vec<u16> = sub.encode_utf16().chain(Some(0)).collect();
            let (mut p, mut n) = (std::ptr::null_mut::<c_void>(), 0u32);
            (version_value(buf.as_ptr().cast(), sub.as_ptr(), &mut p, &mut n) != 0 && !p.is_null() && n > 0).then_some((p as *const u16, n as usize))
        };
        // Translation: (language, code page) pairs; its `n` is in bytes.
        let mut langs: Vec<(u16, u16)> = value(r"\VarFileInfo\Translation").map(|(p, n)| std::slice::from_raw_parts(p, n / 2).chunks_exact(2).map(|c| (c[0], c[1])).collect()).unwrap_or_default();
        langs.extend([(0x0409, 0x04B0), (0x0409, 0x04E4)]);
        langs.into_iter().find_map(|(l, cp)| {
            // A string's `n` is in characters, its 0 included.
            let (p, n) = value(&format!(r"\StringFileInfo\{l:04X}{cp:04X}\FileDescription"))?;
            let s = std::slice::from_raw_parts(p, n);
            let end = s.iter().position(|&c| c == 0).unwrap_or(n);
            let d = String::from_utf16_lossy(&s[..end]).trim().to_string();
            (!d.is_empty()).then_some(d)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranks_programs() {
        let items = vec![
            ("_Total".to_string(), 400.0),
            ("Idle".to_string(), 300.0),
            ("chrome".to_string(), 20.0),
            ("chrome#1".to_string(), 20.0),
            ("Code".to_string(), 8.0),
            ("svchost#4".to_string(), 0.1),
        ];
        let r = rank(items, 4.0, 5);
        assert_eq!(r.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), ["chrome", "Code"]);
        assert_eq!(r[0].cpu, 10.0);
        assert_eq!((base("chrome#12"), capitalized("svchost"), capitalized("")), ("chrome", "Svchost".to_string(), String::new()));
    }

    #[test]
    fn times() {
        assert_eq!(hours_to(10_000.0, -5_000), Some(7200)); // 10 Wh at 5 W: 2 h
        assert_eq!(hours_to(10_000.0, 0), None);
        assert_eq!(PowerMode::of(GUID::zeroed()), Some(PowerMode::Balanced));
        assert_eq!(PowerMode::of(PowerMode::Performance.guid()), Some(PowerMode::Performance));
    }

    #[test]
    fn reads() {
        let b = battery();
        assert!(b.uptime > 0);
        if b.present {
            assert!(b.pct <= 100);
        }
    }
}
