//! Debloat: while Z LAG Dock runs, Windows' own Start and notifications (when Z LAG Dock's replace them),
//! search, widgets and Copilot sit in efficiency mode, Task Manager's (lowest priority, EcoQoS,
//! their memory the first to go) with their memory given back, and Windows' search can leave Bing
//! out. All of it goes back when Z LAG Dock quits. Stopping them is no use: Explorer starts Start's and
//! search's hosts again within 3 s. In efficiency mode they stay, still work, and cost next to
//! nothing; a crash leaves nothing broken (Bing's values are put back on the next start or quit).
//!
//! The two Z LAG Dock replaces go further: asleep, as Windows puts a Store app out of use (its threads
//! stopped: no CPU at all), and then all their memory out of RAM, which nobody touches any more.
//! Windows wakes them by itself if they're ever opened, and they sleep again once they show
//! nothing (`IPackageDebugSettings`; Windows does it with its notifications now and then, but
//! keeps their memory). Not search: its package also draws the emoji and clipboard panels.
//!
//! One thread waits on the processes it lightened: when one ends (Explorer restarted, an update),
//! it looks again 3 s later and lightens the new one. Twice a minute it looks whether one that
//! should sleep was woken (~1 ms).
//!
//! What it saves is measured, not guessed: each process's memory in RAM is read just before it's
//! lightened and noted in a small file ([`rest_file`]), which Settings reads too.

use std::sync::Mutex;
use std::time::Duration;
use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::Storage::Packaging::Appx::GetPackageFullName;
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx};
use windows::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS};
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX2};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW, REG_DWORD};
use windows::Win32::System::Threading::{
    CreateEventW, GetPriorityClass, GetProcessTimes, IDLE_PRIORITY_CLASS, INFINITE, MEMORY_PRIORITY_INFORMATION, MEMORY_PRIORITY_NORMAL, MEMORY_PRIORITY_VERY_LOW,
    NORMAL_PRIORITY_CLASS, OpenProcess, PROCESS_POWER_THROTTLING_CURRENT_VERSION, PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
    PROCESS_POWER_THROTTLING_STATE, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_INFORMATION, PROCESS_SET_QUOTA, PROCESS_TERMINATE, ProcessMemoryPriority,
    ProcessPowerThrottling, SetEvent, SetPriorityClass, SetProcessInformation, SetProcessWorkingSetSize, PROCESS_SYNCHRONIZE,
    TerminateProcess, WaitForMultipleObjects,
};
use windows::Win32::UI::Shell::{IPackageDebugSettings, PES_SUSPENDED, PackageDebugSettings};
use windows::Win32::UI::WindowsAndMessaging::{FindWindowExW, GetWindowThreadProcessId, IsWindowVisible};
use windows::core::{HSTRING, PCWSTR, PWSTR, w};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Opts {
    pub start: bool,
    pub search: bool,
    pub widgets: bool,
    pub copilot: bool,
    pub notify: bool,
    pub bing: bool,
}

/// Each switch's processes (their children too: the web views they draw with).
const GROUPS: [&[&str]; 5] = [&["StartMenuExperienceHost.exe"], &["SearchHost.exe"], &["Widgets.exe", "WidgetService.exe"], &["Copilot.exe"], &["ShellExperienceHost.exe"]];
/// Those of `GROUPS` that sleep, Z LAG Dock's own in their place.
const START: usize = 0;
const NOTIFY: usize = 4;
const SEARCH: usize = 1;

/// What `s` asks for. Windows' Start and notifications only while Z LAG Dock's replace them (else
/// they're the ones opened).
pub fn opts(s: &crate::settings::Settings) -> Opts {
    Opts { start: s.debloat_start && s.start_menu != "windows", search: s.debloat_search, widgets: s.debloat_widgets, copilot: s.debloat_copilot, notify: s.debloat_notify && s.notify_panel == "Z LAG Dock", bing: s.debloat_bing }
}

fn wants(o: &Opts) -> [bool; 5] {
    [o.start, o.search, o.widgets, o.copilot, o.notify]
}

