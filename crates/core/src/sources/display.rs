//! The display widget: every connected monitor and what it can actually change.
//! - Names, internal / external and HDR come from the display configuration (QueryDisplayConfig).
//! - External monitors: DDC/CI (dxva2). Their MCCS capabilities string says which VCP codes they
//!   take (brightness, contrast, volume, mute, input source, colour preset, power) and which
//!   values; it is read once per monitor (it takes up to a few seconds) and cached.
//! - Built-in panels: brightness through WMI (root\WMI WmiMonitorBrightness[Methods]).
//! - Refresh rate: the modes Windows offers at the current resolution (ChangeDisplaySettingsEx).
//!
//! Everything here blocks (DDC is ~50 ms a command): call it from a worker thread, never the UI's.
//! One lock serialises every DDC / WMI / mode change, so two callers can't interleave commands.
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;
use windows::Win32::Devices::Display::*;
use windows::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS, HANDLE, LPARAM, LUID, RECT};
use windows::Win32::Graphics::Gdi::{
    CDS_UPDATEREGISTRY, ChangeDisplaySettingsExW, DEVMODEW, DISP_CHANGE_SUCCESSFUL, DM_DISPLAYFREQUENCY, DM_PELSHEIGHT, DM_PELSWIDTH,
    ENUM_CURRENT_SETTINGS, ENUM_DISPLAY_SETTINGS_MODE, EnumDisplayMonitors, EnumDisplaySettingsW, GetMonitorInfoW, HDC, HMONITOR,
    MONITORINFO, MONITORINFOEXW,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoSetProxyBlanket, EOAC_NONE, RPC_C_AUTHN_LEVEL_CALL,
    RPC_C_IMP_LEVEL_IMPERSONATE,
};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::System::Wmi::*;
use windows::Win32::UI::WindowsAndMessaging::MONITORINFOF_PRIMARY;
use windows::core::{BOOL, BSTR, PCWSTR, w};

/// What can be changed (`set`).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Ctl {
    Brightness,
    Contrast,
    Volume,
    /// 1 muted, 0 not.
    Mute,
    /// An MCCS input value (`Monitor::inputs`).
    Input,
    /// An MCCS colour preset value (`Monitor::presets`).
    Preset,
    /// Any value: puts the monitor in DPM off (VCP D6 = 4).
    PowerOff,
    /// 1 on, 0 off.
    Hdr,
    /// Hz (`Monitor::rates`).
    Rate,
}

/// A continuous control: raw current value and its maximum (> 0).
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Level {
    pub cur: u32,
    pub max: u32,
}

impl Level {
    pub fn ratio(&self) -> f32 {
        (self.cur as f32 / self.max as f32).clamp(0.0, 1.0)
    }
    /// The raw value for a 0..1 ratio.
    pub fn raw(&self, v: f32) -> u32 {
        (v.clamp(0.0, 1.0) * self.max as f32).round() as u32
    }
}

/// One monitor. A control that's None (or an empty list) isn't supported by it.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Monitor {
    /// GDI name (\\.\DISPLAY1): what `set` takes.
    pub id: String,
    /// "DELL U2720Q"; "" when Windows and the monitor don't say (the UI names it).
    pub name: String,
    pub primary: bool,
    /// Laptop / tablet panel (brightness through WMI, no DDC).
    pub internal: bool,
    /// Left edge on the desktop, to order them like they're placed.
    pub x: i32,
    pub brightness: Option<Level>,
    pub contrast: Option<Level>,
    pub volume: Option<Level>,
    pub muted: Option<bool>,
    pub input: Option<u8>,
    pub inputs: Vec<u8>,
    pub preset: Option<u8>,
    pub presets: Vec<u8>,
    /// DDC can put it in DPM off.
    pub power_off: bool,
    /// HDR on / off, None when it can't do HDR.
    pub hdr: Option<bool>,
    /// Current refresh rate and the ones to choose from (Hz).
    pub rate: u32,
    pub rates: Vec<u32>,
}

