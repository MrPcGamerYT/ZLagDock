//! The desktop wallpaper, which the glass shader refracts.

use std::{path::PathBuf, sync::Once, time::Duration};
use windows::Win32::Storage::FileSystem::{
    FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE, FindFirstChangeNotificationW, FindNextChangeNotification,
};
use windows::Win32::System::Threading::{INFINITE, WaitForSingleObject};
use windows::Win32::Foundation::WAIT_OBJECT_0;
use windows::core::HSTRING;
use windows::Win32::UI::WindowsAndMessaging::{
    SPI_GETDESKWALLPAPER, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
};

pub fn current_path() -> Option<PathBuf> {
    let mut buf = [0u16; 1024];
    unsafe {
        _ = SystemParametersInfoW(
            SPI_GETDESKWALLPAPER,
            buf.len() as u32,
            Some(buf.as_mut_ptr() as _),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(0);
    let p = PathBuf::from(String::from_utf16_lossy(&buf[..len]));
    if len > 0 && p.is_file() {
        return Some(p);
    }
    // Spotlight / slideshow: Windows keeps a copy of whatever is on screen here.
    let t = PathBuf::from(std::env::var("APPDATA").ok()?)
        .join(r"Microsoft\Windows\Themes\TranscodedWallpaper");
    t.is_file().then_some(t)
}

/// Emits `Event::Wallpaper` when it may have changed (once started; later calls do nothing). Windows rewrites its TranscodedWallpaper copy on
/// every change (picture, slideshow, Spotlight), so watching that folder covers them all.
/// ponytail: editing the picture file in place (same path) isn't seen; set it again to refresh.
pub fn watch() {
    static WATCH: Once = Once::new();
    let mut first = false;
    WATCH.call_once(|| first = true);
    if !first {
        return;
    }
    let Ok(appdata) = std::env::var("APPDATA") else { return };
    let dir = HSTRING::from(PathBuf::from(appdata).join(r"Microsoft\Windows\Themes").as_os_str());
    std::thread::spawn(move || unsafe {
        let Ok(h) = FindFirstChangeNotificationW(&dir, false, FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_LAST_WRITE)
        else {
            return;
        };
        while WaitForSingleObject(h, INFINITE) == WAIT_OBJECT_0 {
            // Windows writes it in steps: let it finish (the docks skip unchanged keys anyway).
            std::thread::sleep(Duration::from_millis(500));
            if FindNextChangeNotification(h).is_err() {
                return;
            }
            crate::bus::emit(crate::bus::Event::Wallpaper);
        }
    });
}
