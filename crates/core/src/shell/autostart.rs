//! "Run at Windows startup", per-user, no admin. Two parts:
//! - The value under HKCU\...\Run ("<dock exe>" --autostart) is the switch: Windows' Startup apps
//!   page and Task Manager list it and can turn it off (StartupApproved), the installer writes it,
//!   the uninstaller deletes it. It's also the fallback start.
//! - A scheduled task "at log on" for this user ("<dock exe>" --autostart --logon) is the fast
//!   start. Explorer starts Run apps late: after the desktop settles, one after another, often
//!   10-30 s in. The task starts us with the session; the Run start then finds us running and exits.
//!   The task obeys the switch: with the value gone or turned off it removes itself and exits.
//! - The proxy shim (ZLagDockShim.dll, apps/shim): Explorer loads it as a shell service object
//!   while the shell itself is coming up, and it starts "<dock exe>" --autostart at once. The
//!   earliest start of the three; the others stay as fallbacks. It obeys the same switch (it
//!   checks the Run value and StartupApproved before starting anything).
//!
//! The task goes through the Task Scheduler's COM API (ITaskService), always off the UI thread. Not
//! schtasks.exe: an unsigned exe that runs schtasks /create with an XML it dropped in %TEMP% is what
//! malware does, and antivirus heuristics flagged Z LAG Dock.exe for it. The NSIS uninstaller deletes
//! both (installer/hooks.nsi).

use std::{path::Path, thread, time::Duration};
use windows::Win32::Foundation::ERROR_FILE_NOT_FOUND;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoUninitialize,
};
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, REG_SZ, RRF_RT_REG_BINARY, RRF_RT_REG_SZ,
    RegDeleteKeyValueW, RegDeleteTreeW, RegGetValueW, RegSetKeyValueW,
};
use windows::Win32::System::TaskScheduler::{
    ITaskFolder, ITaskService, TASK_CREATE_OR_UPDATE, TASK_LOGON_INTERACTIVE_TOKEN, TaskScheduler,
};
use windows::Win32::System::Variant::VARIANT;
use windows::core::{BSTR, HSTRING};

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// Startup apps / Task Manager's switch for each Run value: first byte odd = turned off.
const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
const NAME: &str = "Z LAG Dock";
/// The proxy shim's CLSID (apps/shim, installer/installer.nsi and install.ps1 keep the same).
pub const SHIM_CLSID: &str = "{7C3A9E52-4D6B-4F1A-9E8D-2B5C6A7D8E9F}";
const SSO: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\ShellServiceObjects";
const DELAY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\ShellServiceObjectDelayLoad";
/// The task's arguments: a short-lived check that starts the dock if it isn't running, then exits.
/// Keeping the action short-lived is what lets the task's repetition fire (a long-running dock
/// would hold the instance and never repeat), so a killed dock comes back within about a minute.
const TASK_ARGS: &str = "--ensure-running";

fn cmd_for(exe: &Path) -> String {
    format!("\"{}\" --autostart", exe.display())
}

fn set_at(key: &str, name: &str, data: &str) -> windows::core::Result<()> {
    let w: Vec<u16> = data.encode_utf16().chain([0]).collect();
    unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            &HSTRING::from(key),
            &HSTRING::from(name),
            REG_SZ.0,
            Some(w.as_ptr().cast()),
            (w.len() * 2) as u32,
        )
        .ok()
    }
}

fn get_at(key: &str, name: &str) -> Option<String> {
    let (key, name) = (HSTRING::from(key), HSTRING::from(name));
    let mut bytes = 0u32;
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            &key,
            &name,
            RRF_RT_REG_SZ,
            None,
            None,
            Some(&mut bytes),
        )
        .ok()
        .ok()?;
        let mut buf = vec![0u16; bytes as usize / 2];
        RegGetValueW(
            HKEY_CURRENT_USER,
            &key,
            &name,
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut bytes),
        )
        .ok()
        .ok()?;
        Some(
            String::from_utf16_lossy(&buf)
                .trim_end_matches('\0')
                .to_string(),
        )
    }
}

fn del_at(key: &str, name: &str) -> windows::core::Result<()> {
    let e =
        unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(key), &HSTRING::from(name)) };
    if e == ERROR_FILE_NOT_FOUND {
        Ok(())
    } else {
        e.ok()
    }
}