/// MCCS VCP codes.
const BRIGHTNESS: u8 = 0x10;
const CONTRAST: u8 = 0x12;
const PRESET: u8 = 0x14;
const INPUT: u8 = 0x60;
const VOLUME: u8 = 0x62;
const MUTE: u8 = 0x8D;
const POWER: u8 = 0xD6;
/// MCCS asks the host to wait 40 ms after a reply and 50 ms after a set before the next command.
/// ponytail: fixed gaps; some slow monitors want more (raise these if commands get dropped).
const GAP_GET: Duration = Duration::from_millis(40);
const GAP_SET: Duration = Duration::from_millis(50);

static LOCK: Mutex<()> = Mutex::new(());

/// Parsed capabilities by monitor (device path), None = no DDC on it (until `forget_failed`).
static CAPS: Mutex<Option<HashMap<String, Option<Caps>>>> = Mutex::new(None);

/// Every monitor, primary first then left to right, with what it supports and its current values.
/// Slow the first time a monitor is seen (its DDC capabilities), ~50 ms per control after that.
pub fn monitors() -> Vec<Monitor> {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let targets = targets();
    let mut out: Vec<Monitor> = hmonitors()
        .into_iter()
        .map(|(h, gdi, primary, x)| {
            let t = targets.iter().find(|t| t.gdi == gdi);
            let mut m = Monitor {
                name: t.map(|t| t.name.clone()).unwrap_or_default(),
                internal: t.is_some_and(|t| t.internal),
                primary,
                x,
                ..Default::default()
            };
            m.hdr = t.and_then(|t| hdr(t.adapter, t.id));
            (m.rate, m.rates) = rates(&gdi);
            if m.internal {
                // ponytail: WMI's first active panel goes to the (one) internal monitor; two
                // built-in panels would share it.
                m.brightness = wmi_brightness();
            } else {
                let key = t.map(|t| t.path.clone()).filter(|p| !p.is_empty()).unwrap_or_else(|| gdi.clone());
                ddc_read(h, &key, &mut m);
            }
            m.id = gdi;
            m
        })
        .collect();
    out.sort_by_key(|m| (!m.primary, m.x));
    out
}

/// Change `ctl` of monitor `id` to `v` (raw value; see `Ctl`). False if it failed.
pub fn set(id: &str, ctl: Ctl, v: u32) -> bool {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let target = || targets().into_iter().find(|t| t.gdi == id);
    match ctl {
        Ctl::Hdr => target().is_some_and(|t| set_hdr(t.adapter, t.id, v != 0)),
        Ctl::Rate => set_rate(id, v),
        Ctl::Brightness if target().is_some_and(|t| t.internal) => wmi_set_brightness(v),
        _ => {
            let (code, v) = match ctl {
                Ctl::Brightness => (BRIGHTNESS, v),
                Ctl::Contrast => (CONTRAST, v),
                Ctl::Volume => (VOLUME, v),
                Ctl::Mute => (MUTE, if v != 0 { 1 } else { 2 }),
                Ctl::Input => (INPUT, v),
                Ctl::Preset => (PRESET, v),
                _ => (POWER, 4),
            };
            let Some(h) = hmonitors().into_iter().find(|m| m.1 == id).map(|m| m.0) else { return false };
            let Some(p) = Phys::of(h) else { return false };
            let ok = unsafe { SetVCPFeature(p.handle(), code, v) } != 0;
            std::thread::sleep(GAP_SET);
            ok
        }
    }
}

/// Monitors plugged / unplugged: try DDC again on the ones that had none (a monitor that was
/// asleep or still starting doesn't answer). Known capabilities stay cached.
pub fn forget_failed() {
    if let Some(m) = CAPS.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        m.retain(|_, c| c.is_some());
    }
}

