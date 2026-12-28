//! Z LAG Dock's dock as a library: the same code `ZLagDock.exe` runs (main.rs is a thin wrapper
//! over [`entry`]), and the code the proxy DLL (`apps/shim`) runs inside Explorer's process
//! ([`hosted_entry`]) — one resident dock per session either way, with no second process to keep
//! Z LAG Dock alive. Flags are exe-mode ones; hosted mode synthesizes `--autostart`.
//!
//! Slint (software renderer) in per-pixel-alpha layered windows, one per monitor, on its own
//! Win32 message loop, with zlagdock-core as the backend. See docs/architecture.md.

mod app; // the loop: docks, events, frames
mod apps; // app icons: the list, its tiles
mod intro; // told once: the welcome, what's new, Debloat's savings
mod crash; // what a panic leaves behind: crash.log
mod awake; // keep awake: the session's request to stay on
mod keyhook; // the Win key alone opens Z LAG Dock's Start menu
mod lang; // UI language of the dock's own strings
mod bar; // the dock window per monitor, magnifier, glass
mod platform; // Slint on bare Win32: layered windows, input, wake-ups
mod popups; // context menus, window previews
mod settings_app; // Settings: `--settings`, its own process
mod settings_proc; // the Settings process + the dock's own tray icon
mod tray; // the notification area
mod ui; // the .slint components
mod widgets; // one module per widget type

use std::path::PathBuf;
use std::sync::OnceLock;
use std::sync::atomic::Ordering;
use windows::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE};
use windows::Win32::System::Ole::OleInitialize;
use windows::Win32::System::Threading::{CreateEventW, CreateMutexW, EVENT_MODIFY_STATE, OpenEventW, ResetEvent, SetEvent, WaitForSingleObject, INFINITE};
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};
use zlagdock_core::shell::{autostart, debloat, taskbar};

/// Where the transient jobs (Settings, restore, the URL scheme) find ZLagDock.exe: this
/// process's own exe, or — hosted inside Explorer, where the dock has no exe of its own —
/// ZLagDock.exe beside the proxy DLL (set by [`hosted_entry`]).
static EXE_PATH: OnceLock<PathBuf> = OnceLock::new();

/// Set when the dock is on its way out for good: the UI watchdog stops.
static EXITING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Hosted: the exe beside the DLL that hosts us.
pub fn set_exe_path(p: PathBuf) {
    _ = EXE_PATH.set(p);
}

/// The exe to launch for Settings and the one-shot jobs (empty if none can be found).
pub fn exe_path() -> PathBuf {
    if let Some(p) = EXE_PATH.get() {
        return p.clone();
    }
    std::env::current_exe().unwrap_or_default()
}

/// Ask a hosted dock (inside Explorer) to come back: set its restart event. False: none is about
/// (the caller then runs as its own process, the old way). A running dock ignores the signal —
/// [`hosted_entry`] resets the event after each run — so this is also the quiet no-op a second
/// `--autostart` (the Run value at logon, after the DLL already started us) should be.
fn signal_host() -> bool {
    unsafe {
        let Ok(h) = OpenEventW(EVENT_MODIFY_STATE, false, windows::core::w!(r"Local\ZLagDockRestart")) else { return false };
        _ = SetEvent(h);
        _ = CloseHandle(h);
        true
    }
}

