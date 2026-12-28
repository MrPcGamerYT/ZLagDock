//! Windows File Explorer windows' transparency (Settings → Look → Windows Explorer transparency):
//! every open Explorer window gets a layered alpha with `SetLayeredWindowAttributes`, and the
//! setting no longer touches Z LAG Dock's own bar or panels. A small worker watches for new
//! windows, so one opened after the setting is applied takes it too.
use std::sync::Once;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GWL_EXSTYLE, GetClassNameW, GetLayeredWindowAttributes, GetWindowLongPtrW,
    IsWindowVisible, LWA_ALPHA, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    SWP_NOZORDER, SetLayeredWindowAttributes, SetWindowLongPtrW, SetWindowPos, WS_EX_LAYERED,
};
use windows::core::BOOL;

/// Opacity of Explorer windows, 0–255 (255: fully opaque, no layered style).
static TARGET: AtomicU32 = AtomicU32::new(255);
static START: Once = Once::new();

/// The setting changed: how opaque Explorer windows are, 0–1 (1: solid).
pub fn set(alpha: f32) {
    // Don't touch Explorer windows while Z LAG Dock is inside one of them: when the bar
    // takes one of Explorer's windows (a folder, Start) the heavyweight layering call can
    // fight with the bar itself. Pause the worker while that happens.
    if crate::settings::lock() {
        return;
    }
    let a = (alpha.clamp(0.0, 1.0) * 255.0).round() as u32;
    TARGET.store(a, Ordering::Relaxed);
    START.call_once(|| {
        let _ = std::thread::Builder::new()
            .name("explorer".into())
            .spawn(|| {
                let mut last = 255u32;
                loop {
                    let t = TARGET.load(Ordering::Relaxed);
                    // Opaque: one pass to put any made see-through window back, then wait for a change.
                    if t != last || t < 255 {
                        apply(t as u8);
                    }
                    last = t;
                    std::thread::sleep(Duration::from_millis(250));
                }
            });
    });
}

/// The dock is quitting: give every Explorer window back its solid look now.
pub fn restore() {
    TARGET.store(255, Ordering::Relaxed);
    apply(255);
}

fn apply(alpha: u8) {
    unsafe {
        _ = EnumWindows(Some(each), LPARAM(alpha as isize));
    }
}

unsafe extern "system" fn each(h: HWND, l: LPARAM) -> BOOL {
    let alpha = l.0.clamp(0, 255) as u8;
    if unsafe { !IsWindowVisible(h).as_bool() } {
        return BOOL(1);
    }
    let mut buf = [0u16; 32];
    let n = unsafe { GetClassNameW(h, &mut buf) } as usize;
    if n == 0 {
        return BOOL(1);
    }
    let cls = String::from_utf16_lossy(&buf[..n]);
    // File Explorer's windows (Windows 10, 11 and older).
    if cls.eq_ignore_ascii_case("CabinetWClass") || cls.eq_ignore_ascii_case("ExploreWClass") {
        unsafe { apply_to(h, alpha) };
    }
    BOOL(1)
}

unsafe fn apply_to(h: HWND, alpha: u8) {
    let ex = unsafe { GetWindowLongPtrW(h, GWL_EXSTYLE) };
    let bit = WS_EX_LAYERED.0 as isize;
    if alpha >= 255 {
        if ex & bit != 0 {
            unsafe {
                _ = SetLayeredWindowAttributes(h, COLORREF(0), 255, LWA_ALPHA);
                SetWindowLongPtrW(h, GWL_EXSTYLE, ex & !bit);
                let _ = SetWindowPos(
                    h,
                    None,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                );
            }
        }
        return;
    }
    // Never fully gone: a 0% window could not be found again from the dock.
    let alpha = alpha.max(24);
    unsafe {
        if ex & bit == 0 {
            SetWindowLongPtrW(h, GWL_EXSTYLE, ex | bit);
            _ = SetLayeredWindowAttributes(h, COLORREF(0), alpha, LWA_ALPHA);
            let _ = SetWindowPos(
                h,
                None,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
            return;
        }
        let mut cur = 255u8;
        if GetLayeredWindowAttributes(h, None, Some(&mut cur), None).is_ok() && cur == alpha {
            return;
        }
        _ = SetLayeredWindowAttributes(h, COLORREF(0), alpha, LWA_ALPHA);
    }
}