/// Short name of an MCCS input source value.
pub fn input_name(v: u8) -> String {
    match v {
        0x01 => "VGA 1".into(),
        0x02 => "VGA 2".into(),
        0x03 => "DVI 1".into(),
        0x04 => "DVI 2".into(),
        0x05 | 0x06 => format!("Composite {}", v - 0x04),
        0x07 | 0x08 => format!("S-Video {}", v - 0x06),
        0x09..=0x0B => format!("Tuner {}", v - 0x08),
        0x0C..=0x0E => format!("Component {}", v - 0x0B),
        0x0F => "DP 1".into(),
        0x10 => "DP 2".into(),
        0x11 => "HDMI 1".into(),
        0x12 => "HDMI 2".into(),
        0x1B => "USB-C".into(), // not in MCCS, but what Dell, LG and others use
        _ => format!("{v:02X}"),
    }
}

/// Name of an MCCS colour preset value; user presets are numbered (`user`: "User" / "Usuario"),
/// the native one is `native`.
pub fn preset_name(v: u8, native: &str, user: &str) -> String {
    match v {
        0x01 => "sRGB".into(),
        0x02 => native.into(),
        0x03 => "4000K".into(),
        0x04 => "5000K".into(),
        0x05 => "6500K".into(),
        0x06 => "7500K".into(),
        0x07 => "8200K".into(),
        0x08 => "9300K".into(),
        0x09 => "10000K".into(),
        0x0A => "11500K".into(),
        0x0B..=0x0D => format!("{user} {}", v - 0x0A),
        _ => format!("{v:02X}"),
    }
}

/* ---------------- monitors and the display configuration ---------------- */

fn wstr(s: &[u16]) -> String {
    let n = s.iter().position(|&c| c == 0).unwrap_or(s.len());
    String::from_utf16_lossy(&s[..n])
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

/// (HMONITOR, GDI name, primary, left edge) of every monitor on the desktop.
fn hmonitors() -> Vec<(HMONITOR, String, bool, i32)> {
    unsafe extern "system" fn each(h: HMONITOR, _: HDC, _: *mut RECT, out: LPARAM) -> BOOL {
        unsafe { (*(out.0 as *mut Vec<HMONITOR>)).push(h) };
        true.into()
    }
    let mut hs: Vec<HMONITOR> = Vec::new();
    unsafe { _ = EnumDisplayMonitors(None, None, Some(each), LPARAM(&mut hs as *mut _ as isize)) };
    hs.into_iter()
        .filter_map(|h| unsafe {
            let mut mi = MONITORINFOEXW { monitorInfo: MONITORINFO { cbSize: size_of::<MONITORINFOEXW>() as u32, ..Default::default() }, ..Default::default() };
            GetMonitorInfoW(h, &mut mi as *mut _ as *mut MONITORINFO).ok().ok()?;
            let primary = mi.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0;
            Some((h, wstr(&mi.szDevice), primary, mi.monitorInfo.rcMonitor.left))
        })
        .collect()
}

/// An active display path: the GDI source it shows and the monitor (target) at its end.
struct Target {
    gdi: String,
    name: String,
    /// Device interface path: stable per monitor and port, the DDC cache key.
    path: String,
    internal: bool,
    adapter: LUID,
    id: u32,
}

fn header<T>(kind: i32, adapter: LUID, id: u32) -> DISPLAYCONFIG_DEVICE_INFO_HEADER {
    DISPLAYCONFIG_DEVICE_INFO_HEADER { r#type: DISPLAYCONFIG_DEVICE_INFO_TYPE(kind), size: size_of::<T>() as u32, adapterId: adapter, id }
}

fn targets() -> Vec<Target> {
    unsafe {
        let (paths, n) = loop {
            let (mut np, mut nm) = (0u32, 0u32);
            if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut np, &mut nm) != ERROR_SUCCESS {
                return Vec::new();
            }
            let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); np as usize];
            let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); nm as usize];
            match QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &mut np, paths.as_mut_ptr(), &mut nm, modes.as_mut_ptr(), None) {
                ERROR_SUCCESS => break (paths, np as usize),
                ERROR_INSUFFICIENT_BUFFER => continue, // the topology changed in between
                _ => return Vec::new(),
            }
        };
        paths[..n]
            .iter()
            .filter_map(|p| {
                let (s, t) = (&p.sourceInfo, &p.targetInfo);
                let mut src = DISPLAYCONFIG_SOURCE_DEVICE_NAME {
                    header: header::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>(DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME.0, s.adapterId, s.id),
                    ..Default::default()
                };
                if DisplayConfigGetDeviceInfo(&mut src.header) != 0 {
                    return None;
                }
                let mut tn = DISPLAYCONFIG_TARGET_DEVICE_NAME {
                    header: header::<DISPLAYCONFIG_TARGET_DEVICE_NAME>(DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME.0, t.adapterId, t.id),
                    ..Default::default()
                };
                let named = DisplayConfigGetDeviceInfo(&mut tn.header) == 0;
                let tech = if named { tn.outputTechnology } else { t.outputTechnology };
                let internal = [
                    DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INTERNAL,
                    DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EMBEDDED,
                    DISPLAYCONFIG_OUTPUT_TECHNOLOGY_UDI_EMBEDDED,
                    DISPLAYCONFIG_OUTPUT_TECHNOLOGY_LVDS,
                ]
                .contains(&tech);
                Some(Target {
                    gdi: wstr(&src.viewGdiDeviceName),
                    name: if named { wstr(&tn.monitorFriendlyDeviceName) } else { String::new() },
                    path: if named { wstr(&tn.monitorDevicePath) } else { String::new() },
                    internal,
                    adapter: t.adapterId,
                    id: t.id,
                })
            })
            .collect()
    }
}

