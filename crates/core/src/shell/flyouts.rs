//! Windows' own flyouts (Quick Settings, the notification center, Start and search) and presses on
//! Z LAG Dock. A flyout closes when it loses the focus, as when its user clicks another window; Z LAG Dock's
//! windows never take it (WS_EX_NOACTIVATE), so Windows doesn't see a click on them and the flyout
//! stays open (and holds the focus: an app clicked on the bar couldn't come to the front either).
//! So a press on Z LAG Dock closes the one in front ([`press`]), with Escape, as Windows' own taskbar
//! does; what the click then does asks [`pressed`], so the same click doesn't open it again.
use crate::shell::apps;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::Win32::UI::Input::KeyboardAndMouse::{KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP, VK_ESCAPE, VK_LWIN, keybd_event};
use windows::Win32::UI::WindowsAndMessaging::{GetClassNameW, GetForegroundWindow};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Flyout {
    /// Windows 11's Quick Settings, on any of its pages (Wi-Fi, Bluetooth, sound outputs).
    QuickSettings,
    /// The notification center and the calendar (Windows 10's network and sound flyouts too: the
    /// same host).
    Notifications,
    /// Start or search.
    Start,
}

/// What the last press closed, and when.
static PRESSED: Mutex<Option<(Flyout, Instant)>> = Mutex::new(None);
/// A click is over well within this: later, what the press closed no longer matters.
const CLICK: Duration = Duration::from_secs(2);

/// The flyout that has the focus, if one does.
pub fn in_front() -> Option<Flyout> {
    let h = unsafe { GetForegroundWindow() };
    if h.is_invalid() {
        return None;
    }
    let mut buf = [0u16; 64];
    let n = unsafe { GetClassNameW(h, &mut buf) } as usize;
    let class = String::from_utf16_lossy(&buf[..n.min(buf.len())]);
    of(&class, &apps::exe_path(h).unwrap_or_default())
}

/// A window of class `class` owned by `exe`, as a flyout.
fn of(class: &str, exe: &str) -> Option<Flyout> {
    if class == "ControlCenterWindow" {
        return Some(Flyout::QuickSettings);
    }
    let exe = exe.rsplit('\\').next().unwrap_or_default().to_ascii_lowercase();
    match exe.as_str() {
        // The host has other windows (toasts): only its flyouts take the focus as a core window.
        "shellexperiencehost.exe" if class == "Windows.UI.Core.CoreWindow" => Some(Flyout::Notifications),
        "startmenuexperiencehost.exe" | "searchhost.exe" | "searchapp.exe" | "searchui.exe" => Some(Flyout::Start),
        _ => None,
    }
}

/// A mouse button went down on a Z LAG Dock window: close the flyout in front.
pub fn press() {
    let open = in_front();
    *PRESSED.lock().unwrap() = open.map(|f| (f, Instant::now()));
    if open.is_some() {
        unsafe {
            keybd_event(VK_ESCAPE.0 as u8, 0, KEYBD_EVENT_FLAGS(0), apps::SENT);
            keybd_event(VK_ESCAPE.0 as u8, 0, KEYEVENTF_KEYUP, apps::SENT);
        }
    }
}

/// The flyout the press of the click being handled closed.
pub fn pressed() -> Option<Flyout> {
    PRESSED.lock().unwrap().filter(|(_, at)| at.elapsed() < CLICK).map(|(f, _)| f)
}

/// Win+`ch` (a synthetic press, as the Escape in [`press`]): what opens the panel when no link
/// to it has a handler on this Windows build.
fn winkey(ch: u16) {
    unsafe {
        keybd_event(VK_LWIN.0 as u8, 0, KEYBD_EVENT_FLAGS(0), apps::SENT);
        keybd_event(ch as u8, 0, KEYBD_EVENT_FLAGS(0), apps::SENT);
        keybd_event(ch as u8, 0, KEYEVENTF_KEYUP, apps::SENT);
        keybd_event(VK_LWIN.0 as u8, 0, KEYEVENTF_KEYUP, apps::SENT);
    }
}

/// Windows' Quick Settings on its `page` ("volume", "bluetooth"; "" for the panel itself).
/// The `ms-controlcenter:` link exists only on newer Windows 11 (23H2 has no handler for it: it
/// answers with a "get an app to open this link" dialog), so each form is asked quietly
/// (`apps::open_quiet`) and the tries pass to `ms-actioncenter:controlcenter/<page>`
/// (ShellExperienceHost's form, which 23H2 does take), with Win+A last.
pub fn quick_settings(page: &str) {
    let page = page.to_string();
    std::thread::spawn(move || {
        let uris = [
            format!("ms-controlcenter:{page}"),
            format!("ms-actioncenter:controlcenter/{page}"),
            "ms-controlcenter:".to_string(),
        ];
        if !uris.iter().any(|&u| apps::open_quiet(u)) {
            winkey(0x41); // Win+A: Quick Settings (11) / Action Center (10)
        }
    });
}

/// Windows' network list: `ms-availablenetworks:` (Windows 10's flyout; Windows 11 routes it to
/// Quick Settings' Wi-Fi page), then Quick Settings itself, Win+A last.
pub fn networks() {
    std::thread::spawn(|| {
        let uris = ["ms-availablenetworks:", "ms-controlcenter:", "ms-actioncenter:controlcenter/wifi"];
        if !uris.iter().any(|&u| apps::open_quiet(u)) {
            winkey(0x41); // Win+A
        }
    });
}

/// The notification center: `ms-actioncenter:`, and Win+N when even that has no handler.
pub fn notify_center() {
    std::thread::spawn(|| {
        if !apps::open_quiet("ms-actioncenter:") {
            winkey(0x4E); // Win+N
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn which_flyout() {
        let host = |n: &str| format!("C:\\Windows\\SystemApps\\{n}");
        assert_eq!(of("ControlCenterWindow", &host("ShellHost.exe")), Some(Flyout::QuickSettings));
        assert_eq!(of("Windows.UI.Core.CoreWindow", &host("ShellExperienceHost.exe")), Some(Flyout::Notifications));
        assert_eq!(of("Windows.UI.Core.CoreWindow", &host("StartMenuExperienceHost.exe")), Some(Flyout::Start));
        assert_eq!(of("Windows.UI.Core.CoreWindow", &host("SearchHost.exe")), Some(Flyout::Start));
        // Any other app's window is no flyout.
        assert_eq!(of("Windows.UI.Core.CoreWindow", &host("Calculator.exe")), None);
        assert_eq!(of("Chrome_WidgetWin_1", &host("ShellExperienceHost.exe")), None);
    }
}
