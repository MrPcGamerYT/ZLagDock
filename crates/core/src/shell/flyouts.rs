//! Windows' own flyouts (Quick Settings, the notification center, Start and search) and presses on
//! Z LAG Dock. A flyout closes when it loses the focus, as when its user clicks another window; Z LAG Dock's
//! windows never take it (WS_EX_NOACTIVATE), so Windows doesn't see a click on them and the flyout
//! stays open (and holds the focus: an app clicked on the bar couldn't come to the front either).
//! So a press on Z LAG Dock closes the one in front ([`press`]), with Escape, as Windows' own taskbar
//! does; what the click then does asks [`pressed`], so the same click doesn't open it again.
use crate::shell::apps;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::Win32::UI::Input::KeyboardAndMouse::{INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP, SendInput, VIRTUAL_KEY, VK_ESCAPE, VK_LWIN};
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
    *PRESSED.lock().unwrap_or_else(|e| e.into_inner()) = open.map(|f| (f, Instant::now()));
    if open.is_some() {
        key(VK_ESCAPE.0, false);
        key(VK_ESCAPE.0, true);
    }
}

/// The flyout the press of the click being handled closed.
pub fn pressed() -> Option<Flyout> {
    PRESSED.lock().unwrap_or_else(|e| e.into_inner()).filter(|(_, at)| at.elapsed() < CLICK).map(|(f, _)| f)
}

/// Win+`ch` (a synthetic press, as the Escape in [`press`]): what opens the panel when no link
/// to it has a handler on this Windows build.
fn winkey(ch: u16) {
    key(VK_LWIN.0, false);
    key(ch, false);
    key(ch, true);
    key(VK_LWIN.0, true);
}

/// One key through SendInput (keybd_event is dropped by some apps and secure desktops).
fn key(vk: u16, up: bool) {
    let input = INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(vk),
                wScan: 0,
                dwFlags: if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) },
                time: 0,
                dwExtraInfo: apps::SENT,
            },
        },
    };
    unsafe { _ = SendInput(&[input], std::mem::size_of::<INPUT>() as i32); }
}

/// The Windows build number. Which flyout links exist depends on it: `ms-controlcenter:` is
/// registered only from Windows 11 24H2 (26100); below that (23H2) it has no handler and only
/// the `ms-actioncenter:` forms answer, so those are asked first there.
pub(crate) fn os_build() -> u32 {
    use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, REG_ROUTINE_FLAGS, RegGetValueW};
    static BUILD: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *BUILD.get_or_init(|| unsafe {
        let mut buf = [0u16; 32];
        let mut size = std::mem::size_of_val(&buf) as u32;
        let _ = RegGetValueW(
            HKEY_LOCAL_MACHINE,
            windows::core::w!("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion"),
            windows::core::w!("CurrentBuildNumber"),
            REG_ROUTINE_FLAGS(0),
            None,
            Some(buf.as_mut_ptr() as *mut std::ffi::c_void),
            Some(&mut size),
        );
        let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        String::from_utf16_lossy(&buf[..n]).trim().parse().unwrap_or(0)
    })
}

/// A flyout matching `kind` at the front within `ms`, polling: a link can be "taken" by a
/// registered handler that opens nothing (23H2's `ms-controlcenter:`), which must not stop the
/// tries — so success means the panel actually came up, not just that the shell answered.
fn front_within(ms: u64, kind: impl Fn(Flyout) -> bool) -> bool {
    let until = Instant::now() + Duration::from_millis(ms);
    loop {
        if in_front().is_some_and(|f| kind(f)) {
            return true;
        }
        if Instant::now() >= until {
            return false;
        }
        std::thread::sleep(Duration::from_millis(40));
    }
}

/// Windows' Quick Settings on its `page` ("volume", "bluetooth"; "" for the panel itself).
/// Each form is asked quietly (`apps::open_quiet`: an unregistered scheme fails instead of the
/// "get an app to open this link" dialog), in the order this Windows takes them (see
/// [`os_build`]), with Win+A last.
pub fn quick_settings(page: &str) {
    let page = page.to_string();
    std::thread::spawn(move || {
        let cc = format!("ms-controlcenter:{page}");
        let ac = format!("ms-actioncenter:controlcenter/{page}");
        let uris: [&str; 3] = if os_build() >= 26100 { [&cc, &ac, "ms-controlcenter:"] } else { [&ac, &cc, "ms-controlcenter:"] };
        if !uris.iter().any(|u| apps::open_quiet(u) && front_within(500, |f| f == Flyout::QuickSettings)) {
            winkey(0x41); // Win+A: Quick Settings (11) / Action Center (10)
        }
    });
}

/// Windows' network list: `ms-availablenetworks:` (Windows 10's flyout; Windows 11 routes it to
/// Quick Settings' Wi-Fi page), then Quick Settings itself, Win+A last.
pub fn networks() {
    std::thread::spawn(|| {
        let uris = if os_build() >= 26100 {
            ["ms-availablenetworks:", "ms-controlcenter:", "ms-actioncenter:controlcenter/wifi"]
        } else {
            ["ms-availablenetworks:", "ms-actioncenter:controlcenter/wifi", "ms-controlcenter:"]
        };
        if !uris.iter().any(|u| apps::open_quiet(u) && front_within(500, |f| f == Flyout::QuickSettings || f == Flyout::Notifications)) {
            winkey(0x41); // Win+A
        }
    });
}

/// The notification center: `ms-actioncenter:`, and Win+N when even that has no handler.
pub fn notify_center() {
    std::thread::spawn(|| {
        if !(apps::open_quiet("ms-actioncenter:") && front_within(500, |f| f == Flyout::Notifications)) {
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