/// Turned off in Windows' Startup apps (or Task Manager): the value stays, flagged.
fn turned_off() -> bool {
    let (key, name) = (HSTRING::from(APPROVED), HSTRING::from(NAME));
    let mut buf = [0u8; 16];
    let mut bytes = buf.len() as u32;
    let ok = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            &key,
            &name,
            RRF_RT_REG_BINARY,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut bytes),
        )
        .is_ok()
    };
    ok && bytes > 0 && buf[0] & 1 == 1
}

/// What the registry says, not a cached flag: false if the value is gone, points at another exe or
/// is turned off in Windows' Startup apps.
pub fn autostart_get(exe: &Path) -> bool {
    get_at(RUN, NAME).is_some_and(|v| v == cmd_for(exe)) && !turned_off()
}

/// Debug builds refuse: the dev exe path would be registered and vanish on the next clean.
/// `exe` is the dock (the Settings process sets it, not for itself). Talks to the Task Scheduler: not on a UI thread.
pub fn autostart_set(exe: &Path, enabled: bool) -> Result<(), String> {
    if cfg!(debug_assertions) {
        return Err("only in the installed app".into());
    }
    if enabled {
        set_at(RUN, NAME, &cmd_for(exe)).map_err(|e| e.to_string())?;
        // Turned off in Startup apps earlier: on again (no flag = on).
        _ = del_at(APPROVED, NAME);
        // Without the task the Run value still starts us, only later.
        task_create(exe);
        shim_register(exe);
    } else {
        del_at(RUN, NAME).map_err(|e| e.to_string())?;
        shim_unregister();
        task_delete();
    }
    Ok(())
}

/// The dock at startup (off the UI thread): with the switch on, make sure the fast start is there
/// and points at this exe (installs that only wrote the Run value, an install that moved).
pub fn ensure_task(exe: &Path) {
    if autostart_get(exe) && !task_points_at(exe) {
        task_create(exe);
    }
    if autostart_get(exe) {
        shim_register(exe);
    }
}

/// Register ZLagDockShim.dll (beside `exe`) as a per-user shell service object, so Explorer
/// loads it at shell start and the shim starts the dock. No-op when the DLL isn't there
/// (an install from before it existed) or already registered.
fn shim_register(exe: &Path) {
    let Some(dll) = shim_path(exe) else { return };
    let dll = dll.display().to_string();
    // Every form Explorer looks for, rewritten always (an install that moved must not keep
    // pointing at the old folder): the shell-service-object key itself (its name and
    // `AutoStart`, which is what Explorer reads at shell start), the delay-load list in both
    // shapes (a value named by the CLSID, and one named with the CLSID as data), and the
    // standard per-user COM registration those activate through.
    let sso = format!("{SSO}\\{SHIM_CLSID}");
    let _ = set_at(&sso, "", "Z LAG Dock");
    let _ = set_at(&sso, "AutoStart", "");
    let _ = set_at(DELAY, "ZLagDock", SHIM_CLSID);
    let _ = set_at(DELAY, SHIM_CLSID, "");
    let clsid = format!("Software\\Classes\\CLSID\\{SHIM_CLSID}\\InprocServer32");
    let _ = set_at(&clsid, "", &dll);
    let _ = set_at(&clsid, "ThreadingModel", "Apartment");
}

/// The proxy shim for `exe` is installed and registered, so Explorer will load it at shell
/// start: the dock can then wait for the hosted instance instead of taking over as an exe.
pub fn shim_registered(exe: &Path) -> bool {
    shim_path(exe).is_some()
        && get_at(&format!("{SSO}\\{SHIM_CLSID}"), "AutoStart").is_some()
        && get_at(
            &format!("Software\\Classes\\CLSID\\{SHIM_CLSID}\\InprocServer32"),
            "",
        )
        .is_some()
}

