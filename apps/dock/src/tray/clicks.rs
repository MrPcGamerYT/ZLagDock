//! A press outside the open panel.
use super::*;

// While the panel is open a low-level mouse hook reports every button press (a popup that never
// takes focus can't be told it lost it). It only flags and wakes the loop; `frame` decides.
pub(super) static CLICKED: AtomicBool = AtomicBool::new(false);
pub(super) static CLICK_X: AtomicI32 = AtomicI32::new(0);
pub(super) static CLICK_Y: AtomicI32 = AtomicI32::new(0);

pub(super) static HOOK: AtomicIsize = AtomicIsize::new(0);

pub(super) unsafe extern "system" fn on_mouse(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code >= 0 && matches!(wp.0 as u32, WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN) {
        let pt = unsafe { (*(lp.0 as *const MSLLHOOKSTRUCT)).pt };
        CLICK_X.store(pt.x, Ordering::Relaxed);
        CLICK_Y.store(pt.y, Ordering::Relaxed);
        CLICKED.store(true, Ordering::Release);
        _ = slint::invoke_from_event_loop(|| {}); // wake the loop
    }
    unsafe { CallNextHookEx(None, code, wp, lp) }
}

pub(super) fn hook(on: bool) {
    if on {
        if HOOK.load(Ordering::Relaxed) == 0 {
            let inst = unsafe { GetModuleHandleW(None).unwrap_or_default() };
            if let Ok(h) = unsafe { SetWindowsHookExW(WH_MOUSE_LL, Some(on_mouse), Some(inst.into()), 0) } {
                HOOK.store(h.0 as isize, Ordering::Relaxed);
            }
        }
    } else {
        let h = HOOK.swap(0, Ordering::Relaxed);
        if h != 0 {
            unsafe { _ = UnhookWindowsHookEx(HHOOK(h as _)) };
        }
    }
}
