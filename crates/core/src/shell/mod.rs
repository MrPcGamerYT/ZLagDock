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

/// The Windows build number, cached: `CurrentBuildNumber` in the registry (not capped
/// like `GetVersion`): 19045 is a late Windows 10, 22000 the first Windows 11. 0 if
/// unreadable.
pub fn windows_build() -> u32 {
    static BUILD: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *BUILD.get_or_init(|| {
        use windows::core::HSTRING;
        use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
        let key = HSTRING::from(r"Software\Microsoft\Windows NT\CurrentVersion");
        let name = HSTRING::from("CurrentBuildNumber");
        let mut buf = [0u16; 16];
        let mut bytes = (buf.len() * 2) as u32;
        let ok = unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, &key, &name, RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr().cast()), Some(&mut bytes)) }.is_ok();
        if !ok {
            return 0;
        }
        let s = String::from_utf16_lossy(&buf[..(bytes as usize / 2).min(buf.len())]);
        s.trim_end_matches('\0').trim().parse().unwrap_or(0)
    })
}

/// Windows 10: no Quick Settings (`ms-controlcenter:`) there, so the volume icon
/// tries the stock `sndvol` flyout first and our own panel after it (dock's tray input).
pub fn is_win10() -> bool {
    (10240..22000).contains(&windows_build())
}
