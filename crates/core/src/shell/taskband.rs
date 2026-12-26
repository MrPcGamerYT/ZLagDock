//! Taskbar button state for the dock's tiles: what apps set with ITaskbarList3 (progress, overlay
//! badge) and FlashWindowEx (attention).
//!
//! `CTaskbarList` runs inside the app and sends each call as a WM_USER+n message to the window
//! named by the "TaskbandHWND" property of the first `Shell_TrayWnd` it finds, which is ours
//! (tray.rs). We point that property at a window of ours, keep what we draw and forward every
//! call to Explorer's real taskband, so Explorer behaves exactly as before (MarkFullscreenWindow
//! drives the ABN_FULLSCREENAPP the docks hide on, thumbnail toolbars keep working...).
//! Flashing arrives as HSHELL_FLASH through RegisterShellHookWindow. No injection, no hooks in other processes, no polling.
//!
//! The window has a thread of its own, as the tray's (tray.rs `start`): the app waits on every call,
//! so on the UI thread it stood still while the dock drew, and the dock while Explorer answered.
//!
//! Apps only call ITaskbarList3 once Explorer's taskband has sent them "TaskbarButtonCreated". An
//! app that called `HrInit` before we took the tray may still hold Explorer's taskband: `start`,
//! and tray.rs once its window is gone, send that message to every app window, as Explorer does
//! when it restarts, so apps that follow the docs (re-init on it) reach whoever owns the tray now.
//!
//! An app's ITaskbarList looks the taskband up once, at `HrInit`, and keeps it; it looks again
//! only when that window is gone. Asked while Z LAG Dock wasn't running (it restarting, an update), it
//! got Explorer's, which never goes: its badge and progress reached Explorer's hidden taskbar for
//! good (Discord's unread count). So Explorer's tray names ours too (`claim`), and keeps naming it
//! once Z LAG Dock is gone: an app asking meanwhile gets a dead window and asks again on its next call,
//! by then of Z LAG Dock. Only "Quit Z LAG Dock" and uninstalling give Explorer its own back (`give_back`).
use crate::shell::tray::{Rgba, icon_rgba};
use std::collections::BTreeMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DeregisterShellHookWindow, DispatchMessageW, EnumWindows, FindWindowExW, GetForegroundWindow, GetMessageW, HICON, MSG, PostQuitMessage,
    RegisterClassExW, RegisterShellHookWindow, RegisterWindowMessageW, RemovePropW, SMTO_ABORTIFHUNG, SendMessageTimeoutW,
    SendNotifyMessageW, SetPropW, WM_APP, WM_CLOSE, WM_DESTROY, WM_USER, WNDCLASSEXW, WS_EX_TOOLWINDOW, WS_POPUP,
};
use windows::core::{BOOL, w};

// CTaskbarList's messages to the taskband (wParam: the app's HWND). Undocumented.
const SET_PROGRESS_VALUE: u32 = WM_USER + 64;
const SET_PROGRESS_STATE: u32 = WM_USER + 65;
const SET_OVERLAY_ICON: u32 = WM_USER + 79;
/// SetProgressValue arrives scaled to 0..=0xFFFE.
const PROGRESS_MAX: f32 = 65534.0;

// TBPFLAG.
pub const NO_PROGRESS: u32 = 0;
pub const INDETERMINATE: u32 = 1;
pub const NORMAL: u32 = 2;
pub const ERROR: u32 = 4;
pub const PAUSED: u32 = 8;

// HSHELL_* codes (wParam of the "SHELLHOOK" message; lParam: the window).
const WINDOW_CREATED: usize = 1;
const WINDOW_DESTROYED: usize = 2;
const WINDOW_ACTIVATED: usize = 4;
const LANGUAGE: usize = 8;
const WINDOW_REPLACED: usize = 13;
const MONITOR_CHANGED: usize = 16;
// Undocumented, Windows 8 on: a window went fullscreen / left it.
const FULLSCREEN_ENTER: usize = 0x35;
const FULLSCREEN_EXIT: usize = 0x36;
const RUDE_APP_ACTIVATED: usize = 0x8004;
const FLASH: usize = 0x8006;