/// None: nothing asked yet, or put back (quitting).
static WANT: Mutex<Option<Opts>> = Mutex::new(None);
/// Wakes the thread for a new `WANT` (a HANDLE, as isize: shared between threads).
static WAKE: Mutex<isize> = Mutex::new(0);

/// Do what `o` asks from now on (startup, settings changed). Returns at once: the worker does the
/// work (process scans, COM calls, the registry), so the UI thread never waits on it.
pub fn set(o: Opts) {
    *WANT.lock().unwrap_or_else(|e| e.into_inner()) = Some(o);
    let mut wake = WAKE.lock().unwrap_or_else(|e| e.into_inner());
    if *wake == 0 {
        let Ok(e) = (unsafe { CreateEventW(None, false, false, None) }) else { return };
        *wake = e.0 as isize;
        std::thread::spawn(watch);
    }
    unsafe { _ = SetEvent(HANDLE(*wake as _)) };
}

/// Everything back as Windows had it (quitting, a crash, `--restore-taskbar`). Quick: a few
/// calls per process and the registry.
pub fn restore() {
    // Put back once, under the lock; the work then runs without it so `set` never waits on it.
    *WANT.lock().unwrap_or_else(|e| e.into_inner()) = None;
    for (i, g) in GROUPS.iter().enumerate() {
        for pid in pids(g) {
            lighten(pid, false);
            if i == START || i == NOTIFY {
                wake(pid);
            }
        }
    }
    bing(false);
}

/// Windows is shutting down: only what it would remember, Bing in its search.
pub fn session_end() {
    bing(false);
}

fn watch() {
    unsafe { _ = CoInitializeEx(None, COINIT_MULTITHREADED) };
    let mut was = [false; 5];
    let mut was_bing: Option<bool> = None;
    loop {
        let Some(o) = *WANT.lock().unwrap_or_else(|e| e.into_inner()) else { return };
        let want = wants(&o);
        // Bing out of Windows' search (or back): the registry and its restart, once per change.
        if was_bing != Some(o.bing) {
            was_bing = Some(o.bing);
            bing(o.bing);
        }
        let mut roots = Vec::new();
        for (i, g) in GROUPS.iter().enumerate() {
            if want[i] || was[i] {
                let pids = pids(g);
                if want[i] {
                    note_awake(&pids);
                }
                for pid in pids {
                    // The settings changed meanwhile (put back, or this switch off): stop at once.
                    if wishing(i) != want[i] {
                        break;
                    }
                    lighten(pid, want[i]);
                    if (i == START || i == NOTIFY) && !want[i] {
                        wake(pid);
                    }
                }
            }
            if want[i] {
                roots.extend(procs().into_iter().filter(|p| g.iter().any(|n| p.2.eq_ignore_ascii_case(n))).map(|p| p.0));
            }
        }
        was = want;
        let mut handles = vec![HANDLE(*WAKE.lock().unwrap_or_else(|e| e.into_inner()) as _)];
        handles.extend(roots.iter().take(63).filter_map(|&pid| unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid).ok() }));
        let mut idle = Vec::new();
        let r = loop {
            // Look in on the parts that can be rested even when only Widgets or Copilot are on:
            // their pages creep back in while they run.
            let again = if want.iter().any(|&w| w) { doze(&want, &mut idle) } else { INFINITE };
            let r = unsafe { WaitForMultipleObjects(&handles, false, again) };
            if r != WAIT_TIMEOUT {
                break r;
            }
        };
        for h in &handles[1..] {
            unsafe { _ = CloseHandle(*h) };
        }
        if r != WAIT_OBJECT_0 {
            std::thread::sleep(Duration::from_secs(3)); // one ended: Explorer starts it again
        }
    }
}