/// Ask for the hosted dock for up to `tries` tenths of a second: Explorer loads the proxy DLL
/// while the shell starts, and the task and the Run value can come before it is there.
fn signal_host_wait(tries: u32) -> bool {
    for _ in 0..tries {
        if signal_host() {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    false
}

/// The event a hosted dock holds open only while the dock runs: a plain start reads it to tell
/// a running dock (open Settings below) from a dormant one (wake it, no new exe dock).
fn host_running() -> bool {
    unsafe {
        match OpenEventW(EVENT_MODIFY_STATE, false, windows::core::w!(r"Local\ZLagDockRunning")) {
            Ok(h) => {
                _ = CloseHandle(h);
                true
            }
            Err(_) => false,
        }
    }
}

/// True when a standalone dock process currently holds the single-instance mutex.
fn dock_mutex_exists() -> bool {
    unsafe {
        match CreateMutexW(None, false, windows::core::w!(r"Local\zlagdock-dock")) {
            Ok(h) => {
                let exists = GetLastError() == ERROR_ALREADY_EXISTS;
                _ = CloseHandle(h);
                exists
            }
            Err(_) => false,
        }
    }
}

fn running_event() -> HANDLE {
    unsafe { CreateEventW(None, true, false, windows::core::w!(r"Local\ZLagDockRunning")).unwrap_or_default() }
}

/// The restart event, created once (manual reset: a signal waits until [`hosted_entry`] resets it
/// after the run it woke, so one raised while the dock runs wakes nothing).
static RESTART: OnceLock<usize> = OnceLock::new();

fn restart_event() -> HANDLE {
    HANDLE(*RESTART.get_or_init(|| unsafe { CreateEventW(None, true, false, windows::core::w!(r"Local\ZLagDockRestart")).map_or(0, |h| h.0 as usize) }) as *mut std::ffi::c_void)
}

/// Inside Explorer (the proxy DLL): point the dock at the DLL's module and the exe beside it,
/// then run the dock on this thread until it quits, give the shell back, and wait to be asked
/// again (`ZLagDock.exe --autostart` signals the restart event). A panic unwinds to here —
/// logged by the crash hook, the tray given back below once it has unwound — instead of taking
/// Explorer down with the dock.
pub fn hosted_entry(module: usize) -> i32 {
    platform::set_module(module);
    zlagdock_core::shell::apps::set_hosted(true);
    set_exe_path(exe_beside());
    let ev = restart_event();
    let mut backoff = 2000u32;
    watch_hosted_ui();
    crate::crash::note("hosted dock starting in Explorer");
    loop {
        // Explorer loads this shim while the shell comes up: hide the stock taskbar before the
        // dock is built, so it never sits on screen while the bar starts or comes back.
        zlagdock_core::shell::taskbar::hide();
        // Open only while the dock runs: a plain start in that time means "already running".
        let running = running_event();
        let started = std::time::Instant::now();
        let run = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| entry(vec!["ZLagDock".into(), "--autostart".into()], true)));
        let (crashed, code) = match run {
            Ok(code) => (false, code),
            Err(_) => (true, 0),
        };
        unsafe {
            if !running.0.is_null() {
                _ = CloseHandle(running);
            }
        }
        if crashed {
            // Keep Windows' taskbar and notifications hidden while the dock comes back: only its
            // tray is stopped. Done here, after unwinding, not in the panic hook: a hook that
            // takes locks can deadlock on one the panicking thread still holds.
            zlagdock_core::shell::tray::stop();
            zlagdock_core::shell::taskbar::hide();
        } else {
            crate::crash::note(&format!("hosted dock stopped (code {code})"));
        }
        unsafe {
            _ = ResetEvent(ev);
            // A crash is not a quit: bring the dock back on its own after a pause instead of
            // staying down until something asks again. The pause doubles while the dock dies at
            // once (up to a minute), so a broken dock doesn't burn a core inside Explorer; one
            // that ran for a while starts its pause over. A clean exit waits for the ask.
            let wait = if crashed {
                if started.elapsed() < std::time::Duration::from_secs(5) {
                    backoff = (backoff * 2).min(60_000);
                } else {
                    backoff = 2000;
                }
                backoff
            } else {
                backoff = 2000;
                INFINITE
            };
            _ = WaitForSingleObject(ev, wait);
        }
    }
}

/// ZLagDock.exe beside the DLL hosting us (the installer's folder).
fn exe_beside() -> PathBuf {
    use windows::Win32::System::LibraryLoader::GetModuleFileNameW;
    let mut buf = [0u16; 1024];
    let n = unsafe { GetModuleFileNameW(Some(platform::module().into()), &mut buf) } as usize;
    if n == 0 {
        return PathBuf::new();
    }
    match PathBuf::from(String::from_utf16_lossy(&buf[..n])).parent() {
        Some(d) => d.join("ZLagDock.exe"),
        None => PathBuf::new(),
    }
}