/// One window's button.
#[derive(Clone, Default)]
pub struct Button {
    /// TBPFLAG: `NO_PROGRESS`, `INDETERMINATE`, `NORMAL`, `ERROR` or `PAUSED`.
    pub state: u32,
    /// 0..=1 (meaningless while indeterminate).
    pub progress: f32,
    /// An overlay is set (`overlay` is None when its icon couldn't be read: draw a dot).
    pub badge: bool,
    pub overlay: Option<Rgba>,
    /// The number on a badge read from Explorer's taskbar (stuck.rs; "" for a dot).
    pub label: String,
    /// Asked for attention (FlashWindowEx) and not activated since.
    pub flash: bool,
}

impl Button {
    fn is_empty(&self) -> bool {
        self.state == NO_PROGRESS && !self.badge && !self.flash
    }
}

static BUTTONS: Mutex<BTreeMap<isize, Button>> = Mutex::new(BTreeMap::new());
static BAND: AtomicIsize = AtomicIsize::new(0);
static SHELLHOOK: AtomicU32 = AtomicU32::new(0);

/// Every window with something to show: what reached us, and badges apps left on Explorer's
/// taskband (stuck.rs) where ours has none.
pub fn buttons() -> Vec<(isize, Button)> {
    let mut map = BUTTONS.lock().unwrap_or_else(|e| e.into_inner()).clone();
    for (h, help) in super::stuck::badges() {
        let b = map.entry(h).or_default();
        let label = super::stuck::number(&help);
        // Without a number it may only be Explorer's word for a flashing button.
        if !b.badge && !(b.flash && label.is_empty()) {
            (b.badge, b.label) = (true, label);
        }
    }
    map.into_iter().collect()
}

/// Our taskband is up.
pub(crate) fn running() -> bool {
    BAND.load(Ordering::Relaxed) != 0
}

