//! The Settings process (this same exe, `Z LAG Dock.exe --settings`: settings_app) and the dock's own
//! icon in the notification area: left click opens Settings, right click a menu with Settings.
//!
//! The icon goes through `Shell_NotifyIcon` in both modes. With --dev-overlay that's Explorer's
//! tray. In shell mode `FindWindow("Shell_TrayWnd")` finds our own tray window (crates/core/src/shell/tray.rs, on
//! this same thread), so the call lands synchronously in our tray model like any app's icon (and
//! is forwarded to Explorer's hidden tray, as every icon is); clicks come back through
//! `tray_click` as the legacy callback messages. Add it after the tray started, and re-add on
//! `TaskbarCreated` (the tray starting, Explorer restarting).
use std::process::Command;
use std::sync::OnceLock;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::RemoteDesktop::{
    NOTIFY_FOR_THIS_SESSION, WTSRegisterSessionNotification, WTSUnRegisterSessionNotification,
};
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, w};

/// Open Settings (on `section`: "look" | "dock" | "start" | "widgets" | "general"). Non-blocking:
/// launches `Z LAG Dock.exe --settings [section]` and forgets it; an open Settings window just comes
/// to the front (single instance on that side).
pub fn open_settings(section: Option<&str>) {
    open_settings_at(section, None);
}

/// Same, on one widget's page (`--settings widgets <id>`).
pub fn open_settings_at(section: Option<&str>, widget: Option<&str>) {
    // Hosted inside Explorer there is no exe of our own: ZLagDock.exe beside the proxy DLL.
    let exe = crate::exe_path();
    if exe.as_os_str().is_empty() {
        return;
    }
    // We usually got the last input (the click): pass the right to take the foreground on, or
    // the window would open behind everything (the dock never activates).
    unsafe { _ = AllowSetForegroundWindow(ASFW_ANY) };
    let mut cmd = Command::new(exe);
    // A dev dock on its own settings (`--config-dir`): its Settings edits those, not the user's.
    if std::env::args().any(|a| a == "--config-dir") {
        cmd.arg("--config-dir").arg(zlagdock_core::settings::dir());
    }
    _ = cmd.arg("--settings").args(section).args(widget).spawn();
}

const WM_ICON: u32 = WM_APP + 1;
const ID_SETTINGS: usize = 1;

/// The icon and its (hidden, top-level: message-only windows miss broadcasts) callback window.
/// Dropped before the tray is handed back to Explorer.
pub struct NotifyIcon(HWND);

impl NotifyIcon {
    pub fn add() -> Option<Self> {
        unsafe {
            let inst = crate::platform::module();
            let wc = WNDCLASSW {
                lpfnWndProc: Some(proc),
                hInstance: inst.into(),
                lpszClassName: zlagdock_core::shell::dock::CLASS,
                ..Default::default()
            };
            RegisterClassW(&wc);
            let h = CreateWindowExW(
                WS_EX_TOOLWINDOW,
                zlagdock_core::shell::dock::CLASS,
                w!("Z LAG Dock"),
                WS_POPUP,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(inst.into()),
                None,
            )
            .ok()?;
            _ = WTSRegisterSessionNotification(h, NOTIFY_FOR_THIS_SESSION);
            _ = Shell_NotifyIconW(NIM_ADD, &data(h));
            Some(NotifyIcon(h))
        }
    }
}

impl Drop for NotifyIcon {
    fn drop(&mut self) {
        unsafe {
            _ = WTSUnRegisterSessionNotification(self.0);
            _ = Shell_NotifyIconW(NIM_DELETE, &data(self.0));
            _ = DestroyWindow(self.0);
        }
    }
}

fn data(h: HWND) -> NOTIFYICONDATAW {
    let mut d = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: h,
        uID: 1,
        uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
        uCallbackMessage: WM_ICON,
        hIcon: HICON(*ICON.get_or_init(logo) as _),
        ..Default::default()
    };
    for (i, c) in "Z LAG Dock".encode_utf16().enumerate() {
        d.szTip[i] = c;
    }
    d
}

static ICON: OnceLock<isize> = OnceLock::new();