/// The proxy shim DLL beside `exe`: `ZLagDockShim.dll`, or a versioned `ZLagDockShim-<version>.dll`
/// (the installer writes a new file on every update, since Explorer keeps the loaded one mapped),
/// the newest one there is.
fn shim_path(exe: &Path) -> Option<std::path::PathBuf> {
    let dir = exe.parent()?;
    let mut best: Option<(std::time::SystemTime, std::path::PathBuf)> = None;
    if let Ok(list) = std::fs::read_dir(dir) {
        for e in list.flatten() {
            let name = e.file_name().to_string_lossy().to_ascii_lowercase();
            if name.starts_with("zlagdockshim") && name.ends_with(".dll") {
                let t = e
                    .metadata()
                    .and_then(|m| m.modified())
                    .unwrap_or(std::time::SystemTime::UNIX_EPOCH);
                if best.as_ref().is_none_or(|(bt, _)| t > *bt) {
                    best = Some((t, e.path()));
                }
            }
        }
    }
    if let Some((_, p)) = best {
        return Some(p);
    }
    let plain = exe.with_file_name("ZLagDockShim.dll");
    plain.exists().then_some(plain)
}

fn shim_unregister() {
    let key = format!("{SSO}\\{SHIM_CLSID}");
    unsafe {
        _ = RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(key));
    }
    let clsid = format!("Software\\Classes\\CLSID\\{SHIM_CLSID}");
    unsafe {
        _ = RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(clsid));
    }
    let _ = del_at(DELAY, "ZLagDock");
    let _ = del_at(DELAY, SHIM_CLSID);
}

/// Started by the task (`--logon`): go on only with the switch on. Off, the task removes itself.
pub fn logon_allowed(exe: &Path) -> bool {
    let on = autostart_get(exe);
    if !on {
        task_delete();
    }
    on
}

/// `--autostart` fires while the shell is still coming up (the task's start even before Explorer
/// has a taskbar): hiding a taskbar that doesn't exist yet would do nothing. Wait for Explorer's,
/// and for its desktop, which comes after it: taking the taskbar over in between caught Explorer
/// halfway through starting. Max 60 s (a slow sign-in), checking every 100 ms (two FindWindow).
pub fn wait_for_shell() {
    let mut missing = 0;
    for i in 0..600 {
        if ready() {
            return;
        }
        // Once a second: the sign-in is over and there is no Explorer, or it died starting.
        if i % 10 == 9 {
            missing = if shell_missing() { missing + 1 } else { 0 };
            if missing == MISSING_S {
                start_shell();
            }
        }
        thread::sleep(Duration::from_millis(100));
    }
}

/// Just after signing in: Explorer gone, or never there, is started again, as one would from Task
/// Manager. Off the UI thread. Only for the first minute: later, whoever closes it knows why.
pub fn watch_shell() {
    let mut missing = 0;
    for _ in 0..60 {
        thread::sleep(Duration::from_secs(1));
        missing = if shell_missing() { missing + 1 } else { 0 };
        if missing == MISSING_S {
            start_shell();
        }
    }
}

/// How long without Explorer before starting it: Windows itself starts one that crashed again
/// within a second or two.
const MISSING_S: u32 = 8;

fn ready() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::GetShellWindow;
    crate::shell::taskbar::explorer_tray().is_some() && !unsafe { GetShellWindow() }.is_invalid()
}

/// No Explorer in this session and nobody about to start it.
fn shell_missing() -> bool {
    !ready() && no_shell(&crate::shell::debloat::session_procs()) && explorer_is_shell()
}

/// `userinit.exe` runs the sign-in scripts and then starts Explorer: until it's gone, it's on its way.
fn no_shell(running: &[String]) -> bool {
    !running.is_empty()
        && !running.iter().any(|n| {
            ["explorer.exe", "userinit.exe"]
                .iter()
                .any(|x| n.eq_ignore_ascii_case(x))
        })
}

/// Windows is set to use Explorer as its shell (another one: it isn't missing).
fn explorer_is_shell() -> bool {
    const WINLOGON: &str = r"Software\Microsoft\Windows NT\CurrentVersion\Winlogon";
    let machine = {
        let mut buf = [0u16; 260];
        let mut bytes = size_of_val(&buf) as u32;
        let ok = unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                &HSTRING::from(WINLOGON),
                &HSTRING::from("Shell"),
                RRF_RT_REG_SZ,
                None,
                Some(buf.as_mut_ptr().cast()),
                Some(&mut bytes),
            )
        };
        ok.is_ok()
            .then(|| String::from_utf16_lossy(&buf[..(bytes as usize / 2).min(buf.len())]))
    };
    get_at(WINLOGON, "Shell")
        .or(machine)
        .is_none_or(|s| s.to_lowercase().contains("explorer.exe"))
}