/// Start and the notifications (those `want`ed) asleep and out of RAM, and search out of RAM. `idle`: those awake and
/// showing nothing at the last look; still so at this one, they sleep (never one waking up to show
/// something). How long until the next look, ms: soon while one is on its way.
fn doze(want: &[bool; 5], idle: &mut Vec<u32>) -> u32 {
    if WANT.lock().unwrap_or_else(|e| e.into_inner()).is_none() {
        return INFINITE; // quitting; `set` wakes it
    }
    // WANT is not held while this runs: `set` (the UI thread, on every settings change) takes it,
    // and one COM call here (a suspend) can take seconds. `wishing` is checked before each rest
    // instead, so nothing falls asleep after `restore` or a switch went off.
    let (was, mut soon) = (std::mem::take(idle), false);
    let all = procs(); // (the dear part: every process there is)
    let running = |i: usize| all.iter().filter(move |p| p.2.eq_ignore_ascii_case(GROUPS[i][0])).map(|p| p.0);
    // Search, Widgets and Copilot can't sleep (Search also draws the emoji and clipboard panels):
    // what they took while they were open goes out of RAM once they show nothing, and again when
    // it creeps back in.
    for i in [SEARCH, 2, 3].into_iter().filter(|&i| want[i]) {
        for pid in running(i) {
            if !wishing(i) {
                break;
            }
            if now(pid).is_some_and(|n| n.ram > 8) && !showing(pid) {
                lighten(pid, true);
            }
        }
    }
    for i in [START, NOTIFY].into_iter().filter(|&i| want[i]) {
        for pid in running(i) {
            if !wishing(i) {
                break;
            }
            let Some((debug, pkg)) = package(pid) else { continue };
            unsafe {
                if debug.GetPackageExecutionState(&pkg).is_ok_and(|s| s == PES_SUSPENDED) {
                    if now(pid).is_some_and(|n| n.ram > 0) && wishing(i) {
                        lighten(pid, true);
                    }
                } else if !showing(pid) {
                    if !wishing(i) {
                        break;
                    }
                    if was.contains(&pid) {
                        // Windows only suspends a package in debug mode: without EnableDebugging
                        // Suspend fails and the package never sleeps. Debug mode goes off again at
                        // once, so Windows still resumes the package when the user opens it.
                        let enabled = debug.EnableDebugging(&pkg, PCWSTR::null(), PCWSTR::null()).is_ok();
                        let ok = enabled && debug.Suspend(&pkg).is_ok();
                        if enabled {
                            let _ = debug.DisableDebugging(&pkg);
                        }
                        soon |= ok;
                    } else {
                        idle.push(pid);
                    }
                }
            }
        }
    }
    if soon || !idle.is_empty() { 2000 } else { 30_000 }
}

/// Switch `i` is still wanted (the settings didn't turn it off or put everything back meanwhile).
fn wishing(i: usize) -> bool {
    match *WANT.lock().unwrap_or_else(|e| e.into_inner()) {
        Some(o) => wants(&o)[i],
        None => false,
    }
}

/// Process `pid` has something on the screen. Its windows are always there, "cloaked" while
/// they're closed.
fn showing(pid: u32) -> bool {
    let mut h = None;
    // Not `EnumWindows`: it leaves these out.
    while let Ok(w) = unsafe { FindWindowExW(None, h, w!("Windows.UI.Core.CoreWindow"), None) } {
        let mut of = 0;
        unsafe { GetWindowThreadProcessId(w, Some(&mut of)) };
        if of == pid && unsafe { IsWindowVisible(w) }.as_bool() && !super::apps::cloaked(w) {
            return true;
        }
        h = Some(w);
    }
    false
}

/// Awake again, if it slept.
fn wake(pid: u32) {
    if let Some((debug, pkg)) = package(pid) {
        unsafe {
            // Resume needs debug mode too (the same rule as Suspend); it is off again at once.
            let enabled = debug.EnableDebugging(&pkg, PCWSTR::null(), PCWSTR::null()).is_ok();
            _ = debug.Resume(&pkg);
            if enabled {
                _ = debug.DisableDebugging(&pkg);
            }
        }
    }
}

/// What puts process `pid`'s package to sleep, and the package's full name.
fn package(pid: u32) -> Option<(IPackageDebugSettings, HSTRING)> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let (mut name, mut n) = ([0u16; 256], 256);
        let r = GetPackageFullName(h, &mut n, Some(PWSTR(name.as_mut_ptr())));
        _ = CloseHandle(h);
        r.ok().ok()?;
        Some((CoCreateInstance(&PackageDebugSettings, None, CLSCTX_ALL).ok()?, HSTRING::from_wide(&name[..n.saturating_sub(1) as usize])))
    }
}

