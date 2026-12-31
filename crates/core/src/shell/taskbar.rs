//! Hide the Windows taskbar while the dock runs and always put it back.
//! We only flip auto-hide and window visibility; Windows files and the registry are untouched.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use std::{fs, path::PathBuf, sync::Mutex};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTONULL, MONITORINFO, MonitorFromRect, MonitorFromWindow};
use windows::Win32::UI::Shell::{
    ABE_BOTTOM, ABE_LEFT, ABE_RIGHT, ABE_TOP, ABM_GETSTATE, ABM_NEW, ABM_QUERYPOS, ABM_REMOVE, ABM_SETPOS, ABM_SETSTATE,
    ABS_ALWAYSONTOP, ABS_AUTOHIDE, APPBARDATA, SHAppBarMessage,
};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, EVENT_OBJECT_SHOW, FindWindowExW, GWL_EXSTYLE, GetLayeredWindowAttributes, GetMessageW, GetWindowLongPtrW, GetWindowRect, IsWindowVisible, LWA_ALPHA,
    MSG, OBJID_WINDOW, SPI_SETWORKAREA, SPIF_SENDCHANGE, SW_HIDE, SW_SHOW, SWP_HIDEWINDOW, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SetLayeredWindowAttributes, SetWindowLongPtrW, SetWindowPos,
    ShowWindow, SystemParametersInfoW, WINEVENT_OUTOFCONTEXT, WM_USER, WS_EX_LAYERED,
};
#[allow(dead_code)]
use windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;
use windows::core::w;
use crate::settings::Position;

/// True while we own the taskbar. Guards hide/show against the watcher thread.
static HIDDEN: Mutex<bool> = Mutex::new(false);

/// The user's original auto-hide state lives on disk so a crash or kill can still restore it.
fn state_file() -> PathBuf {
    std::env::temp_dir().join("ZLagDock-taskbar-state")
}

/// Explorer's real taskbar. Our tray (tray.rs) registers a window of the same class, so skip
/// Z LAG Dock's own windows (`is_own`): by pid when it runs as an exe, by the own-window registry
/// when it is hosted inside Explorer's process (there the pid is Explorer's too).
pub fn explorer_tray() -> Option<HWND> {
    let mut prev = None;
    unsafe {
        while let Ok(h) = FindWindowExW(None, prev, w!("Shell_TrayWnd"), None) {
            if !crate::shell::apps::is_own(h) {
                return Some(h);
            }
            prev = Some(h);
        }
    }
    None
}

/// Main taskbar plus one secondary taskbar per extra monitor.
pub(crate) fn taskbars() -> Vec<HWND> {
    let mut out: Vec<HWND> = explorer_tray().into_iter().collect();
    unsafe {
        let mut prev = None;
        while let Ok(h) = FindWindowExW(None, prev, w!("Shell_SecondaryTrayWnd"), None) {
            out.push(h);
            prev = Some(h);
        }
    }
    out
}

fn appbar(msg: u32, state: u32) -> u32 {
    let mut data = APPBARDATA {
        cbSize: size_of::<APPBARDATA>() as u32,
        hWnd: taskbars().first().copied().unwrap_or_default(),
        lParam: LPARAM(state as isize),
        ..Default::default()
    };
    unsafe { SHAppBarMessage(msg, &mut data) as u32 }
}

fn show_all(cmd: windows::Win32::UI::WindowsAndMessaging::SHOW_WINDOW_CMD) {
    for h in taskbars() {
        if cmd == SW_HIDE {
            tuck(h);
        } else if !unsafe { IsWindowVisible(h).as_bool() } {
            // Only touch it when needed so Explorer doesn't flicker.
            unsafe { _ = ShowWindow(h, cmd) };
        }
    }
}

/// Hide a taskbar, where auto-hide parks it, 2 px left on screen at its edge. Explorer shows it
/// again on every work-area or appbar change, and a secondary taskbar came back in full, over the
/// dock, until our hide got through (Explorer busy: up to 200 ms). Parked, a show has nothing to
/// show; Explorer lays it out again itself when auto-hide is turned off (`restore`).
fn tuck(h: HWND) {
    unsafe {
        let mut rc = RECT::default();
        let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        if GetWindowRect(h, &mut rc).is_err() || !GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut mi).as_bool() {
            return;
        }
        let m = mi.rcMonitor;
        // ponytail: top and bottom only, the edges Windows 11 puts its taskbar at.
        let (mut y, outside) = parking_area(rc, m);
        // A monitor above or below this one can occupy the "off-screen" strip. Moving
        // Explorer there would make MonitorFromWindow pick that other monitor next time.
        if on_a_monitor(outside) {
            y = rc.top;
        }
        if rc.top != y || IsWindowVisible(h).as_bool() {
            _ = SetWindowPos(h, None, rc.left, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_HIDEWINDOW);
        }
    }
}