/// The dock, as `ZLagDock.exe`'s main (hosted: from [`hosted_entry`], `args` synthesized).
///
/// Flags:
///   --dev-overlay        don't touch the shell: no taskbar hiding, no appbar strip, no tray,
///                        nothing restored on exit (run it next to the installed Z LAG Dock)
///   --restore-taskbar    give the taskbar (and Windows' notification banners) back (after a crash / kill) and exit
///   --restore-taskband   Explorer's taskbar gets the apps' badges and progress back (uninstall) and exit
///   --autostart          started by Windows: wait for Explorer first (hosted: wake the hosted dock)
///   --updated            started by the installer after an update asked from Settings: Settings
///                        opens again (on what's new, or General: intro.rs)
///   --logon              ...by the "at log on" task (crates/core/src/shell/autostart.rs): only
///                        with Start with Windows still on
///   --lift <px>          sit this many logical px away from the screen edge
///   --sweep-after <s> --sweep-secs <s>   synthetic hover, for measuring the magnifier
///   --frame-times        print, while something moves, what each frame took (stderr)
///   --quit-after <s>     exit by itself
///   --config-dir <path>  read and write settings.json / state.json there instead of
///                        %APPDATA%\ZLagDock (dev/widgets: one of every widget)
///   --respawn            internal: the watchdog started this after the old dock hung
///   --settings [page [item]]   Settings instead of the bar (settings_app): a process of its own
///
/// One shell-mode dock per session (named mutex): a second start opens Settings and exits (with
/// --autostart it just exits). --dev-overlay instances skip the check, so they can run next to it.
/// The single-instance mutex's handle when this process took it (leaked: it guards the dock
/// for the process's life; a hosted re-entry finds it here and simply runs on).
static DOCK_MUTEX: OnceLock<usize> = OnceLock::new();

/// Take the dock's single-instance mutex. False: this process holds it now. True: another
/// instance holds it. A plain start exits at once; the hosted dock waits for the holder to go
/// (an exe that became the dock only because no host answered its probe leaves when next asked
/// with `--autostart`), instead of silently duplicating or staying dormant forever.
fn mutex_taken(hosted: bool) -> bool {
    if DOCK_MUTEX.get().is_some() {
        return false;
    }
    for _ in 0..if hosted { 240 } else { 1 } {
        match unsafe { CreateMutexW(None, false, windows::core::w!(r"Local\zlagdock-dock")) } {
            Ok(h) if unsafe { GetLastError() } != ERROR_ALREADY_EXISTS => {
                _ = DOCK_MUTEX.set(h.0 as usize);
                return false;
            }
            Ok(h) => {
                unsafe { _ = CloseHandle(h) };
            }
            Err(_) => return true,
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    true
}

/// `ZLagDock.exe`'s main: run the dock, and after a panic bring it back by itself instead of
/// exiting. That keeps the stock taskbar and notifications hidden and the single-instance mutex
/// owned. A clean quit (WM_QUIT) returns its code. One-shot modes (`--settings`, restore) run once.
pub fn exe_main(args: Vec<String>) -> i32 {
    let once = args.iter().any(|a| matches!(a.as_str(), "--settings" | "--restore-taskbar" | "--restore-taskband" | "--ensure-running" | "--suppress-restart" | "--clear-restart-suppress"));
    let mut backoff = 1000u64;
    loop {
        let started = std::time::Instant::now();
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| entry(args.clone(), false))) {
            Ok(code) => return code,
            Err(_) => {
                if once {
                    return 1;
                }
                // The panic hook wrote crash.log (the panic text is not held up by any lock:
                // the hook only logs). The dock is back right below; the tray is given back
                // here, after unwinding, and Windows' taskbar and notifications stay hidden.
                zlagdock_core::shell::tray::stop();
                crate::crash::note("dock crashed (panic); restarting it");
                // Back off so a dock that dies at once doesn't spin.
                backoff = if started.elapsed() < std::time::Duration::from_secs(5) { (backoff * 2).min(30_000) } else { 1000 };
                std::thread::sleep(std::time::Duration::from_millis(backoff));
            }
        }
    }
}