/// (pid, parent, exe name) of every process.
fn procs() -> Vec<(u32, u32, String)> {
    let mut out = Vec::new();
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return out };
        let mut e = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut ok = Process32FirstW(snap, &mut e).is_ok();
        while ok {
            let n = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(e.szExeFile.len());
            out.push((e.th32ProcessID, e.th32ParentProcessID, String::from_utf16_lossy(&e.szExeFile[..n])));
            ok = Process32NextW(snap, &mut e).is_ok();
        }
        _ = CloseHandle(snap);
    }
    out
}

/// The names of this session's processes (another user's, signed in too, aren't in it).
pub(crate) fn session_procs() -> Vec<String> {
    use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
    let of = |pid: u32| {
        let mut s = 0;
        unsafe { ProcessIdToSessionId(pid, &mut s) }.is_ok().then_some(s)
    };
    let mine = of(std::process::id());
    procs().into_iter().filter(|p| of(p.0) == mine).map(|p| p.2).collect()
}

/// The processes named `names` and everything they started (their web views' processes).
/// ponytail: by parent pid alone; a pid reused after its parent died could pull in a stranger
/// (only into efficiency mode). Check creation times if that ever shows.
fn pids(names: &[&str]) -> Vec<u32> {
    let all = procs();
    let mut out: Vec<u32> = all.iter().filter(|p| names.iter().any(|n| p.2.eq_ignore_ascii_case(n))).map(|p| p.0).collect();
    loop {
        let more: Vec<u32> = all.iter().filter(|p| out.contains(&p.1) && !out.contains(&p.0) && p.0 != 0).map(|p| p.0).collect();
        if more.is_empty() {
            return out;
        }
        out.extend(more);
    }
}

/// Into efficiency mode with its memory given back, or out of it.
fn lighten(pid: u32, on: bool) {
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_SET_INFORMATION | PROCESS_SET_QUOTA, false, pid) else { return };
        let speed = if on { PROCESS_POWER_THROTTLING_EXECUTION_SPEED } else { 0 };
        let eco = PROCESS_POWER_THROTTLING_STATE { Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION, ControlMask: speed, StateMask: speed };
        _ = SetProcessInformation(h, ProcessPowerThrottling, &eco as *const _ as _, size_of_val(&eco) as u32);
        let mem = MEMORY_PRIORITY_INFORMATION { MemoryPriority: if on { MEMORY_PRIORITY_VERY_LOW } else { MEMORY_PRIORITY_NORMAL } };
        _ = SetProcessInformation(h, ProcessMemoryPriority, &mem as *const _ as _, size_of_val(&mem) as u32);
        _ = SetPriorityClass(h, if on { IDLE_PRIORITY_CLASS } else { NORMAL_PRIORITY_CLASS });
        if on {
            _ = SetProcessWorkingSetSize(h, usize::MAX, usize::MAX); // its pages out of RAM
        }
        _ = CloseHandle(h);
    }
}

/* ---------------- What it saves ---------------- */

/// A process as it is now: when it started, its own memory in RAM in MB (Task Manager's "Memory"),
/// and whether it's in efficiency mode already.
struct Now {
    start: u64,
    ram: u32,
    rested: bool,
}

fn now(pid: u32) -> Option<Now> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut m = PROCESS_MEMORY_COUNTERS_EX2 { cb: size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32, ..Default::default() };
        let (mut start, mut a, mut b, mut c) = <(FILETIME, FILETIME, FILETIME, FILETIME)>::default();
        let ok = GetProcessMemoryInfo(h, &mut m as *mut _ as *mut PROCESS_MEMORY_COUNTERS, m.cb).is_ok()
            && GetProcessTimes(h, &mut start, &mut a, &mut b, &mut c).is_ok();
        let rested = GetPriorityClass(h) == IDLE_PRIORITY_CLASS.0;
        _ = CloseHandle(h);
        let start = (start.dwHighDateTime as u64) << 32 | start.dwLowDateTime as u64;
        ok.then_some(Now { start, ram: (m.PrivateWorkingSetSize >> 20) as u32, rested })
    }
}