/// Some monitor shows part of `r`.
pub fn on_a_monitor(r: RECT) -> bool {
    !unsafe { MonitorFromRect(&r, MONITOR_DEFAULTTONULL) }.is_invalid()
}

fn parking_area(rc: RECT, m: RECT) -> (i32, RECT) {
    let height = rc.bottom - rc.top;
    if rc.top + rc.bottom > m.top + m.bottom {
        let y = m.bottom - 2;
        (y, RECT { top: m.bottom, bottom: y + height, ..rc })
    } else {
        let y = m.top + 2 - height;
        (y, RECT { top: y, bottom: m.top, ..rc })
    }
}

/// Until when Windows' taskbars are see-through (`veil`).
static VEIL: Mutex<Option<Instant>> = Mutex::new(None);

/// About to move a reserved strip: Explorer answers by showing its taskbar again and again for
/// about a second, a secondary one sliding up whole over the dock before `tuck` gets through. See-
/// through meanwhile, there's nothing to see. Only for a moment: were Z LAG Dock killed, a taskbar left
/// like that would be there and not show.
fn veil() {
    if !HIDDEN.try_lock().is_ok_and(|h| *h) {
        return;
    }
    // The lock never held over a call to Explorer: it may be waiting on the thread that wants it.
    let Ok(running) = VEIL.lock().map(|mut u| u.replace(Instant::now() + Duration::from_secs(3)).is_some()) else { return };
    for h in taskbars() {
        see_through(h, true);
    }
    if running {
        return; // its thread waits the new time
    }
    std::thread::spawn(|| {
        loop {
            let Ok(mut until) = VEIL.lock() else { return };
            let Some(left) = until.map(|t| t.saturating_duration_since(Instant::now())) else { return };
            if left.is_zero() {
                *until = None;
                break;
            }
            drop(until);
            std::thread::sleep(left);
        }
        for h in taskbars() {
            see_through(h, false);
        }
    });
}

/// One already layered isn't ours to touch (another tool's), unless it's fully see-through: `veil`'s.
fn see_through(h: HWND, on: bool) {
    unsafe {
        let ex = GetWindowLongPtrW(h, GWL_EXSTYLE);
        let bit = WS_EX_LAYERED.0 as isize;
        let mut alpha = 255u8;
        if on && ex & bit == 0 {
            SetWindowLongPtrW(h, GWL_EXSTYLE, ex | bit);
            _ = SetLayeredWindowAttributes(h, COLORREF(0), 0, LWA_ALPHA);
        } else if !on && ex & bit != 0 && GetLayeredWindowAttributes(h, None, Some(&mut alpha), None).is_ok() && alpha == 0 {
            _ = SetLayeredWindowAttributes(h, COLORREF(0), 255, LWA_ALPHA);
            SetWindowLongPtrW(h, GWL_EXSTYLE, ex & !bit);
        }
    }
}

/// Save Windows' own auto-hide state once, when a real taskbar is there to tell it to us. A hide
/// called at logon before Explorer has a taskbar must not write a 0 state over it.
fn save_original() {
    // A leftover file means a previous run died: keep its saved state, it's the real original.
    if !state_file().exists() && !taskbars().is_empty() {
        _ = fs::write(state_file(), appbar(ABM_GETSTATE, 0).to_string());
    }
}