/// A change to window `hwnd`'s button. Pure but for `overlay`, which reads the icon only when the
/// call sets one.
fn apply(map: &mut BTreeMap<isize, Button>, hwnd: isize, change: Change, overlay: impl FnOnce() -> Option<Rgba>) {
    let b = map.entry(hwnd).or_default();
    match change {
        // Docs: a value with no (or indeterminate) state shows as normal; paused / error stay.
        Change::Value(v) => {
            b.progress = (v as f32 / PROGRESS_MAX).clamp(0.0, 1.0);
            if matches!(b.state, NO_PROGRESS | INDETERMINATE) {
                b.state = NORMAL;
            }
        }
        Change::State(s) => {
            b.state = s;
            if s == NO_PROGRESS {
                b.progress = 0.0;
            }
        }
        Change::Overlay(icon) => {
            b.badge = icon != 0;
            b.overlay = if icon != 0 { overlay() } else { None };
        }
        Change::Flash(on) => b.flash = on,
        Change::Gone => {}
    }
    if b.is_empty() || change == Change::Gone {
        map.remove(&hwnd);
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Change {
    Value(isize),
    State(u32),
    Overlay(isize),
    Flash(bool),
    Gone,
}

fn change(hwnd: isize, c: Change, icon: isize) {
    {
        let mut map = BUTTONS.lock().unwrap_or_else(|e| e.into_inner());
        // A window with nothing to clear isn't news (every activation and closed window comes here).
        if matches!(c, Change::Gone | Change::Flash(false)) && !map.contains_key(&hwnd) {
            return;
        }
        apply(&mut map, hwnd, c, || icon_rgba(HICON(icon as _)));
    }
    crate::bus::emit(crate::bus::Event::Taskband);
}

unsafe extern "system" fn wndproc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == SHELLHOOK.load(Ordering::Relaxed) && msg != 0 {
        let win = lp.0;
        match wp.0 {
            // The window in front is already seen: Explorer doesn't light its button either.
            FLASH if unsafe { GetForegroundWindow() }.0 as isize != win => change(win, Change::Flash(true), 0),
            WINDOW_ACTIVATED | RUDE_APP_ACTIVATED => change(win, Change::Flash(false), 0),
            WINDOW_DESTROYED => change(win, Change::Gone, 0),
            // The keyboard layout changed: the tray's language indicator reads it again.
            LANGUAGE => crate::bus::emit(crate::bus::Event::Tray),
            // Windows' own word that a window took or left a whole monitor (a borderless game
            // sizing itself to it, browser F11), or a window moved to another monitor, or was
            // created/replaced: none always accompanied by the WinEvents the watcher hears.
            WINDOW_CREATED | WINDOW_REPLACED | FULLSCREEN_ENTER | FULLSCREEN_EXIT | MONITOR_CHANGED => crate::shell::apps::wake(),
            _ => {}
        }
        return LRESULT(0);
    }
    // CTaskbarList's calls (WM_USER..WM_APP; registered broadcasts like TaskbarCreated are above).
    if (WM_USER..WM_APP).contains(&msg) {
        let win = wp.0 as isize;
        match msg {
            SET_PROGRESS_VALUE => change(win, Change::Value(lp.0), 0),
            SET_PROGRESS_STATE => change(win, Change::State(lp.0 as u32), 0),
            // Read now: the HICON is the app's and only sure to live while it waits on this send.
            SET_OVERLAY_ICON => change(win, Change::Overlay(lp.0), lp.0),
            _ => {}
        }
        return forward(msg, wp, lp);
    }
    // `stop` closes it (WM_CLOSE): its thread ends with it.
    if msg == WM_DESTROY {
        unsafe {
            _ = DeregisterShellHookWindow(h);
            PostQuitMessage(0);
        }
        return LRESULT(0);
    }
    unsafe { DefWindowProcW(h, msg, wp, lp) }
}

/// Explorer's own taskband, by where it sits (its tray's property names ours: `claim`).
fn explorer_band() -> Option<(HWND, HWND)> {
    let tray = crate::shell::taskbar::explorer_tray()?;
    let rebar = unsafe { FindWindowExW(Some(tray), None, w!("ReBarWindow32"), None) }.ok()?;
    let band = unsafe { FindWindowExW(Some(rebar), None, w!("MSTaskSwWClass"), None) }.ok()?;
    Some((tray, band))
}

/// Hand a call on to Explorer's taskband (looked up each time: it changes when Explorer restarts).
fn forward(msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let Some((_, band)) = explorer_band() else { return LRESULT(0) };
    let mut result = 0usize;
    unsafe { SendMessageTimeoutW(band, msg, wp, lp, SMTO_ABORTIFHUNG, 2000, Some(&mut result)) };
    LRESULT(result as isize)
}

/// Explorer's tray names our taskband too (`start`, Explorer restarted). See the header.
pub fn claim() {
    let ours = BAND.load(Ordering::Relaxed);
    if let (Some(tray), true) = (crate::shell::taskbar::explorer_tray(), ours != 0) {
        unsafe { _ = SetPropW(tray, w!("TaskbandHWND"), Some(windows::Win32::Foundation::HANDLE(ours as _))) };
    }
}

/// Explorer's tray names its own taskband again: Z LAG Dock is leaving for good ("Quit Z LAG Dock",
/// uninstalling: `--restore-taskband`). Any process may call it.
pub fn give_back() {
    if let Some((tray, band)) = explorer_band() {
        unsafe { _ = SetPropW(tray, w!("TaskbandHWND"), Some(windows::Win32::Foundation::HANDLE(band.0))) };
    }
}

/// Take the taskband calls of our tray window `tray` (tray.rs `start`).
pub(crate) fn start(tray: HWND) {
    let (tx, rx) = std::sync::mpsc::channel::<isize>();
    _ = std::thread::Builder::new().name("taskband".into()).spawn(move || unsafe {
        let Some(h) = create() else { return };
        _ = tx.send(h.0 as isize);
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).0 > 0 {
            DispatchMessageW(&m);
        }
    });
    let Ok(h) = rx.recv_timeout(std::time::Duration::from_secs(5)) else { return };
    BAND.store(h, Ordering::Relaxed);
    unsafe { _ = SetPropW(tray, w!("TaskbandHWND"), Some(windows::Win32::Foundation::HANDLE(h as _))) };
    claim();
    nudge();
    super::stuck::start();
}