/* ---------------- HDR ---------------- */

// Windows 11 24H2 split HDR from Advanced Color: DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO_2 (15) and
// DISPLAYCONFIG_SET_HDR_STATE (16), not in windows-rs 0.62 yet. Older builds fail them: fall back
// to GET_ADVANCED_COLOR_INFO (9) / SET_ADVANCED_COLOR_STATE (10).
#[repr(C)]
#[allow(dead_code)] // filled in by Windows; only `value` is read
struct ColorInfo2 {
    header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
    /// bit 4 highDynamicRangeSupported, bit 5 highDynamicRangeUserEnabled.
    value: u32,
    encoding: i32,
    bits: u32,
    mode: i32,
}

#[repr(C)]
#[allow(dead_code)] // read by Windows
struct HdrState {
    header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
    /// bit 0 enableHdr.
    value: u32,
}

fn hdr(adapter: LUID, id: u32) -> Option<bool> {
    unsafe {
        let mut c = ColorInfo2 { header: header::<ColorInfo2>(15, adapter, id), value: 0, encoding: 0, bits: 0, mode: 0 };
        if DisplayConfigGetDeviceInfo(&mut c.header) == 0 {
            return (c.value & 1 << 4 != 0).then_some(c.value & 1 << 5 != 0);
        }
        let mut c = DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO {
            header: header::<DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO>(DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO.0, adapter, id),
            ..Default::default()
        };
        if DisplayConfigGetDeviceInfo(&mut c.header) != 0 {
            return None;
        }
        // bit 0 advancedColorSupported, 1 advancedColorEnabled, 2 wideColorEnforced (a wide-gamut
        // SDR panel: Advanced Color without HDR).
        let v = c.Anonymous.value;
        (v & 1 != 0 && v & 4 == 0).then_some(v & 2 != 0)
    }
}