/// The show hook, installed on a thread of its own that only pumps it: on the UI thread its events
/// waited for whatever it was busy with (the docks laid out again after a display change), and the
/// taskbar stayed on screen meanwhile. Installed before anything is hidden and waited for, so a
/// taskbar Explorer shows right after hide() (still starting at logon) cannot slip past it.
fn install_show_hook() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Once;
    
    static HOOK: Once = Once::new();
    static HOOK_READY: AtomicBool = AtomicBool::new(false);
    
    HOOK.call_once(|| {
        _ = std::thread::Builder::new().name("taskbar".into()).spawn(move || unsafe {
            SetWinEventHook(EVENT_OBJECT_SHOW, EVENT_OBJECT_SHOW, None, Some(on_show), 0, 0, WINEVENT_OUTOFCONTEXT);
            HOOK_READY.store(true, Ordering::Release);
            let mut m = MSG::default();
            while GetMessageW(&mut m, None, 0, 0).as_bool() {
                DispatchMessageW(&m);
            }
        });
    });
    
    // Wait up to 500ms for the hook to be ready
    let start = std::time::Instant::now();
    while start.elapsed() < Duration::from_millis(500) {
        if HOOK_READY.load(Ordering::Acquire) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

pub fn hide() {
    install_show_hook();
    let mut hidden = HIDDEN.lock().unwrap_or_else(|e| e.into_inner());
    if *hidden {
        // A restarted dock, or an Explorer that came back meanwhile: make sure it is still away.
        save_original();
        appbar(ABM_SETSTATE, ABS_AUTOHIDE);
        show_all(SW_HIDE);
        return;
    }
    save_original();
    // Auto-hide frees the work area so maximized windows reach the bottom edge.
    appbar(ABM_SETSTATE, ABS_AUTOHIDE);
    show_all(SW_HIDE);
    *hidden = true;
}

/// A recreated tray may have lost the appbars. Forget registrations locally: removing them
/// from the new Explorer would release working strips during a DPI change.
pub fn sync_explorer(recreated: bool) {
    if recreated {
        BARS.lock().unwrap_or_else(|e| e.into_inner()).clear();
        crate::shell::taskband::claim();
        crate::shell::tray::bypass(|| {
            if appbar(ABM_GETSTATE, 0) & ABS_AUTOHIDE == 0 {
                appbar(ABM_SETSTATE, ABS_AUTOHIDE);
            }
        });
    }
    crate::shell::tray::raise(); // its new Shell_TrayWnd may sit above ours
    if HIDDEN.try_lock().is_ok_and(|h| *h) {
        show_all(SW_HIDE);
    }
}

unsafe extern "system" fn on_show(
    _: HWINEVENTHOOK,
    _: u32,
    hwnd: HWND,
    id_object: i32,
    _: i32,
    _: u32,
    _: u32,
) {
    // try_lock: hide()/restore() hold HIDDEN while they show or hide the taskbars, and this event
    // can arrive on this same thread during that (out-of-context hooks run while it waits on
    // Explorer). Waiting there would deadlock the dock; skipping is right (restore wants it shown,
    // hide is hiding it anyway).
    if id_object == OBJID_WINDOW.0 && HIDDEN.try_lock().is_ok_and(|h| *h) && taskbars().contains(&hwnd) {
        // hide() ran at logon before Explorer had a taskbar: take its original state now and turn
        // on auto-hide, then tuck the taskbar it just showed.
        let fresh = !state_file().exists();
        save_original();
        if fresh {
            appbar(ABM_SETSTATE, ABS_AUTOHIDE);
        }
        tuck(hwnd);
    }
}

/// Message Explorer sends a dock's window about its appbar (wParam = ABN_*), e.g.
/// ABN_FULLSCREENAPP (lParam != 0: a fullscreen app opened on that monitor).
pub const APPBAR_MSG: u32 = WM_USER + 1;

/// Docks registered as AppBars (one per monitor), by HWND, with their current strip.
static BARS: Mutex<BTreeMap<isize, (Position, i32)>> = Mutex::new(BTreeMap::new());

/// Per dock: its monitor, the work-area edge its strip needs (x px at the left or right, y px at
/// the top or bottom), which edge of the screen the strip is at, the strip Explorer gave it
/// (`unstack`), and when Z LAG Dock last set that monitor's work area itself and how many times in a
/// row (`keep_work_areas`).
struct Work {
    monitor: RECT,
    at: Position,
    edge: i32,
    strip: RECT,
    forced: Option<Instant>,
    tries: u32,
}
static WORK: Mutex<BTreeMap<isize, Work>> = Mutex::new(BTreeMap::new());

// During a mode switch the old windows can temporarily all be on the primary display.
// Neither the watcher nor a half-finished batch of appbars should resize anything then.
static CHANGING: AtomicBool = AtomicBool::new(false);

pub fn begin_display_change() {
    CHANGING.store(true, Ordering::Release);
}

pub fn end_display_change() {
    CHANGING.store(false, Ordering::Release);
    keep_work_areas();
}

/// Explorer doesn't always shrink a monitor's work area for an appbar: on some PCs a secondary
/// monitor's stays the whole monitor, and windows maximize under the bar (Chromium even grows
/// back to it when moved). There Z LAG Dock sets the work area itself, and again when something (a
/// display change) puts it back; something that keeps putting it back wins after 5 tries in a
/// minute, no fight. Cheap: one GetMonitorInfo per dock. Called after every reserve and on the
/// window watcher's wakes (apps.rs).
pub fn keep_work_areas() {
    if CHANGING.load(Ordering::Acquire) {
        return;
    }
    unstack();
    let mut set = Vec::new();
    if let Ok(mut work) = WORK.lock() {
        for w in work.values_mut() {
            let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            if !unsafe { GetMonitorInfoW(MonitorFromRect(&w.monitor, MONITOR_DEFAULTTONEAREST), &mut mi) }.as_bool() || mi.rcMonitor != w.monitor {
                continue; // the monitor changed: the dock is being rebuilt
            }
            let mut rc = mi.rcWork;
            if !shrink(&mut rc, w.at, w.edge) {
                continue;
            }
            let last = w.forced.map(|t| t.elapsed());
            if last.is_some_and(|t| t < Duration::from_secs(2)) {
                continue;
            }
            w.tries = if last.is_some_and(|t| t < Duration::from_secs(60)) { w.tries + 1 } else { 1 };
            if w.tries > 5 {
                continue;
            }
            w.forced = Some(Instant::now());
            set.push(rc);
        }
    }
    if !set.is_empty() {
        veil();
    }
    // Outside the lock: SPIF_SENDCHANGE sends WM_SETTINGCHANGE to every window, the docks too.
    for mut rc in set {
        unsafe { _ = SystemParametersInfoW(SPI_SETWORKAREA, 0, Some((&raw mut rc).cast()), SPIF_SENDCHANGE) };
    }
}

/// How far strip `r` is from side `at` of monitor `m`: 0 flush with the screen's edge, more when
/// stacked over another bar.
fn gap(r: RECT, m: RECT, at: Position) -> i32 {
    match at {
        Position::Top => r.top - m.top,
        Position::Bottom => m.bottom - r.bottom,
        Position::Left => r.left - m.left,
        Position::Right => m.right - r.right,
    }
}

/// A strip reserved while another bar held the edge stays stacked over it after that one leaves,
/// with an empty band between maximized windows and the dock: Windows' taskbar, back for a moment
/// while Z LAG Dock restarts (an update). Explorer never moves an appbar by itself, so a dock off its
/// edge asks again, and registers anew when there is room further out (only ever closer to the
/// edge: it ends).
fn unstack() {
    let stacked: Vec<(isize, RECT, Position, RECT)> = WORK.lock().map_or_else(
        |_| Vec::new(),
        |w| w.iter().filter(|(_, w)| gap(w.strip, w.monitor, w.at) > 0).map(|(&dock, w)| (dock, w.monitor, w.at, w.strip)).collect(),
    );
    // Outside the locks: the appbar messages go to Explorer, which may send back to the docks.
    for (dock, monitor, at, strip) in stacked {
        let Some((_, thickness)) = BARS.lock().ok().and_then(|b| b.get(&dock).copied()) else { continue };
        let hwnd = HWND(dock as _);
        let mut data = dock_bar(hwnd, monitor, at, thickness);
        let mut moved = false;
        crate::shell::tray::bypass(|| unsafe {
            SHAppBarMessage(ABM_QUERYPOS, &mut data);
            if gap(strip_of(data.rc, at, thickness), monitor, at) >= gap(strip, monitor, at) {
                return;
            }
            veil();
            SHAppBarMessage(ABM_REMOVE, &mut data);
            data = dock_bar(hwnd, monitor, at, thickness);
            SHAppBarMessage(ABM_NEW, &mut data);
            SHAppBarMessage(ABM_QUERYPOS, &mut data);
            data.rc = strip_of(data.rc, at, thickness);
            SHAppBarMessage(ABM_SETPOS, &mut data);
            moved = true;
        });
        if moved && let Some(w) = WORK.lock().ok().as_mut().and_then(|w| w.get_mut(&dock)) {
            w.strip = data.rc;
        }
    }
}

/// The dock leaves: a work area Z LAG Dock set gives the strip back (Explorer's own taskbar, shown
/// again after this, takes its room on its own).
fn give_back_work_area(dock: isize) {
    let Some(w) = WORK.lock().ok().and_then(|mut m| m.remove(&dock)) else { return };
    if w.forced.is_none() {
        return;
    }
    unsafe {
        let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !GetMonitorInfoW(MonitorFromRect(&w.monitor, MONITOR_DEFAULTTONEAREST), &mut mi).as_bool() || mi.rcMonitor != w.monitor {
            return;
        }
        let mut rc = mi.rcWork;
        let m = mi.rcMonitor;
        match w.at {
            Position::Top if rc.top == w.edge => rc.top = m.top,
            Position::Bottom if rc.bottom == w.edge => rc.bottom = m.bottom,
            Position::Left if rc.left == w.edge => rc.left = m.left,
            Position::Right if rc.right == w.edge => rc.right = m.right,
            _ => return,
        }
        _ = SystemParametersInfoW(SPI_SETWORKAREA, 0, Some((&raw mut rc).cast()), SPIF_SENDCHANGE);
    }
}

/// Work area `rc` without the strip that ends at `edge` on side `at` (true if it changed).
fn shrink(rc: &mut RECT, at: Position, edge: i32) -> bool {
    match at {
        Position::Top if rc.top < edge => rc.top = edge,
        Position::Bottom if rc.bottom > edge => rc.bottom = edge,
        Position::Left if rc.left < edge => rc.left = edge,
        Position::Right if rc.right > edge => rc.right = edge,
        _ => return false,
    }
    true
}

/// The strip `thickness` px deep along side `at` of `r`.
pub fn strip_of(r: RECT, at: Position, thickness: i32) -> RECT {
    match at {
        Position::Top => RECT { bottom: r.top + thickness, ..r },
        Position::Bottom => RECT { top: r.bottom - thickness, ..r },
        Position::Left => RECT { right: r.left + thickness, ..r },
        Position::Right => RECT { left: r.right - thickness, ..r },
    }
}

fn dock_bar(dock: HWND, monitor: RECT, at: Position, thickness: i32) -> APPBARDATA {
    APPBARDATA {
        cbSize: size_of::<APPBARDATA>() as u32,
        hWnd: dock,
        uCallbackMessage: APPBAR_MSG,
        uEdge: match at {
            Position::Top => ABE_TOP,
            Position::Bottom => ABE_BOTTOM,
            Position::Left => ABE_LEFT,
            Position::Right => ABE_RIGHT,
        },
        rc: strip_of(monitor, at, thickness),
        ..Default::default()
    }
}

/// Register the dock as an AppBar on edge `at` of its monitor so maximized windows stop at it,
/// like they do with the real taskbar. `thickness` = how deep the reserved strip is, in px.
pub fn reserve(dock: HWND, monitor: RECT, at: Position, thickness: i32) {
    let mut bars = BARS.lock().unwrap_or_else(|e| e.into_inner());
    let last = bars.insert(dock.0 as isize, (at, thickness));
    let first = last.is_none();
    let changed = last != Some((at, thickness));
    if first || changed {
        veil();
    }
    let mut data = dock_bar(dock, monitor, at, thickness);
    crate::shell::tray::bypass(|| unsafe {
        // Explorer ignores a SETPOS that changes an appbar's size or edge: re-register it.
        if !first && changed {
            SHAppBarMessage(ABM_REMOVE, &mut data);
        }
        if first || changed {
            SHAppBarMessage(ABM_NEW, &mut data);
        }
        SHAppBarMessage(ABM_QUERYPOS, &mut data);
        data.rc = strip_of(data.rc, at, thickness);
        SHAppBarMessage(ABM_SETPOS, &mut data);
    });
    drop(bars);
    let edge = match at {
        Position::Top => monitor.top + thickness,
        Position::Bottom => monitor.bottom - thickness,
        Position::Left => monitor.left + thickness,
        Position::Right => monitor.right - thickness,
    };
    if let Ok(mut work) = WORK.lock() {
        let (forced, tries) = work.get(&(dock.0 as isize))
            .filter(|w| w.monitor == monitor && w.at == at && w.edge == edge)
            .map_or((None, 0), |w| (w.forced, w.tries));
        work.insert(dock.0 as isize, Work { monitor, at, edge, strip: data.rc, forced, tries });
    }
    keep_work_areas();
}

/// The strip a dock reserved: (its edge, thickness px), or None when it reserves none.
pub fn strip(dock: HWND) -> Option<(Position, i32)> {
    if CHANGING.load(Ordering::Acquire) {
        return None;
    }
    BARS.lock().ok()?.get(&(dock.0 as isize)).copied()
}

/// Drop one dock's appbar when its window is going away.
pub fn unreserve(dock: HWND) {
    if BARS.lock().unwrap_or_else(|e| e.into_inner()).remove(&(dock.0 as isize)).is_some() {
        let mut data = APPBARDATA { cbSize: size_of::<APPBARDATA>() as u32, hWnd: dock, ..Default::default() };
        crate::shell::tray::bypass(|| unsafe { SHAppBarMessage(ABM_REMOVE, &mut data) });
    }
    give_back_work_area(dock.0 as isize);
}

/// Safe to call any number of times: exit, panic, `--restore-taskbar`.
pub fn restore() {
    let bars = BARS.lock().map(|mut b| std::mem::take(&mut *b)).unwrap_or_default();
    for dock in bars.into_keys() {
        let mut data = APPBARDATA { cbSize: size_of::<APPBARDATA>() as u32, hWnd: HWND(dock as _), ..Default::default() };
        crate::shell::tray::bypass(|| unsafe { SHAppBarMessage(ABM_REMOVE, &mut data) });
        give_back_work_area(dock);
    }
    // try_lock: a panic's hook comes here too, maybe with it held.
    if let Ok(mut until) = VEIL.try_lock() {
        *until = None;
    }
    for h in taskbars() {
        see_through(h, false);
    }
    let Ok(mut hidden) = HIDDEN.lock() else { return };
    appbar(ABM_SETSTATE, saved_state().unwrap_or(ABS_ALWAYSONTOP)); // Windows default when nothing was saved
    show_all(SW_SHOW);
    _ = fs::remove_file(state_file());
    *hidden = false;
}

fn saved_state() -> Option<u32> {
    fs::read_to_string(state_file()).ok()?.trim().parse().ok()
}

/// Windows is shutting down: whether its taskbar hides by itself, as the user had it (Explorer keeps
/// that; the rest goes with the session). May wait on Explorer for good. Not got through, the file
/// stays, for the next Z LAG Dock.
pub fn session_end() {
    if let Some(state) = saved_state() {
        crate::shell::tray::bypass(|| appbar(ABM_SETSTATE, state));
        _ = fs::remove_file(state_file());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parking_checks_the_space_beyond_the_edge_in_virtual_coordinates() {
        let m = RECT { left: -2560, top: -1440, right: 0, bottom: 0 };
        let bottom = RECT { top: -72, ..m };
        assert_eq!(parking_area(bottom, m), (-2, RECT { top: 0, bottom: 70, ..m }));
        let top = RECT { bottom: -1368, ..m };
        assert_eq!(parking_area(top, m), (-1510, RECT { top: -1510, bottom: -1440, ..m }));
    }

    #[test]
    fn a_strip_stacked_over_another_bar_is_told_apart_from_a_flush_one() {
        let m = RECT { left: 1280, top: 0, right: 3200, bottom: 1080 };
        for at in [Position::Left, Position::Right, Position::Top, Position::Bottom] {
            let flush = strip_of(m, at, 66);
            assert_eq!(gap(flush, m, at), 0);
            // Reserved while a 48 px taskbar held the edge.
            let mut above = m;
            match at {
                Position::Left => above.left += 48,
                Position::Right => above.right -= 48,
                Position::Top => above.top += 48,
                Position::Bottom => above.bottom -= 48,
            }
            assert_eq!(gap(strip_of(above, at, 66), m, at), 48);
        }
    }

    #[test]
    fn work_area_respects_each_display_and_other_appbars() {
        let m = RECT { left: -3840, top: -1080, right: 0, bottom: 1080 };
        for at in [Position::Left, Position::Right, Position::Top, Position::Bottom] {
            let strip = strip_of(m, at, 99); // 66 logical px at 150%
            let edge = match at {
                Position::Left => strip.right,
                Position::Right => strip.left,
                Position::Top => strip.bottom,
                Position::Bottom => strip.top,
            };
            let mut work = m;
            assert!(shrink(&mut work, at, edge));
            assert!(!shrink(&mut work, at, edge));
            let room = |r: RECT| (r.right - r.left) * (r.bottom - r.top);
            assert_eq!(room(work) + room(strip), room(m));
            let mut smaller = RECT { left: -3650, top: -900, right: -200, bottom: 900 };
            assert!(!shrink(&mut smaller, at, edge));
        }
    }
}
