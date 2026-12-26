//! The running dock, seen from another process (Settings): found by its notify-icon window.
use std::path::PathBuf;
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, WPARAM};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject};
use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, GetWindowThreadProcessId, PostMessageW, WM_CLOSE};
use windows::core::{PCWSTR, w};

/// Window class of the dock's hidden notify-icon window (apps/dock settings_proc.rs).
pub const CLASS: PCWSTR = w!("Z LAG Dock-notify");

fn find() -> Option<HWND> {
    unsafe { FindWindowW(CLASS, None).ok() }
}

/// WM_CLOSE, the way `taskkill` asks: the dock quits cleanly and gives the shell back.
fn post_close(h: HWND) {
    unsafe { _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0)) };
}

/// Ask the running dock (if any) to quit.
pub fn close() {
    if let Some(h) = find() {
        post_close(h);
    }
}

/// `close` and wait (5 s at most) until it exited. None: no dock runs; else its exe (None when
/// it couldn't be read), to start it again.
pub fn stop() -> Option<Option<PathBuf>> {
    let h = find()?;
    let exe = crate::shell::apps::exe_path(h).map(PathBuf::from);
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(h, Some(&mut pid));
        let p = OpenProcess(PROCESS_SYNCHRONIZE, false, pid).ok();
        post_close(h);
        if let Some(p) = p {
            // It gives the taskbar back and releases its single-instance mutex on the way out.
            WaitForSingleObject(p, 5000);
            _ = CloseHandle(p);
        }
    }
    Some(exe)
}