fn set_hdr(adapter: LUID, id: u32, on: bool) -> bool {
    unsafe {
        let s = HdrState { header: header::<HdrState>(16, adapter, id), value: on as u32 };
        if DisplayConfigSetDeviceInfo(&s.header) == 0 {
            return true;
        }
        let mut s = DISPLAYCONFIG_SET_ADVANCED_COLOR_STATE {
            header: header::<DISPLAYCONFIG_SET_ADVANCED_COLOR_STATE>(DISPLAYCONFIG_DEVICE_INFO_SET_ADVANCED_COLOR_STATE.0, adapter, id),
            ..Default::default()
        };
        s.Anonymous.value = on as u32;
        DisplayConfigSetDeviceInfo(&s.header) == 0
    }
}

/* ---------------- refresh rate ---------------- */

fn devmode() -> DEVMODEW {
    DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() }
}

/// Current rate and the rates offered at the current resolution and colour depth.
fn rates(gdi: &str) -> (u32, Vec<u32>) {
    let name = wide(gdi);
    let name = PCWSTR(name.as_ptr());
    unsafe {
        let mut cur = devmode();
        if !EnumDisplaySettingsW(name, ENUM_CURRENT_SETTINGS, &mut cur).as_bool() {
            return (0, Vec::new());
        }
        let mut all = Vec::new();
        for i in 0.. {
            let mut dm = devmode();
            if !EnumDisplaySettingsW(name, ENUM_DISPLAY_SETTINGS_MODE(i), &mut dm).as_bool() {
                break;
            }
            // ponytail: compares with the current mode's size as is; a rotated monitor whose
            // driver lists modes unrotated shows no choice.
            if (dm.dmPelsWidth, dm.dmPelsHeight, dm.dmBitsPerPel) == (cur.dmPelsWidth, cur.dmPelsHeight, cur.dmBitsPerPel) {
                all.push(dm.dmDisplayFrequency);
            }
        }
        (cur.dmDisplayFrequency, clean_rates(all, cur.dmDisplayFrequency))
    }
}

/// Distinct rates worth offering: no 0 / 1 ("hardware default"), none under 50 Hz, and no
/// NTSC twin (59 next to 60, 119 next to 120...). The current one always stays.
fn clean_rates(mut all: Vec<u32>, cur: u32) -> Vec<u32> {
    all.retain(|&r| r > 1);
    if cur > 1 {
        all.push(cur);
    }
    all.sort_unstable();
    all.dedup();
    let twins: Vec<u32> = all.iter().filter(|r| all.contains(&(*r + 1))).copied().collect();
    all.retain(|r| *r == cur || (*r >= 50 && !twins.contains(r)));
    all
}

fn set_rate(gdi: &str, hz: u32) -> bool {
    let name = wide(gdi);
    let name = PCWSTR(name.as_ptr());
    unsafe {
        let mut dm = devmode();
        if !EnumDisplaySettingsW(name, ENUM_CURRENT_SETTINGS, &mut dm).as_bool() {
            return false;
        }
        dm.dmDisplayFrequency = hz;
        dm.dmFields = DM_DISPLAYFREQUENCY | DM_PELSWIDTH | DM_PELSHEIGHT;
        ChangeDisplaySettingsExW(name, Some(&raw const dm), None, CDS_UPDATEREGISTRY, None) == DISP_CHANGE_SUCCESSFUL
    }
}

/* ---------------- DDC/CI ---------------- */

/// The physical monitors behind an HMONITOR (several in clone mode), released on drop.
struct Phys(Vec<PHYSICAL_MONITOR>);

impl Phys {
    fn of(h: HMONITOR) -> Option<Phys> {
        unsafe {
            let mut n = 0u32;
            GetNumberOfPhysicalMonitorsFromHMONITOR(h, &mut n).ok()?;
            if n == 0 {
                return None;
            }
            let mut v = vec![PHYSICAL_MONITOR::default(); n as usize];
            GetPhysicalMonitorsFromHMONITOR(h, &mut v).ok()?;
            Some(Phys(v))
        }
    }

    /// ponytail: the first one only; in clone mode the others aren't controlled.
    fn handle(&self) -> HANDLE {
        self.0[0].hPhysicalMonitor
    }
}