/// Its window, on the calling thread (`start`'s own).
unsafe fn create() -> Option<HWND> {
    unsafe {
        let inst = crate::shell::apps::module();
        let class = WNDCLASSEXW { cbSize: size_of::<WNDCLASSEXW>() as u32, lpfnWndProc: Some(wndproc), hInstance: inst.into(), lpszClassName: w!("ZLagDock_taskband"), ..Default::default() };
        RegisterClassExW(&class);
        // A hidden top-level window: shell hook messages don't reach message-only ones.
        let Ok(h) = CreateWindowExW(WS_EX_TOOLWINDOW, w!("ZLagDock_taskband"), w!(""), WS_POPUP, 0, 0, 0, 0, None, None, Some(inst.into()), None) else { return None };
        SHELLHOOK.store(RegisterWindowMessageW(w!("SHELLHOOK")), Ordering::Relaxed);
        _ = RegisterShellHookWindow(h);
        Some(h)
    }
}

/// Give the calls back (tray.rs `stop`, before destroying `tray`; `nudge` once it is gone).
/// Explorer's tray still names ours (`give_back` is for leaving for good): see the header.
pub(crate) fn stop(tray: HWND) {
    let h = HWND(BAND.swap(0, Ordering::Relaxed) as _);
    if h.is_invalid() {
        return;
    }
    unsafe {
        _ = RemovePropW(tray, w!("TaskbandHWND"));
        // Only its own thread can destroy it; hung, it just stays unused.
        _ = SendMessageTimeoutW(h, WM_CLOSE, WPARAM(0), LPARAM(0), SMTO_ABORTIFHUNG, 2000, None);
    }
    BUTTONS.lock().unwrap_or_else(|e| e.into_inner()).clear();
}

/// "TaskbarButtonCreated" to every app window: apps (re)create their ITaskbarList with whoever
/// owns the tray now and set their progress / overlay again. Notify: never waits on a hung app.
pub(crate) fn nudge() {
    unsafe extern "system" fn each(h: HWND, msg: LPARAM) -> BOOL {
        if crate::shell::apps::is_app_window(h) {
            unsafe { _ = SendNotifyMessageW(h, msg.0 as u32, WPARAM(0), LPARAM(0)) };
        }
        true.into()
    }
    unsafe {
        let msg = RegisterWindowMessageW(w!("TaskbarButtonCreated"));
        _ = EnumWindows(Some(each), LPARAM(msg as isize));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(map: &mut BTreeMap<isize, Button>, c: Change) {
        apply(map, 1, c, || None);
    }

    #[test]
    fn progress() {
        let mut m = BTreeMap::new();
        run(&mut m, Change::Value(32767));
        assert_eq!(m[&1].state, NORMAL); // a value alone shows as normal
        assert!((m[&1].progress - 0.5).abs() < 0.001);
        run(&mut m, Change::State(PAUSED));
        run(&mut m, Change::Value(65534));
        assert_eq!((m[&1].state, m[&1].progress), (PAUSED, 1.0)); // paused stays paused
        run(&mut m, Change::Value(99999));
        assert_eq!(m[&1].progress, 1.0);
        run(&mut m, Change::State(NO_PROGRESS));
        assert!(m.is_empty()); // nothing left to show: dropped
    }

    #[test]
    fn badge_and_flash() {
        let mut m = BTreeMap::new();
        run(&mut m, Change::Overlay(0x1234));
        assert!(m[&1].badge && m[&1].overlay.is_none()); // unreadable icon: still a badge (dot)
        run(&mut m, Change::Flash(true));
        run(&mut m, Change::Overlay(0));
        assert!(!m[&1].badge && m[&1].flash);
        run(&mut m, Change::Flash(false));
        assert!(m.is_empty());
        run(&mut m, Change::State(INDETERMINATE));
        run(&mut m, Change::Gone);
        assert!(m.is_empty()); // a closed window takes everything with it
    }
}