fn start_shell() {
    let windows = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into());
    _ = std::process::Command::new(format!("{windows}\\explorer.exe")).spawn();
}

/// Restart Explorer after the dock hosted in it hung: its UI thread is stuck for good inside
/// Explorer, and only a new Explorer process (which loads the shim and starts the dock again)
/// can bring the dock back. Windows starts Explorer again by itself; `start_shell` covers when
/// it doesn't. Runs in a helper process (`ZLagDock.exe --recover-shell`), off the stuck one.
pub fn restart_shell() {
    let windows = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into());
    _ = std::process::Command::new(format!("{windows}\\System32\\taskkill.exe"))
        .args(["/F", "/IM", "explorer.exe"])
        .status();
    // Windows restarts its shell by itself (AutoRestartShell), usually in a second or two. Give it
    // up to 8 s before starting explorer.exe ourselves: a second explorer.exe launched while the
    // shell is on its way opens only a folder window and leaves the desktop empty. Start it once.
    let mut started = false;
    for i in 0..100 {
        thread::sleep(Duration::from_millis(300));
        if ready() {
            return;
        }
        if i >= 25 && !started {
            start_shell();
            started = true;
        }
    }
}

/* ---------------- the scheduled task ---------------- */

/// Task names are machine-wide: one per user.
fn task_name() -> String {
    format!(
        "Z LAG Dock ({})",
        std::env::var("USERNAME").unwrap_or_default()
    )
}

/// DOMAIN\user (AzureAD\name on Entra accounts): the task's trigger and principal. Naming the user
/// is what lets a non-admin register a logon task (for any user it needs admin).
fn user_id() -> String {
    let v = |k: &str| std::env::var(k).unwrap_or_default();
    format!("{}\\{}", v("USERDOMAIN"), v("USERNAME"))
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Priority 4: normal. The default (7) is below normal, with low I/O and memory priority too, for
/// the dock's whole life. No time limit (the default stops it after 3 days), battery doesn't matter.
fn task_xml(exe: &Path, user: &str) -> String {
    let (exe, user) = (xml_escape(&exe.display().to_string()), xml_escape(user));
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo><Description>Starts Z LAG Dock with your session. Settings › General › Start with Windows.</Description></RegistrationInfo>
  <Triggers><LogonTrigger><Enabled>true</Enabled><UserId>{user}</UserId><Repetition><Interval>PT1M</Interval><StopAtDurationEnd>false</StopAtDurationEnd></Repetition></LogonTrigger></Triggers>
  <Principals><Principal id="Author"><UserId>{user}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>LeastPrivilege</RunLevel></Principal></Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>4</Priority>
    <RestartOnFailure><Interval>PT1M</Interval><Count>999</Count></RestartOnFailure>
  </Settings>
  <Actions Context="Author"><Exec><Command>"{exe}"</Command><Arguments>{TASK_ARGS}</Arguments></Exec></Actions>
</Task>
"#
    )
}

/// COM on this thread for one call: the callers are worker threads (Settings' blocking pool, the
/// dock's delayed check) and the dock's main thread before it sets up its own apartment.
struct Com(bool);