/// The Z LAG Dock logo at the small-icon size, from the app's .ico (all PNG entries): the smallest
/// entry at least that big (0 = 256 px).
fn logo() -> isize {
    const ICO: &[u8] = include_bytes!("../assets/icon.ico");
    let want = unsafe { GetSystemMetrics(SM_CXSMICON) }.max(16);
    let u16_at = |o: usize| u16::from_le_bytes([ICO[o], ICO[o + 1]]) as usize;
    let u32_at =
        |o: usize| u32::from_le_bytes([ICO[o], ICO[o + 1], ICO[o + 2], ICO[o + 3]]) as usize;
    let entries = (0..u16_at(4)).map(|i| 6 + 16 * i).map(|e| {
        let w = if ICO[e] == 0 { 256 } else { ICO[e] as i32 };
        (w, &ICO[u32_at(e + 12)..u32_at(e + 12) + u32_at(e + 8)])
    });
    let best = entries
        .clone()
        .filter(|e| e.0 >= want)
        .min_by_key(|e| e.0)
        .or_else(|| entries.max_by_key(|e| e.0));
    let Some((_, bits)) = best else { return 0 };
    unsafe { CreateIconFromResourceEx(bits, true, 0x0003_0000, want, want, LR_DEFAULTCOLOR) }
        .map_or(0, |h| h.0 as isize)
}

unsafe extern "system" fn proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    static CREATED: OnceLock<u32> = OnceLock::new();
    let created = *CREATED.get_or_init(|| unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) });
    match msg {
        // Legacy callback (no NIM_SETVERSION): lParam is the mouse message.
        WM_ICON => match lp.0 as u32 {
            WM_LBUTTONUP => open_settings(None),
            WM_RBUTTONUP => menu(h),
            _ => {}
        },
        // One top-level listener for the entire process. Every dock, popup and floating
        // panel also receives these broadcasts. A DPI change can send TaskbarCreated too.
        m if m == created => {
            unsafe { _ = Shell_NotifyIconW(NIM_ADD, &data(h)) };
            crate::platform::push(h, crate::platform::Msg::TaskbarCreated);
        }
        WM_DISPLAYCHANGE => crate::platform::push(h, crate::platform::Msg::Displays),
        WM_POWERBROADCAST if wp.0 as u32 == PBT_APMRESUMEAUTOMATIC => {
            crate::platform::push(h, crate::platform::Msg::Displays)
        }
        WM_WTSSESSION_CHANGE
            if matches!(
                wp.0 as u32,
                WTS_CONSOLE_CONNECT
                    | WTS_REMOTE_CONNECT
                    | WTS_REMOTE_DISCONNECT
                    | WTS_SESSION_UNLOCK
            ) =>
        {
            crate::platform::push(h, crate::platform::Msg::Displays);
        }
        WM_CREATE => zlagdock_core::shell::apps::mark_own(h.0 as isize),
        WM_DESTROY => zlagdock_core::shell::apps::unmark_own(h.0 as isize),
        // "Quit Z LAG Dock" in Settings, `taskkill`: quit cleanly instead of losing just this window.
        WM_CLOSE => unsafe { PostQuitMessage(0) },
        _ => return unsafe { DefWindowProcW(h, msg, wp, lp) },
    }
    LRESULT(0)
}

/// ponytail: a classic Win32 menu; its modal loop holds the dock's loop (no frames) while it's open.
fn menu(h: HWND) {
    unsafe {
        let Ok(m) = CreatePopupMenu() else { return };
        let t = crate::lang::tr(crate::lang::is_es(&zlagdock_core::settings::get().lang));
        _ = AppendMenuW(
            m,
            MF_STRING,
            ID_SETTINGS,
            &HSTRING::from(t("Z LAG Dock settings", "Ajustes de Z LAG Dock")),
        );
        let mut p = POINT::default();
        _ = GetCursorPos(&mut p);
        // Without the foreground the menu wouldn't close on a click elsewhere.
        _ = SetForegroundWindow(h);
        let cmd = TrackPopupMenuEx(
            m,
            (TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN).0,
            p.x,
            p.y,
            h,
            None,
        );
        _ = PostMessageW(Some(h), WM_NULL, WPARAM(0), LPARAM(0));
        _ = DestroyMenu(m);
        if cmd.0 as usize == ID_SETTINGS {
            open_settings(None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reconnect_and_display_broadcasts_queue_layout_checks() {
        let h = HWND::default();
        for code in [
            WTS_REMOTE_CONNECT,
            WTS_REMOTE_DISCONNECT,
            WTS_CONSOLE_CONNECT,
            WTS_SESSION_UNLOCK,
        ] {
            unsafe { proc(h, WM_WTSSESSION_CHANGE, WPARAM(code as usize), LPARAM(0)) };
        }
        unsafe { proc(h, WM_DISPLAYCHANGE, WPARAM(32), LPARAM(0)) };
        let events = crate::platform::take_msgs();
        assert_eq!(events.len(), 5);
        assert!(
            events
                .iter()
                .all(|(_, msg)| matches!(msg, crate::platform::Msg::Displays))
        );
    }

    #[test]
    fn logo_loads() {
        assert_ne!(super::logo(), 0);
    }
}