/// Watch the UI thread of a standalone dock: a deadlock is not a panic, so nothing unwinds and
/// the process stays with no bar and the single-instance mutex held (then a new start opens
/// Settings or exits, and only Task Manager gets the dock back). After the thread misses two
/// probes, log it, start a fresh dock process to take over, and exit this one.
fn watch_ui() {
    // Once per process: a restart after a panic runs `entry` again and must not add a second one.
    static WATCH: std::sync::Once = std::sync::Once::new();
    WATCH.call_once(|| {
    _ = std::thread::Builder::new().name("watchdog".into()).spawn(|| {
        use windows::Win32::Foundation::{LPARAM, WPARAM};
        use windows::Win32::System::Threading::GetCurrentProcessId;
        use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, GetWindowThreadProcessId, SMTO_ABORTIFHUNG, SMTO_BLOCK, SendMessageTimeoutW, WM_NULL};
        let mut misses = 0u32;
        while !EXITING.load(Ordering::Relaxed) {
            std::thread::sleep(std::time::Duration::from_secs(4));
            if EXITING.load(Ordering::Relaxed) {
                return;
            }
            let Ok(h) = (unsafe { FindWindowW(zlagdock_core::shell::dock::CLASS, None) }) else { continue };
            // Only this process's dock window: another dock's (a hosted one, or one on its way
            // out) has its own watchdog, and its health says nothing of ours.
            let mut pid = 0u32;
            unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
            if pid != unsafe { GetCurrentProcessId() } {
                misses = 0;
                continue;
            }
            let mut out = 0usize;
            let ok = unsafe { SendMessageTimeoutW(h, WM_NULL, WPARAM(0), LPARAM(0), SMTO_ABORTIFHUNG | SMTO_BLOCK, 4000, Some(&mut out)) }.0 != 0;
            if ok {
                misses = 0;
                continue;
            }
            misses += 1;
            if misses < 2 {
                continue;
            }
            crate::crash::note("dock stopped answering (hung); restarting it");
            let exe = exe_path();
            if !exe.as_os_str().is_empty() {
                _ = std::process::Command::new(&exe).arg("--respawn").spawn();
            }
            std::thread::sleep(std::time::Duration::from_millis(300));
            std::process::exit(1);
        }
    });
    });
}

/// Watch the hosted dock's UI thread inside Explorer. A deadlock there is not a panic, so nothing
/// unwinds and hosted_entry never comes back: the dock stays stuck with no log and the stock
/// taskbar stays hidden behind a dead bar. After the thread misses two probes, write where it
/// stopped to crash.log and hand the recovery to a helper process: it restarts Explorer, whose
/// shim starts a fresh dock. Once per Explorer process.
fn watch_hosted_ui() {
    static WATCH: std::sync::Once = std::sync::Once::new();
    WATCH.call_once(|| {
        _ = std::thread::Builder::new().name("hosted-watchdog".into()).spawn(|| {
            use windows::Win32::Foundation::{LPARAM, WPARAM};
            use windows::Win32::System::Threading::GetCurrentProcessId;
            use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, GetWindowThreadProcessId, SMTO_ABORTIFHUNG, SMTO_BLOCK, SendMessageTimeoutW, WM_NULL};
            let mut misses = 0u32;
            loop {
                std::thread::sleep(std::time::Duration::from_secs(4));
                let Ok(h) = (unsafe { FindWindowW(zlagdock_core::shell::dock::CLASS, None) }) else { misses = 0; continue };
                // Another process's dock (an exe fallback) has its own watchdog; not ours to probe.
                let mut pid = 0u32;
                unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
                if pid != unsafe { GetCurrentProcessId() } {
                    misses = 0;
                    continue;
                }
                let mut out = 0usize;
                let ok = unsafe { SendMessageTimeoutW(h, WM_NULL, WPARAM(0), LPARAM(0), SMTO_ABORTIFHUNG | SMTO_BLOCK, 4000, Some(&mut out)) }.0 != 0;
                if ok {
                    misses = 0;
                    continue;
                }
                misses += 1;
                if misses < 2 {
                    continue;
                }
                crate::crash::note("hosted dock stopped answering (hung); restarting Explorer to bring it back");
                let exe = exe_path();
                if !exe.as_os_str().is_empty() {
                    _ = std::process::Command::new(&exe).arg("--recover-shell").spawn();
                }
                return;
            }
        });
    });
}