impl Drop for Phys {
    fn drop(&mut self) {
        unsafe { _ = DestroyPhysicalMonitors(&self.0) };
    }
}

/// The VCP codes a monitor takes, with the values it lists for each (empty: continuous).
#[derive(Clone, PartialEq, Debug, Default)]
struct Caps {
    model: String,
    vcp: Vec<(u8, Vec<u8>)>,
}

impl Caps {
    fn has(&self, code: u8) -> bool {
        self.vcp.iter().any(|(c, _)| *c == code)
    }
    fn values(&self, code: u8) -> &[u8] {
        self.vcp.iter().find(|(c, _)| *c == code).map_or(&[], |(_, v)| v)
    }
}

fn hex(c: u8) -> Option<u8> {
    (c as char).to_digit(16).map(|d| d as u8)
}

/// Two hex digits at `i`.
fn byte_at(b: &[u8], i: usize) -> Option<u8> {
    Some(hex(*b.get(i)?)? << 4 | hex(*b.get(i + 1)?)?)
}

/// Parse an MCCS capabilities string: `(prot(monitor)type(lcd)model(U2720Q)...vcp(02 04 10 12
/// 14(01 05 08) 60(0F 11 1B) D6(01 04) ...)mccs_ver(2.1))`. Some monitors leave out the spaces
/// (`vcp(021012`) or write upper case; nested lists deeper than one level are skipped.
fn parse_caps(s: &str) -> Caps {
    let lower = s.to_ascii_lowercase();
    let model = lower.find("model(").map_or(String::new(), |i| {
        let rest = &s[i + 6..];
        rest[..rest.find(')').unwrap_or(rest.len())].trim().to_owned()
    });
    let mut vcp: Vec<(u8, Vec<u8>)> = Vec::new();
    let Some(start) = lower.find("vcp(") else { return Caps { model, vcp } };
    let b = lower.as_bytes();
    let mut i = start + 4;
    while i < b.len() {
        match b[i] {
            b')' => break,
            b'(' => {
                // The values of the code before it.
                let (mut vals, mut depth) = (Vec::new(), 1);
                i += 1;
                while i < b.len() {
                    match b[i] {
                        b'(' => depth += 1,
                        b')' => {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        _ if depth == 1 => {
                            if let Some(v) = byte_at(b, i) {
                                vals.push(v);
                                i += 2;
                                continue;
                            }
                        }
                        _ => {}
                    }
                    i += 1;
                }
                if let Some(last) = vcp.last_mut() {
                    last.1 = vals;
                }
                i += 1;
            }
            _ => match byte_at(b, i) {
                Some(code) => {
                    vcp.push((code, Vec::new()));
                    i += 2;
                }
                None => i += 1,
            },
        }
    }
    Caps { model, vcp }
}

fn caps_string(h: HANDLE) -> Option<String> {
    unsafe {
        let mut len = 0u32;
        if GetCapabilitiesStringLength(h, &mut len) == 0 || len == 0 {
            return None;
        }
        let mut buf = vec![0u8; len as usize];
        let ok = CapabilitiesRequestAndCapabilitiesReply(h, &mut buf) != 0;
        std::thread::sleep(GAP_GET);
        if !ok {
            return None;
        }
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        Some(String::from_utf8_lossy(&buf[..end]).into_owned())
    }
}

/// (current, maximum) of a VCP code.
fn vcp_get(h: HANDLE, code: u8) -> Option<(u32, u32)> {
    let (mut cur, mut max) = (0u32, 0u32);
    let ok = unsafe { GetVCPFeatureAndVCPFeatureReply(h, code, None, &mut cur, Some(&raw mut max)) } != 0;
    std::thread::sleep(GAP_GET);
    ok.then_some((cur, max))
}

/// The capabilities, read twice before giving up (DDC drops the odd reply). A monitor with no
/// usable string still gets brightness / contrast if it answers them.
fn fetch_caps(h: HANDLE) -> Option<Caps> {
    for _ in 0..2 {
        if let Some(c) = caps_string(h).map(|s| parse_caps(&s)).filter(|c| !c.vcp.is_empty()) {
            return Some(c);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let vcp: Vec<(u8, Vec<u8>)> = [BRIGHTNESS, CONTRAST].into_iter().filter(|&c| vcp_get(h, c).is_some_and(|(_, m)| m > 0)).map(|c| (c, Vec::new())).collect();
    (!vcp.is_empty()).then(|| Caps { model: String::new(), vcp })
}

fn ddc_read(h: HMONITOR, key: &str, m: &mut Monitor) {
    let Some(p) = Phys::of(h) else { return };
    let ph = p.handle();
    let cached = CAPS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default().get(key).cloned();
    let caps = match cached {
        Some(c) => c,
        None => {
            let c = fetch_caps(ph);
            CAPS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default().insert(key.to_owned(), c.clone());
            c
        }
    };
    let Some(c) = caps else { return };
    if m.name.is_empty() {
        m.name = c.model.clone();
    }
    let level = |code| c.has(code).then(|| vcp_get(ph, code)).flatten().filter(|&(_, max)| max > 0).map(|(cur, max)| Level { cur: cur.min(max), max });
    m.brightness = level(BRIGHTNESS);
    m.contrast = level(CONTRAST);
    m.volume = level(VOLUME);
    if c.has(MUTE) {
        m.muted = vcp_get(ph, MUTE).map(|(v, _)| v == 1);
    }
    // A list is only a choice with two or more values; the current one is the low byte.
    let pick = |code| {
        let vals = c.values(code).to_vec();
        if vals.len() < 2 {
            return (None, Vec::new());
        }
        (vcp_get(ph, code).map(|(v, _)| (v & 0xFF) as u8), vals)
    };
    (m.input, m.inputs) = pick(INPUT);
    (m.preset, m.presets) = pick(PRESET);
    m.power_off = c.values(POWER).contains(&4);
}

/* ---------------- WMI (built-in panels) ---------------- */

fn wmi() -> Option<IWbemServices> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let loc: IWbemLocator = CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER).ok()?;
        let none = BSTR::new();
        let svc = loc.ConnectServer(&BSTR::from("root\\WMI"), &none, &none, &none, 0, &none, None::<&IWbemContext>).ok()?;
        // 10 = RPC_C_AUTHN_WINNT, 0 = RPC_C_AUTHZ_NONE (in Win32_System_Rpc, not worth the feature).
        _ = CoSetProxyBlanket(&svc, 10, 0, PCWSTR::null(), RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE, None, EOAC_NONE);
        Some(svc)
    }
}