/// What a process took awake, in MB, just before Z LAG Dock put it to rest. It's that process only
/// while it started when this says (Windows reuses pids).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Awake {
    pid: u32,
    start: u64,
    mb: u32,
}

/// The dock writes it, Settings (another process) reads it: a line "pid start mb" each.
fn rest_file() -> std::path::PathBuf {
    std::env::temp_dir().join("Z LAG Dock-rest-state")
}

fn read_awake(text: &str) -> Vec<Awake> {
    let line = |l: &str| {
        let mut w = l.split(' ');
        Some(Awake { pid: w.next()?.parse().ok()?, start: w.next()?.parse().ok()?, mb: w.next()?.parse().ok()? })
    };
    text.lines().filter_map(line).collect()
}

/// `new` among the noted. The same process measured again (Z LAG Dock restarted: its memory is only
/// coming back) keeps the most it took.
fn note(all: &mut Vec<Awake>, new: Awake) {
    let mb = all.iter().find(|a| (a.pid, a.start) == (new.pid, new.start)).map_or(0, |a| a.mb);
    all.retain(|a| a.pid != new.pid);
    all.push(Awake { mb: new.mb.max(mb), ..new });
}

/// What `pid` took awake, if it was measured; never less than `now`.
fn awake_mb(all: &[Awake], pid: u32, now: &Now) -> u32 {
    all.iter().find(|a| (a.pid, a.start) == (pid, now.start)).map_or(now.ram, |a| a.mb.max(now.ram))
}

/// About to rest `pids`: note what they take, those not resting yet.
fn note_awake(pids: &[u32]) {
    let awake: Vec<Awake> = pids.iter().filter_map(|&pid| now(pid).filter(|n| !n.rested).map(|n| Awake { pid, start: n.start, mb: n.ram })).collect();
    if awake.is_empty() {
        return;
    }
    let mut all = read_awake(&std::fs::read_to_string(rest_file()).unwrap_or_default());
    let alive = procs();
    all.retain(|a| alive.iter().any(|p| p.0 == a.pid));
    for a in awake {
        note(&mut all, a);
    }
    let text: String = all.iter().map(|a| format!("{} {} {}\n", a.pid, a.start, a.mb)).collect();
    _ = std::fs::write(rest_file(), text); // not written: only the figures miss it
}

/// One switch's processes now, in MB of RAM as Task Manager shows them: `ram`, what they take;
/// `before`, what they took when Z LAG Dock put them to rest (the same, not measured).
/// `rested`: Z LAG Dock has them in efficiency mode.
#[derive(Clone, Copy, Debug, Default, serde::Serialize)]
pub struct Use {
    pub running: bool,
    pub rested: bool,
    pub before: u32,
    pub ram: u32,
}

impl Use {
    /// What Z LAG Dock frees now.
    pub fn freed(&self) -> u32 {
        if self.rested { self.before.saturating_sub(self.ram) } else { 0 }
    }
}

/// Each switch's processes now (`GROUPS`' order). ~1 ms.
pub fn usage() -> [Use; 5] {
    let awake = read_awake(&std::fs::read_to_string(rest_file()).unwrap_or_default());
    std::array::from_fn(|i| {
        let mut u = Use::default();
        for pid in pids(GROUPS[i]) {
            let Some(n) = now(pid) else { continue };
            // The group's own process decides. Start and notifications are rested only when
            // Windows says their package is really suspended; the rest, when they're in
            // efficiency mode (their web views inherit its priority).
            if !u.running {
                u.rested = if i == START || i == NOTIFY { suspended(pid) } else { n.rested };
            }
            u.running = true;
            u.before += awake_mb(&awake, pid, &n);
            u.ram += n.ram;
        }
        u
    })
}

/// The package `pid` belongs to is suspended: by Z LAG Dock's `Suspend` or by Windows itself.
fn suspended(pid: u32) -> bool {
    let Some((debug, pkg)) = package(pid) else { return false };
    unsafe { debug.GetPackageExecutionState(&pkg).is_ok_and(|s| s == PES_SUSPENDED) }
}

/* ---------------- Bing in Windows' search ---------------- */