pub fn entry(args: Vec<String>, hosted: bool) -> i32 {
    let has = |f: &str| args.iter().any(|a| a == f);
    let num = |f: &str| args.iter().position(|a| a == f).and_then(|i| args.get(i + 1)?.parse::<f32>().ok());
    let respawn = has("--respawn");
    EXITING.store(false, Ordering::Relaxed);
    // Before anything reads or watches settings.
    if let Some(d) = args.iter().position(|a| a == "--config-dir").and_then(|i| args.get(i + 1)) {
        let d = PathBuf::from(d);
        zlagdock_core::settings::set_dir(if d.is_absolute() { d } else { std::env::current_dir().unwrap_or_default().join(d) });
    }
    crash::log_panics();
    if !hosted {
        if let Some(i) = args.iter().position(|a| a == "--settings") {
            let mut rest = args[i + 1..].iter().filter(|a| !a.starts_with("--")).cloned();
            settings_app::run(rest.next(), rest.next());
            return 0;
        }
        // Uninstalling: Explorer's taskbar gets the apps' badges and progress back (taskband.rs).
        if has("--restore-taskband") {
            zlagdock_core::shell::taskband::give_back();
            return 0;
        }
        if has("--restore-taskbar") {
            taskbar::restore();
            debloat::restore(); // Windows' Start, search... as they were
            popups::banners::give_back(); // Windows' notification banners too
            zlagdock_core::shell::tray::rebroadcast(); // apps that registered with a dead tray window re-register with Explorer's
            zlagdock_core::shell::autostart::clear_restart_suppress();
            return 0;
        }
        // The hosted dock's watchdog (or a hung exe dock) found the UI thread stuck: a helper
        // process restarts Explorer, whose shim starts the dock fresh.
        if has("--recover-shell") {
            autostart::restart_shell();
            return 0;
        }
        if has("--ensure-running") {
            let exe = exe_path();
            if !autostart::autostart_get(&exe) {
                autostart::task_delete();
                return 0;
            }
            if autostart::restart_suppressed() {
                return 0;
            }
            let shim = autostart::shim_registered(&exe);
            let running = host_running() || dock_mutex_exists();
            if running {
                return 0;
            }
            if shim && signal_host() {
                return 0;
            }
            if dock_mutex_exists() {
                return 0;
            }
            // Start the dock detached so this check stays short-lived and the task repeats.
            _ = std::process::Command::new(&exe).arg("--autostart").spawn();
            return 0;
        }
        if has("--suppress-restart") {
            autostart::suppress_restart(0);
            return 0;
        }
        if has("--clear-restart-suppress") {
            autostart::clear_restart_suppress();
            return 0;
        }
    }
    let shell = !has("--dev-overlay");
    let exe = exe_path();
    // The task outlives a switch turned off elsewhere (Startup apps, the installer's box).
    if has("--logon") && !autostart::logon_allowed(&exe) {
        return 0;
    }
    // A keep-alive / autostart poll must not repeat the heavy shell setup when the dock is
    // already running: exit at once instead of hiding the taskbar again.
    if shell && !hosted && (has("--autostart") || has("--logon")) {
        let running = host_running() || dock_mutex_exists();
        if running {
            return 0;
        }
    }
    if shell && !hosted && (has("--autostart") || has("--logon")) {
        // Arm the taskbar hook before Explorer is up: the logon task can run before Explorer
        // draws its taskbar, and hide() then catches it the moment it shows. The hosted dock (or
        // this exe as the dock) keeps it hidden after.
        taskbar::hide();
        // The fast start is the proxy DLL inside Explorer, which starts the dock as the shell
        // comes up. Hand off to it at once when it is there: waiting for the whole desktop first
        // left the screen with no bar meanwhile.
        let shim = autostart::shim_registered(&exe);
        if shim && signal_host_wait(20) {
            return 0; // a hosted dock is the instance (it ignores the signal while running)
        }
        // No hosted dock yet: wait for Explorer's taskbar and desktop, so taking the taskbar over
        // in between doesn't catch Explorer halfway through starting.
        autostart::wait_for_shell();
        if signal_host_wait(30) {
            return 0;
        }
    } else if shell && !hosted && !has("--dev-overlay") && !respawn {
        if has("--updated") {
            // After an update: wait for the dock to be up again (hosted in the restarted Explorer,
            // or the one already running), then open Settings on what's new.
            if !host_running() && autostart::shim_registered(&exe) {
                _ = signal_host_wait(50);
                for _ in 0..150 {
                    if host_running() {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }
            }
            if host_running() {
                settings_proc::open_settings(None);
                return 0;
            }
        } else if !host_running() {
            // A plain start (Start menu, the installer) with the proxy host dormant or starting in
            // Explorer: wake that dock, or give the shim a moment to start it, instead of running
            // another exe. Running, the mutex below opens Settings.
            let tries = if autostart::shim_registered(&exe) { 50 } else { 1 };
            if signal_host_wait(tries) {
                return 0;
            }
        }
    }
    // Held (leaked) until the process exits. Created in hosted mode too, so a plain second
    // start from the Start menu finds it and opens Settings instead of a second dock; a hosted
    // re-entry after a quit finds our own handle (already exists) and simply runs on.
    // A respawned dock (the old one hung) waits for the mutex the dying process still holds.
    let already = shell && mutex_taken(hosted || respawn);
    if already {
        if !hosted && !respawn && !has("--autostart") && !has("--logon") {
            settings_proc::open_settings(None);
        }
        return 0;
    }
    unsafe {
        _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        _ = OleInitialize(None); // COM (apartment) plus what takes files dragged onto the bar
    }
    platform::init();
    // A template held on the bar when Settings died (a crash, a power cut): the user's setup again.
    zlagdock_core::presets::recover_peek();
    if shell {
        platform::SHELL.store(true, Ordering::Relaxed);
        // The panic hook (crash::log_panics) only writes crash.log: no locks, no shell calls.
        // The tray is given back after the unwind (exe_main / hosted_entry), so a panic in a
        // live change that is caught keeps the tray, and a real crash still logs its message.
        if has("--autostart") && !hosted {
            autostart::wait_for_shell();
            std::thread::spawn(autostart::watch_shell);
        }
        // Taskbar first: auto-hide frees its strip, then the docks claim their own.
        taskbar::hide();
        if !hosted {
            // The fast start at sign-in (installs that only wrote the Run value). Once, later:
            // not in the way of the first frames, at sign-in least of all. Hosted, the proxy
            // DLL is the start; the task would only open this exe against a running dock.
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_secs(20));
                autostart::ensure_task(&exe);
            });
        }
    }
    let app = app::App::new(app::Args {
        shell,
        lift: num("--lift").unwrap_or(0.0),
        sweep_after: num("--sweep-after"),
        sweep_secs: num("--sweep-secs").unwrap_or(5.0),
        frame_times: has("--frame-times"),
        quit_after: num("--quit-after"),
    });
    let icon = settings_proc::NotifyIcon::add(); // after App::new: in shell mode the tray is ours by then
    if shell && !hosted && icon.is_some() {
        watch_ui(); // a hung UI thread (not a panic) gets a fresh process instead of Task Manager
    }
    if shell {
        // A live settings change can take a while; the mark tells the hang log where it stopped.
        crate::crash::mark("");
    }
    if shell {
        intro::start(has("--updated"));
    }
    app::run(app); // until WM_QUIT; drops the docks (and their appbars)
    EXITING.store(true, Ordering::Relaxed); // a clean quit: the watchdog stops
    zlagdock_core::shell::explorer::restore(); // solid Explorer windows again
    drop(icon); // before the tray goes back to Explorer
    if shell {
        zlagdock_core::shell::tray::stop();
        taskbar::restore();
        debloat::restore(); // Windows' Start, search... as they were
        popups::banners::give_back();
    }
    0
}
