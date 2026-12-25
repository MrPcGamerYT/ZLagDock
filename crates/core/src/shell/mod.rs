//! Windows' shell: the app windows, the taskbar (hide / restore, the appbar strip), the tray
//! (our own `Shell_TrayWnd`), "run at startup" and the running dock (for Settings).
pub mod applook;
pub mod apps;
pub mod appsearch;
pub mod autostart;
pub mod crawl;
pub mod debloat;
pub mod dialogs;
pub mod dock;
pub mod dragdrop;
pub mod finder;
pub mod flyouts;
pub mod picture;
pub mod startdata;
pub mod sysicons;
pub mod taskband;
pub mod stuck;
pub mod taskbar;
pub mod tray;
pub mod winsettings;

/// The Windows build number (`RtlGetVersion`, which is not capped like `GetVersion`),
/// cached: 19045 is a late Windows 10, 22000 the first Windows 11. 0 if unreadable.
pub fn windows_build() -> u32 {
    static BUILD: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *BUILD.get_or_init(|| unsafe {
        let mut v = windows::Win32::System::SystemInformation::RTL_OSVERSIONINFOW {
            dwOSVersionInfoSize: std::mem::size_of::<windows::Win32::System::SystemInformation::RTL_OSVERSIONINFOW>() as u32,
            ..Default::default()
        };
        if windows::Win32::System::SystemInformation::RtlGetVersion(&mut v).is_ok() {
            v.dwBuildNumber
        } else {
            0
        }
    })
}

/// Windows 10: no Quick Settings (`ms-controlcenter:`) there, so the volume icon
/// tries the stock `sndvol` flyout first and our own panel after it (dock's tray input).
pub fn is_win10() -> bool {
    (10240..22000).contains(&windows_build())
}