/// Windows 10's switch, and the policy Windows 11's search reads.
const VALUES: [(&str, &str, u32); 2] = [
    (r"Software\Microsoft\Windows\CurrentVersion\Search", "BingSearchEnabled", 0),
    (r"Software\Policies\Microsoft\Windows\Explorer", "DisableSearchBoxSuggestions", 1),
];

/// What the values were before Z LAG Dock changed them ("-": none), so a crash can't keep them.
fn state_file() -> std::path::PathBuf {
    std::env::temp_dir().join("Z LAG Dock-bing-state")
}

fn get(key: &str, name: &str) -> Option<u32> {
    let (mut v, mut n) = (0u32, 4u32);
    let r = unsafe { RegGetValueW(HKEY_CURRENT_USER, &HSTRING::from(key), &HSTRING::from(name), RRF_RT_REG_DWORD, None, Some(&mut v as *mut _ as _), Some(&mut n)) };
    r.is_ok().then_some(v)
}

fn put(key: &str, name: &str, v: Option<u32>) {
    unsafe {
        match v {
            Some(v) => _ = RegSetKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(key), &HSTRING::from(name), REG_DWORD.0, Some(&v as *const _ as _), 4),
            None => _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(key), &HSTRING::from(name)),
        }
    }
}

/// Bing out of Windows' search (`off`), or back as it was. Windows' search reads these when it
/// starts: it's restarted (Explorer starts it again at once) only if something changed.
fn bing(off: bool) {
    let file = state_file();
    let changed = if off {
        if !file.exists() {
            let was: Vec<String> = VALUES.iter().map(|(k, n, _)| get(k, n).map_or("-".into(), |v| v.to_string())).collect();
            if std::fs::write(&file, was.join(",")).is_err() {
                return; // nowhere to keep them: don't change them
            }
        }
        let mut changed = false;
        for (k, n, v) in VALUES {
            if get(k, n) != Some(v) {
                put(k, n, Some(v));
                changed = true;
            }
        }
        changed
    } else {
        let Ok(was) = std::fs::read_to_string(&file) else { return };
        for ((k, n, _), w) in VALUES.iter().zip(was.split(',')) {
            put(k, n, w.parse().ok());
        }
        _ = std::fs::remove_file(&file);
        true
    };
    if changed {
        for p in procs().into_iter().filter(|p| p.2.eq_ignore_ascii_case("SearchHost.exe")) {
            unsafe {
                if let Ok(h) = OpenProcess(PROCESS_TERMINATE, false, p.0) {
                    _ = TerminateProcess(h, 0);
                    _ = CloseHandle(h);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_process_took_awake() {
        let mut all = read_awake("10 111 300\nnonsense\n20 222\n30 333 40\n");
        assert_eq!(all, [Awake { pid: 10, start: 111, mb: 300 }, Awake { pid: 30, start: 333, mb: 40 }]);
        // Measured again, half awake: the most it took stays. Another process with its pid: its own.
        note(&mut all, Awake { pid: 10, start: 111, mb: 25 });
        note(&mut all, Awake { pid: 30, start: 999, mb: 12 });
        let now = |start, ram| Now { start, ram, rested: true };
        assert_eq!((awake_mb(&all, 10, &now(111, 35)), awake_mb(&all, 30, &now(999, 5))), (300, 12));
        // Not measured, or taking more since (opened): what it takes now, nothing freed.
        assert_eq!((awake_mb(&all, 40, &now(1, 7)), awake_mb(&all, 30, &now(999, 50))), (7, 50));
        assert_eq!(Use { running: true, rested: true, before: 312, ram: 40 }.freed(), 272);
        assert_eq!(Use { running: true, rested: false, before: 312, ram: 40 }.freed(), 0);
    }

    /// Lightens this machine's Windows search for a moment and puts it back. `cargo test -p zlagdock-core debloat -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn lightens_and_restores() {
        let p = pids(GROUPS[1]);
        assert!(!p.is_empty(), "Windows' search isn't running");
        for &pid in &p {
            lighten(pid, true);
        }
        println!("lightened {} processes of SearchHost", p.len());
        for &pid in &p {
            lighten(pid, false);
        }
    }
}