impl Com {
    fn init() -> Self {
        // S_OK / S_FALSE: ours to undo. RPC_E_CHANGED_MODE: the thread already has COM, use it.
        Com(unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok())
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

/// The root folder of the Task Scheduler, connected as the current user.
fn root() -> windows::core::Result<ITaskFolder> {
    unsafe {
        let svc: ITaskService = CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)?;
        let none = VARIANT::default();
        svc.Connect(&none, &none, &none, &none)?;
        svc.GetFolder(&BSTR::from(r"\"))
    }
}

/// The task is there and starts this exe.
fn task_points_at(exe: &Path) -> bool {
    let _com = Com::init();
    let xml = root().and_then(|f| unsafe { f.GetTask(&BSTR::from(task_name().as_str()))?.Xml() });
    let Ok(xml) = xml else { return false };
    let xml = xml.to_string();
    xml.contains(&xml_escape(&exe.display().to_string()))
        && xml.contains(TASK_ARGS)
        && xml.contains("<Priority>4</Priority>")
        && xml.contains("<RestartOnFailure>")
        && xml.contains("<Repetition>")
}

/// Registered with the principal the XML names (this user, interactive, least privilege): what a
/// non-admin may register.
fn task_create(exe: &Path) {
    let _com = Com::init();
    let none = VARIANT::default();
    _ = root().and_then(|f| unsafe {
        f.RegisterTask(
            &BSTR::from(task_name().as_str()),
            &BSTR::from(task_xml(exe, &user_id()).as_str()),
            TASK_CREATE_OR_UPDATE.0,
            &none,
            &none,
            TASK_LOGON_INTERACTIVE_TOKEN,
            &none,
        )
    });
}

pub fn task_delete() {
    let _com = Com::init();
    _ = root().and_then(|f| unsafe { f.DeleteTask(&BSTR::from(task_name().as_str()), 0) });
}

/* ---------------- restart suppression ---------------- */

/// A clean exit (installer / WM_CLOSE) writes this so the scheduled "ensure running" check does not
/// start the dock back up while an install/update is closing it. End Task kills the process, so it
/// never writes the marker and the next check brings the dock back.
/// How long a suppress marker keeps the dock from auto-restarting.
const SUPPRESS_TTL: u64 = 600;

fn suppress_path() -> std::path::PathBuf {
    crate::settings::dir().join("no-restart-until")
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

/// Mark the dock as not to be auto-restarted for a short while (used by the installer before it
/// closes the dock, so a kill mid-install does not bring it back).
pub fn suppress_restart(_secs: u64) {
    let p = suppress_path();
    if let Some(dir) = p.parent() {
        _ = std::fs::create_dir_all(dir);
    }
    _ = std::fs::write(p, "");
}

pub fn restart_suppressed() -> bool {
    let Ok(meta) = std::fs::metadata(suppress_path()) else {
        return false;
    };
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    now_secs() < mtime.saturating_add(SUPPRESS_TTL)
}

pub fn clear_restart_suppress() {
    _ = std::fs::remove_file(suppress_path());
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Explorer isn't missing while Windows is still about to start it, nor when nothing could be read.
    #[test]
    fn a_missing_shell_is_told_from_one_on_its_way() {
        let running = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert!(no_shell(&running(&["svchost.exe", "ZLagDock.exe"])));
        assert!(!no_shell(&running(&["Explorer.EXE", "ZLagDock.exe"])));
        assert!(!no_shell(&running(&["userinit.exe", "ZLagDock.exe"])));
        assert!(!no_shell(&[]));
        assert!(!shell_missing()); // here, now
        assert!(
            crate::shell::debloat::session_procs()
                .iter()
                .any(|n| n.eq_ignore_ascii_case("explorer.exe"))
        );
    }

    #[test]
    fn command_is_quoted_with_flag() {
        assert_eq!(
            cmd_for(Path::new(r"C:\Program Files\Z LAG Dock\Z LAG Dock.exe")),
            r#""C:\Program Files\Z LAG Dock\Z LAG Dock.exe" --autostart"#
        );
    }

    #[test]
    fn task_xml_names_the_user_and_exe() {
        let x = task_xml(Path::new(r"C:\a&b\Z LAG Dock.exe"), r"AzureAD\Joan");
        assert!(x.contains(r#"<Command>"C:\a&amp;b\Z LAG Dock.exe"</Command>"#));
        assert_eq!(x.matches(r"<UserId>AzureAD\Joan</UserId>").count(), 2);
        assert!(x.contains("<Arguments>--ensure-running</Arguments>"));
        assert!(x.contains("<Priority>4</Priority>"));
        assert!(x.contains("<Repetition>"));
    }

    #[test]
    fn registry_round_trip() {
        let key = r"Software\Z LAG Dock-test";
        let v = r#""C:\x y\Z LAG Dock.exe" --autostart"#;
        set_at(key, "t", v).unwrap();
        assert_eq!(get_at(key, "t").as_deref(), Some(v));
        del_at(key, "t").unwrap();
        assert_eq!(get_at(key, "t"), None);
        del_at(key, "t").unwrap(); // already gone: still ok
        unsafe {
            _ = windows::Win32::System::Registry::RegDeleteKeyW(
                HKEY_CURRENT_USER,
                &HSTRING::from(key),
            )
        };
    }
}