fn wmi_query(svc: &IWbemServices, q: &str) -> Vec<IWbemClassObject> {
    let mut out = Vec::new();
    unsafe {
        let Ok(en) = svc.ExecQuery(&BSTR::from("WQL"), &BSTR::from(q), WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY, None::<&IWbemContext>) else { return out };
        loop {
            let mut row = [None];
            let mut n = 0u32;
            if en.Next(WBEM_INFINITE, &mut row, &mut n).is_err() || n == 0 {
                break;
            }
            out.extend(row[0].take());
        }
    }
    out
}

fn wmi_brightness() -> Option<Level> {
    let svc = wmi()?;
    let o = wmi_query(&svc, "SELECT CurrentBrightness FROM WmiMonitorBrightness WHERE Active=TRUE").into_iter().next()?;
    let mut v = VARIANT::default();
    unsafe { o.Get(w!("CurrentBrightness"), 0, &mut v, None, None).ok()? };
    let cur = u32::try_from(&v).ok()?;
    Some(Level { cur: cur.min(100), max: 100 })
}

fn wmi_set_brightness(pct: u32) -> bool {
    let set = || -> Option<()> {
        let svc = wmi()?;
        let o = wmi_query(&svc, "SELECT __PATH FROM WmiMonitorBrightnessMethods WHERE Active=TRUE").into_iter().next()?;
        unsafe {
            let mut v = VARIANT::default();
            o.Get(w!("__PATH"), 0, &mut v, None, None).ok()?;
            let path = BSTR::try_from(&v).ok()?;
            let mut class: Option<IWbemClassObject> = None;
            svc.GetObject(&BSTR::from("WmiMonitorBrightnessMethods"), WBEM_FLAG_RETURN_WBEM_COMPLETE, None::<&IWbemContext>, Some(&raw mut class), None).ok()?;
            let mut sig: Option<IWbemClassObject> = None;
            class?.GetMethod(w!("WmiSetBrightness"), 0, &mut sig, std::ptr::null_mut()).ok()?;
            let args = sig?.SpawnInstance(0).ok()?;
            // Timeout is uint32 (WMI takes VT_I4 for it), Brightness uint8 (VT_UI1).
            args.Put(w!("Timeout"), 0, &VARIANT::from(0i32), 0).ok()?;
            args.Put(w!("Brightness"), 0, &VARIANT::from(pct.min(100) as u8), 0).ok()?;
            svc.ExecMethod(&path, &BSTR::from("WmiSetBrightness"), WBEM_GENERIC_FLAG_TYPE(0), None::<&IWbemContext>, &args, None, None).ok()
        }
    };
    set().is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caps() {
        let c = parse_caps("(prot(monitor)type(LCD)model(U2720Q)cmds(01 02 03 07 0C E3 F3)vcp(02 04 05 08 10 12 14(01 04 05 06 08 0B 0C) 16 18 1A 52 60( 0F 11 1B) AA(01 02 04) D6(01 04 05) DC(00 02 03 05) E2(00 1D 01) F0(00 05 0C) FD)mccs_ver(2.1)mswhql(1))");
        assert_eq!(c.model, "U2720Q");
        assert!(c.has(0x10) && c.has(0x12) && c.has(0xFD) && !c.has(0x62));
        assert_eq!(c.values(0x60), &[0x0F, 0x11, 0x1B]);
        assert_eq!(c.values(0x14), &[0x01, 0x04, 0x05, 0x06, 0x08, 0x0B, 0x0C]);
        assert!(c.values(0xD6).contains(&4));
        assert!(c.values(0x10).is_empty());
        // No spaces, upper case, a nested list, no model.
        let c = parse_caps("(VCP(021012600F1162(00)8D(0102)DF(01(02)03))MCCS_VER(2.2))");
        assert_eq!(c.vcp.iter().map(|v| v.0).collect::<Vec<_>>(), [0x02, 0x10, 0x12, 0x60, 0x0F, 0x11, 0x62, 0x8D, 0xDF]);
        assert_eq!(c.values(0x8D), &[0x01, 0x02]);
        assert_eq!(c.values(0xDF), &[0x01, 0x03]);
        assert_eq!(c.model, "");
        assert!(parse_caps("garbage").vcp.is_empty());
    }

    #[test]
    fn rates_and_names() {
        assert_eq!(clean_rates(vec![59, 60, 100, 119, 120, 143, 144, 24, 1, 0], 144), [60, 100, 120, 144]);
        assert_eq!(clean_rates(vec![59, 60], 59), [59, 60]);
        assert_eq!(clean_rates(vec![], 0), Vec::<u32>::new());
        assert_eq!((input_name(0x0F), input_name(0x12), input_name(0x1B), input_name(0x07)), ("DP 1".into(), "HDMI 2".into(), "USB-C".into(), "S-Video 1".into()));
        assert_eq!(preset_name(0x0C, "Native", "User"), "User 2");
        let l = Level { cur: 50, max: 200 };
        assert_eq!((l.ratio(), l.raw(1.0), l.raw(0.333)), (0.25, 200, 67));
    }
}
