//! Slint on bare Win32, no winit, no GPU (but what's behind the bar's glass: backdrop.rs):
//! - every Slint component gets its own `MinimalSoftwareWindow`, rendered into a 32-bit DIB and
//!   pushed to a per-pixel-alpha layered HWND ([`Layered`]) with `UpdateLayeredWindowIndirect`
//!   (dirty rect only). Alpha-0 pixels are click-through.
//! - Settings' window is a normal one instead ([`Framed`]): frame, caption, resizing, snapping;
//!   its DIB is copied onto it (dirty rect only, and on `WM_PAINT`).
//! - window procedures don't touch app state: they queue [`Msg`]s ([`take_msgs`]) that the main
//!   loop (app.rs) handles, so nothing re-enters while the app is borrowed.
//! - other threads wake the UI thread with one `PostMessage` to a message-only window: core bus
//!   events ([`BusSink`]) and `slint::invoke_from_event_loop` closures ([`drain`]).
//! - [`sleep`] waits in `MsgWaitForMultipleObjectsEx`: forever when idle, or on a high-resolution
//!   waitable timer while something animates.
pub mod resample;
mod cast; // a panel pouring out of its island
pub mod backdrop; // the bar's real glass
mod lens;
pub use cast::Cast;
use zlagdock_core::bus::{Event, Sink};
use zlagdock_core::settings::Position;
use slint::platform::software_renderer::{MinimalSoftwareWindow, PremultipliedRgbaColor, RepaintBufferType, TargetPixel};
use slint::platform::{Clipboard, EventLoopProxy, Key, Platform, PointerEventButton, WindowAdapter, WindowEvent};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Mutex, Once};
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Threading::{CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, CreateWaitableTimerExW, GetCurrentProcess, INFINITE, SetWaitableTimer, TIMER_ALL_ACCESS, TerminateProcess};
use windows::Win32::System::DataExchange::{COPYDATASTRUCT, CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, SetClipboardData};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, VIRTUAL_KEY, VK_BACK, VK_CONTROL, VK_DELETE, VK_DOWN, VK_END, VK_ESCAPE, VK_HOME, VK_LEFT, VK_MENU, VK_RETURN, VK_RIGHT, VK_SHIFT, VK_TAB, VK_UP};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

/* ---------------- pixels ---------------- */

/// A DIB pixel: premultiplied BGRA, what `UpdateLayeredWindow` with ULW_ALPHA wants.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Bgra {
    b: u8,
    g: u8,
    r: u8,
    a: u8,
}
impl Bgra {
    /// Itself drawn over `p` (premultiplied).
    pub fn over(&self, p: &mut slint::Rgba8Pixel) {
        match self.a {
            0 => {}
            255 => *p = slint::Rgba8Pixel { r: self.r, g: self.g, b: self.b, a: 255 },
            a => {
                let f = |d: u8, s: u8| (d as u16 * (255 - a) as u16 / 255) as u8 + s;
                *p = slint::Rgba8Pixel { r: f(p.r, self.r), g: f(p.g, self.g), b: f(p.b, self.b), a: f(p.a, a) };
            }
        }
    }
}
impl TargetPixel for Bgra {
    fn blend(&mut self, c: PremultipliedRgbaColor) {
        let ia = (255 - c.alpha) as u16;
        let f = |d: u8, s: u8| (d as u16 * ia / 255) as u8 + s;
        (self.r, self.g, self.b) = (f(self.r, c.red), f(self.g, c.green), f(self.b, c.blue));
        self.a = f(self.a, c.alpha);
    }
    fn from_rgb(r: u8, g: u8, b: u8) -> Self {
        Bgra { b, g, r, a: 255 }
    }
    fn background() -> Self {
        Bgra { b: 0, g: 0, r: 0, a: 0 }
    }
}

/* ---------------- Slint platform ---------------- */

thread_local! {
    /// The window adapter Slint asked for while the last component was built (see `create`).
    static CREATED: RefCell<Option<Rc<MinimalSoftwareWindow>>> = const { RefCell::new(None) };
}

/// Slint's clock (timers, animations, `animation-tick()`) counts from here, so Rust can tell a view
/// the tick a value was true at ([`tick_ms`]): the lyrics then run on in Slint by themselves.
static EPOCH: std::sync::LazyLock<std::time::Instant> = std::sync::LazyLock::new(std::time::Instant::now);

/// Slint's `animation-tick()` now, ms.
pub fn tick_ms() -> i64 {
    EPOCH.elapsed().as_millis() as i64
}

/// The window of the component being built, for [`create`].
pub(crate) fn new_window() -> Rc<MinimalSoftwareWindow> {
    let w = MinimalSoftwareWindow::new(RepaintBufferType::ReusedBuffer);
    CREATED.set(Some(w.clone()));
    w
}

struct Plat;
impl Platform for Plat {
    fn duration_since_start(&self) -> Duration {
        EPOCH.elapsed()
    }
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(new_window())
    }
    fn new_event_loop_proxy(&self) -> Option<Box<dyn EventLoopProxy>> {
        Some(Box::new(Proxy))
    }
    // Text fields (Start's search): Ctrl+C / X / V go through the system clipboard.
    fn set_clipboard_text(&self, text: &str, clipboard: Clipboard) {
        if matches!(clipboard, Clipboard::DefaultClipboard) {
            clipboard_set(text);
        }
    }
    fn clipboard_text(&self, clipboard: Clipboard) -> Option<String> {
        matches!(clipboard, Clipboard::DefaultClipboard).then(clipboard_get).flatten()
    }
}

/// CF_UNICODETEXT.
const CF_TEXT_W: u32 = 13;

fn clipboard_get() -> Option<String> {
    unsafe {
        OpenClipboard(None).ok()?;
        let text = (|| {
            let h = GetClipboardData(CF_TEXT_W).ok()?;
            let p = GlobalLock(HGLOBAL(h.0)) as *const u16;
            if p.is_null() {
                return None;
            }
            let mut n = 0;
            while *p.add(n) != 0 {
                n += 1;
            }
            let s = String::from_utf16_lossy(std::slice::from_raw_parts(p, n));
            _ = GlobalUnlock(HGLOBAL(h.0));
            Some(s)
        })();
        _ = CloseClipboard();
        text
    }
}

/// Files on the clipboard (CF_HDROP), as Explorer's Copy puts them: Paste in Explorer copies them,
/// in a chat or a mail attaches them.
pub fn clipboard_files(paths: &[String]) {
    use windows::Win32::UI::Shell::DROPFILES;
    // DROPFILES, then the paths: wide, each 0-ended, one more 0 at the end.
    let names: Vec<u16> = paths.iter().flat_map(|p| p.encode_utf16().chain(Some(0))).chain(Some(0)).collect();
    let head = size_of::<DROPFILES>();
    unsafe {
        if OpenClipboard(None).is_err() {
            return;
        }
        _ = EmptyClipboard();
        if let Ok(mem) = GlobalAlloc(GMEM_MOVEABLE, head + names.len() * 2) {
            let p = GlobalLock(mem) as *mut u8;
            if !p.is_null() {
                *(p as *mut DROPFILES) = DROPFILES { pFiles: head as u32, fWide: true.into(), ..Default::default() };
                std::ptr::copy_nonoverlapping(names.as_ptr() as *const u8, p.add(head), names.len() * 2);
                _ = GlobalUnlock(mem);
                _ = SetClipboardData(15, Some(HANDLE(mem.0))); // CF_HDROP; the clipboard owns it now
            }
        }
        _ = CloseClipboard();
    }
}

pub fn clipboard_set(text: &str) {
    let wide: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
    unsafe {
        if OpenClipboard(None).is_err() {
            return;
        }
        _ = EmptyClipboard();
        if let Ok(mem) = GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2) {
            let p = GlobalLock(mem) as *mut u16;
            if !p.is_null() {
                std::ptr::copy_nonoverlapping(wide.as_ptr(), p, wide.len());
                _ = GlobalUnlock(mem);
                // The clipboard owns the memory once this succeeds.
                _ = SetClipboardData(CF_TEXT_W, Some(HANDLE(mem.0)));
            }
        }
        _ = CloseClipboard();
    }
}

/// Build a Slint component (`|| DockUi::new().unwrap()`) and get the software window it renders
/// into, to wrap in a [`Layered`]. One call per top-level component.
pub fn create<T>(new: impl FnOnce() -> T) -> (T, Rc<MinimalSoftwareWindow>) {
    let c = new();
    (c, CREATED.take().expect("component created no window"))
}

/* ---------------- waking the UI thread ---------------- */

/// Posted to the message window when another thread queued something.
const WM_WAKE: u32 = WM_APP + 1;

type Call = Box<dyn FnOnce() + Send>;
static EVENTS: Mutex<Vec<Event>> = Mutex::new(Vec::new());
static CALLS: Mutex<Vec<Call>> = Mutex::new(Vec::new());
/// A WM_WAKE is in flight: don't post another (bursts cost one message).
static POSTED: AtomicBool = AtomicBool::new(false);
static MSG_HWND: AtomicIsize = AtomicIsize::new(0);

/// The module our windows' classes and icon come from: ZLagDock.exe's own, or the proxy DLL's
/// when hosted inside Explorer (see `zlagdock_core::shell::apps::set_host_module`).
pub(crate) fn module() -> HINSTANCE {
    zlagdock_core::shell::apps::module()
}

/// Hosted inside the shell: our windows belong to the DLL's module, not the process's exe.
pub fn set_module(m: usize) {
    zlagdock_core::shell::apps::set_host_module(m);
}

fn wake() {
    if !POSTED.swap(true, Ordering::AcqRel) {
        let h = HWND(MSG_HWND.load(Ordering::Acquire) as _);
        unsafe { _ = PostMessageW(Some(h), WM_WAKE, WPARAM(0), LPARAM(0)) };
    }
}

/// zlagdock-core's events, delivered on the UI thread through [`drain`].
pub struct BusSink;
impl Sink for BusSink {
    fn emit(&self, event: Event) {
        EVENTS.lock().unwrap_or_else(|e| e.into_inner()).push(event);
        wake();
    }
}

struct Proxy;
impl EventLoopProxy for Proxy {
    fn quit_event_loop(&self) -> Result<(), slint::EventLoopError> {
        self.invoke_from_event_loop(Box::new(|| unsafe { PostQuitMessage(0) }))
    }
    fn invoke_from_event_loop(&self, f: Call) -> Result<(), slint::EventLoopError> {
        CALLS.lock().unwrap_or_else(|e| e.into_inner()).push(f);
        wake();
        Ok(())
    }
}

/// Run what other threads queued: `slint::invoke_from_event_loop` closures, then bus events.
pub fn drain(mut on_event: impl FnMut(Event)) {
    POSTED.store(false, Ordering::Release);
    let calls = std::mem::take(&mut *CALLS.lock().unwrap_or_else(|e| e.into_inner()));
    for c in calls {
        c();
    }
    let events = std::mem::take(&mut *EVENTS.lock().unwrap_or_else(|e| e.into_inner()));
    // Latest-wins coalescing: a settings slider drag queues dozens of full applies (and the
    // visualizer queues levels at frame rate); handling every one leaves this thread chewing
    // backlog long after the drag ends, which reads as a hang. Only the last of each matters.
    let last_settings = events.iter().rposition(|e| matches!(e, Event::Settings(_)));
    let last_levels = events.iter().rposition(|e| matches!(e, Event::MediaLevels { .. }));
    for (i, e) in events.into_iter().enumerate() {
        let stale = (matches!(e, Event::Settings(_)) && Some(i) != last_settings)
            || (matches!(e, Event::MediaLevels { .. }) && Some(i) != last_levels);
        if !stale {
            on_event(e);
        }
    }
}

/* ---------------- window messages ---------------- */

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Button {
    Left,
    Right,
    Middle,
}

/// What the window procedures saw, in physical px relative to the window.
#[derive(Clone, Copy, Debug)]
pub enum Msg {
    Move(i32, i32),
    Leave,
    Down(Button, i32, i32),
    Up(Button, i32, i32),
    /// Wheel delta (120 per notch), at x, y.
    Wheel(i32, i32, i32),
    /// Display topology, session or mode changed.
    Displays,
    /// Only this window's DPI changed (also fires when a popup crosses monitors).
    Dpi(u32),
    TaskbarCreated,
    /// `taskbar::APPBAR_MSG`: Explorer about this window's appbar.
    Appbar,
    /// The wall clock jumped: resume from sleep (WM_POWERBROADCAST) or WM_TIMECHANGE.
    TimeChanged,
    /// The power status changed: plugged in or out, the battery's charge (WM_POWERBROADCAST).
    Power,
    /// A key went down (virtual-key code) / the window lost the activation. Only a window
    /// that took the focus (`Layered::take_focus`) ever gets these.
    Key(u32),
    /// ...and came back up (modifiers matter to a text field).
    KeyUp(u32),
    /// A typed character (WM_CHAR, UTF-16 unit; control chars too: Backspace comes as `Key`).
    Char(u32),
    Deactivate,
    /// A drag (files, text...) is over the window (client px): see [`take_dropped`].
    DragOver(i32, i32),
    /// ...and left without dropping (or dropped what the window doesn't take).
    DragLeave,
    /// ...and were dropped (client px); their paths come from [`take_dropped`].
    Dropped(i32, i32),
}

/// Alpha below which a pixel counts as see-through: no click, no hover. [`Layered::clear_faint`]
/// makes such pixels fully transparent before they reach the screen, so Windows lets the pointer
/// through to the app behind itself.
const HIT_ALPHA: u8 = 16;

thread_local! {
    static MSGS: RefCell<Vec<(HWND, Msg)>> = const { RefCell::new(Vec::new()) };
    /// Where each layered window belongs: anyone moving it elsewhere is overruled.
    static HOMES: RefCell<Vec<(isize, POINT)>> = const { RefCell::new(Vec::new()) };
    static HOVERED: RefCell<Vec<isize>> = const { RefCell::new(Vec::new()) };
    /// Where on screen a layered window leaves the pointer to Z LAG Dock's window behind it.
    static HOLES: RefCell<Vec<(isize, RECT)>> = const { RefCell::new(Vec::new()) };
    /// The one hole per window `hole()` manages, apart from `HOLES`: the two callers (the bar's
    /// bubble gaps, a widget panel over the bar) must not erase each other's.
    static HOLE1: RefCell<Vec<(isize, RECT)>> = const { RefCell::new(Vec::new()) };
    /// Where a layered window keeps the pointer even where it draws (nearly) nothing: the
    /// dock's own pill, whose glass can fade past the hit test's alpha cut.
    static SOLIDS: RefCell<Vec<(isize, RECT)>> = const { RefCell::new(Vec::new()) };
    /// Each layered window's current pixels (hwnd, bits, w, h), for the hit test: a see-through
    /// pixel of the dock (its pill's padding, a panel's corners) lets the click through to the
    /// window behind, so only what's drawn is clicked.
    static ALPHAS: RefCell<Vec<(isize, *mut Bgra, i32, i32)>> = const { RefCell::new(Vec::new()) };
    /// The paths of the last drop (`Msg::Dropped`).
    static DROPPED: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// The files of the `Msg::Dropped` being handled.
pub fn take_dropped() -> Vec<String> {
    DROPPED.take()
}

/// Everything the window procedures queued since the last call.
pub fn take_msgs() -> Vec<(HWND, Msg)> {
    MSGS.take()
}

/// Note a layered window's pixels (each present: the DIB may be new).
fn register_alpha(h: isize, bits: *mut Bgra, size: SIZE) {
    if bits.is_null() || size.cx <= 0 || size.cy <= 0 {
        return;
    }
    ALPHAS.with_borrow_mut(|v| {
        if let Some(e) = v.iter_mut().find(|e| e.0 == h) {
            *e = (h, bits, size.cx, size.cy);
        } else {
            v.push((h, bits, size.cx, size.cy));
        }
    });
}

/// The alpha of window `h`'s pixel at client (`x`, `y`), if its pixels are known.
fn alpha_at(h: isize, x: i32, y: i32) -> Option<u8> {
    ALPHAS.with_borrow(|v| {
        let (_, bits, cx, cy) = *v.iter().find(|e| e.0 == h)?;
        if x < 0 || y < 0 || x >= cx || y >= cy || bits.is_null() {
            return None;
        }
        Some(unsafe { (*bits.add((y * cx + x) as usize)).a })
    })
}

pub(crate) fn push(h: HWND, m: Msg) {
    MSGS.with_borrow_mut(|q| q.push((h, m)));
}

const WM_MOUSELEAVE: u32 = 0x02A3;

thread_local! {
    /// The window a button was pressed on, until it's let go.
    static HELD: std::cell::Cell<isize> = const { std::cell::Cell::new(0) };
    /// The same as Slint has it (`forward`): on which window, which button.
    static PRESSED: std::cell::Cell<Option<(*const MinimalSoftwareWindow, PointerEventButton)>> = const { std::cell::Cell::new(None) };
}

/// Set when the app owns the taskbar (not --dev-overlay): logoff/shutdown gives it back.
pub static SHELL: AtomicBool = AtomicBool::new(false);

/// The pointer's shape over Z LAG Dock's windows, from `set_cursor` (0: the class's arrow).
static CURSOR: AtomicIsize = AtomicIsize::new(0);

/// Show cursor `id` (an IDC_*) over Z LAG Dock's windows from now on; None: the arrow again (bar/dock/arrange.rs).
pub fn set_cursor(id: Option<PCWSTR>) {
    let c = match id {
        Some(id) => unsafe { LoadCursorW(None, id) }.ok(),
        None => None,
    };
    let was = CURSOR.swap(c.map_or(0, |c| c.0 as isize), Ordering::Relaxed);
    if (c.is_some() || was != 0)
        && let Some(shown) = c.or_else(|| unsafe { LoadCursorW(None, IDC_ARROW) }.ok())
    {
        unsafe { _ = SetCursor(Some(shown)) };
    }
}

/// The pointer and the keys on one of Z LAG Dock's windows, queued as [`Msg`]s. False: not one of those.
fn input(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> bool {
    let xy = || ((lp.0 & 0xffff) as i16 as i32, ((lp.0 >> 16) & 0xffff) as i16 as i32);
    match msg {
        WM_MOUSEMOVE => {
            let fresh = HOVERED.with_borrow_mut(|v| !v.contains(&(h.0 as isize)) && { v.push(h.0 as isize); true });
            if fresh {
                let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
                unsafe { _ = TrackMouseEvent(&mut t) };
            }
            let (x, y) = xy();
            push(h, Msg::Move(x, y));
        }
        WM_MOUSELEAVE => {
            HOVERED.with_borrow_mut(|v| v.retain(|&x| x != h.0 as isize));
            push(h, Msg::Leave);
        }
        WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_LBUTTONUP | WM_RBUTTONUP | WM_MBUTTONUP => {
            let b = match msg {
                WM_LBUTTONDOWN | WM_LBUTTONUP => Button::Left,
                WM_RBUTTONDOWN | WM_RBUTTONUP => Button::Right,
                _ => Button::Middle,
            };
            let (x, y) = xy();
            if matches!(msg, WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN) {
                HELD.set(h.0 as isize);
                unsafe { SetCapture(h) };
                push(h, Msg::Down(b, x, y));
            } else {
                HELD.set(0);
                unsafe { _ = ReleaseCapture() };
                push(h, Msg::Up(b, x, y));
            }
        }
        // Another window took the pointer with the button down: its release won't come here.
        WM_CAPTURECHANGED if HELD.get() == h.0 as isize && lp.0 != h.0 as isize => {
            HELD.set(0);
            push(h, Msg::Leave);
        }
        WM_MOUSEWHEEL => {
            let mut p = POINT { x: xy().0, y: xy().1 }; // screen coords for this one
            unsafe { _ = ScreenToClient(h, &mut p) };
            push(h, Msg::Wheel((wp.0 >> 16) as i16 as i32, p.x, p.y));
        }
        // Only reach a window that took the focus (menu, Start, Settings).
        WM_KEYDOWN => push(h, Msg::Key(wp.0 as u32)),
        WM_KEYUP => push(h, Msg::KeyUp(wp.0 as u32)),
        WM_CHAR => push(h, Msg::Char(wp.0 as u32)),
        _ => return false,
    }
    true
}

unsafe extern "system" fn layered_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if input(h, msg, wp, lp) {
        return unsafe { DefWindowProcW(h, msg, wp, lp) };
    }
    match msg {
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_CREATE => zlagdock_core::shell::apps::mark_own(h.0 as isize),
        WM_DESTROY => {
            zlagdock_core::shell::apps::unmark_own(h.0 as isize);
            ALPHAS.with_borrow_mut(|v| v.retain(|e| e.0 != h.0 as isize));
            SOLIDS.with_borrow_mut(|v| v.retain(|e| e.0 != h.0 as isize));
        }
        WM_NCHITTEST => {
            let (x, y) = ((lp.0 & 0xffff) as i16 as i32, ((lp.0 >> 16) & 0xffff) as i16 as i32);
            {
                static LASTH: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
                let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
                if now >= LASTH.load(std::sync::atomic::Ordering::Relaxed) + 3 {
                    LASTH.store(now, std::sync::atomic::Ordering::Relaxed);
                    crate::widgets::diaglog(&format!("nchittest at {x},{y} hw={} tid={:?} holes={} solids={}", h.0 as isize, std::thread::current().id(), HOLES.with_borrow(|v| v.iter().filter(|(w, _)| *w == h.0 as isize).count()), SOLIDS.with_borrow(|v| v.iter().filter(|w| w.0 == h.0 as isize).count())));
                }
            }
            if HOLES.with_borrow(|v| v.iter().any(|(w, r)| *w == h.0 as isize && x >= r.left && x < r.right && y >= r.top && y < r.bottom))
                || HOLE1.with_borrow(|v| v.iter().any(|(w, r)| *w == h.0 as isize && x >= r.left && x < r.right && y >= r.top && y < r.bottom))
            {
                spite(&format!("nchittest at {x},{y} tid={:?}: HOLE -> transparent", std::thread::current().id()));
                return LRESULT(HTTRANSPARENT as isize);
            }
            // A marked solid (the dock's pill): the click is this window's even where its
            // glass has faded past the alpha cut below; the app behind never sees it.
            if SOLIDS.with_borrow(|v| v.iter().any(|(w, r)| *w == h.0 as isize && x >= r.left && x < r.right && y >= r.top && y < r.bottom)) {
                return LRESULT(HTCLIENT as isize);
            }
            // A pixel drawn (nearly) not at all — the dock's padding, a panel's corners: the
            // click belongs to whatever is behind, only what's drawn is clicked.
            // Windows gives screen px here; HOLES/SOLIDS are screen rects, but the window's
            // pixels are read in client px.
            let mut p = POINT { x, y };
            unsafe { _ = ScreenToClient(h, &mut p) };
            if alpha_at(h.0 as isize, p.x, p.y).is_some_and(|a| a < HIT_ALPHA) {
                return LRESULT(HTTRANSPARENT as isize);
            }
            if HOLES.with_borrow(|v| v.iter().any(|(w, _)| *w == h.0 as isize)) || SOLIDS.with_borrow(|v| v.iter().any(|w| w.0 == h.0 as isize)) {
                spite(&format!("nchittest at {x},{y} tid={:?}: fallthrough holes={} solids={}", std::thread::current().id(), HOLES.with_borrow(|v| v.iter().filter(|(w, _)| *w == h.0 as isize).count()), SOLIDS.with_borrow(|v| v.iter().filter(|w| w.0 == h.0 as isize).count())));
            }
        }
        // `set_cursor`'s shape over the content (else DefWindowProc: the class's arrow).
        WM_SETCURSOR if lp.0 & 0xffff == HTCLIENT as isize && CURSOR.load(Ordering::Relaxed) != 0 => {
            unsafe { _ = SetCursor(Some(HCURSOR(CURSOR.load(Ordering::Relaxed) as _))) };
            return LRESULT(1);
        }
        WM_ACTIVATE if wp.0 & 0xffff == WA_INACTIVE as usize => push(h, Msg::Deactivate),
        WM_WINDOWPOSCHANGING => {
            // Windows shoves windows out of a freshly reserved appbar strip: stay home.
            let wp = unsafe { &mut *(lp.0 as *mut WINDOWPOS) };
            if wp.flags.0 & SWP_NOMOVE.0 == 0
                && let Some(p) = HOMES.with_borrow(|v| v.iter().find(|x| x.0 == h.0 as isize).map(|x| x.1))
            {
                (wp.x, wp.y) = (p.x, p.y);
            }
        }
        WM_DPICHANGED => push(h, Msg::Dpi(wp.0 as u32 & 0xffff)),
        WM_TIMECHANGE => push(h, Msg::TimeChanged),
        WM_POWERBROADCAST if wp.0 as u32 == PBT_APMRESUMEAUTOMATIC => push(h, Msg::TimeChanged),
        // PBT_APMPOWERSTATUSCHANGE (every dock gets it: a few in a row, each cheap).
        WM_POWERBROADCAST if wp.0 as u32 == 0x000A => push(h, Msg::Power),
        // `taskkill` (without /F), the installer: quit cleanly (gives the shell back) instead of
        // DefWindowProc destroying one dock under us.
        WM_CLOSE => {
            unsafe { PostQuitMessage(0) };
            return LRESULT(0);
        }
        WM_ENDSESSION if wp.0 != 0 && SHELL.load(Ordering::Relaxed) => {
            if lp.0 as u32 & ENDSESSION_CLOSEAPP != 0 {
                // Only Z LAG Dock is asked to go (an installer): Windows stays, and gets its shell back.
                unsafe { PostQuitMessage(0) };
                return LRESULT(0);
            }
            session_end();
        }
        m if m == zlagdock_core::shell::taskbar::APPBAR_MSG => push(h, Msg::Appbar),
        _ => {}
    }
    unsafe { DefWindowProcW(h, msg, wp, lp) }
}

/// Signing out, or Windows shutting down: everything goes with the session, so only what Windows would
/// remember is put back. Never for long: Explorer may not answer any more, and past 5 s Windows tells
/// the user that Z LAG Dock doesn't let it shut down. Then out, at once.
fn session_end() {
    within(Duration::from_secs(1), || {
        zlagdock_core::shell::debloat::session_end();
        zlagdock_core::shell::taskbar::session_end();
    });
    // Hosted inside Explorer, "out at once" must not take the shell with it: quit the loop
    // instead (the session is ending anyway; Explorer goes by Windows' own hand).
    if zlagdock_core::shell::apps::hosted() {
        unsafe { PostQuitMessage(0) };
    } else {
        unsafe { _ = TerminateProcess(GetCurrentProcess(), 0) };
    }
}

/// Do it on another thread, waiting for it no longer than `most`.
fn within(most: Duration, f: impl FnOnce() + Send + 'static) {
    let (done, wait) = std::sync::mpsc::channel::<()>();
    std::thread::spawn(move || {
        let _done = done; // (hangs up when it's over)
        f();
    });
    _ = wait.recv_timeout(most);
}

#[test]
fn the_end_of_the_session_waits_for_nobody() {
    let t = Instant::now();
    within(Duration::from_secs(5), || ());
    assert!(t.elapsed() < Duration::from_secs(4)); // done: no more waiting
    within(Duration::from_millis(50), || std::thread::sleep(Duration::from_secs(60))); // Explorer hung
    assert!(t.elapsed() < Duration::from_secs(8));
}

unsafe extern "system" fn msg_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // WM_WAKE only has to wake the loop; drain() runs right after the message pump.
    // PBT_POWERSETTINGCHANGE: the battery's charge, plugged in or out, Energy saver
    // (sysicons::watch_power, registered on this window in `init`).
    if msg == WM_POWERBROADCAST && wp.0 as u32 == 0x8013 {
        push(h, Msg::Power);
        return LRESULT(1);
    }
    unsafe { DefWindowProcW(h, msg, wp, lp) }
}

/// The window classes of [`Layered`] and of the wake window (again does nothing).
pub(crate) fn classes() {
    unsafe {
        let inst = module();
        let cursor = LoadCursorW(None, IDC_ARROW).unwrap();
        let classes: [(PCWSTR, WNDPROC); 2] = [(w!("Z LAG Dock-layered"), Some(layered_proc)), (w!("Z LAG Dock-msg"), Some(msg_proc))];
        for (name, proc) in classes {
            let wc = WNDCLASSW { lpfnWndProc: proc, hInstance: inst, lpszClassName: name, hCursor: cursor, ..Default::default() };
            RegisterClassW(&wc);
        }
    }
}

/// Once, on the UI thread, before any window: the Slint platform, the window classes, the wake
/// window and the bus sink. A hosted restart runs this again on the same thread: only the first
/// call does anything (the platform and classes are already set, and a second message window or
/// power watch would only pile up) — and never panic on the already-set platform (it looped).
pub fn init() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
    classes();
    unsafe {
        let inst = module();
        let cursor = LoadCursorW(None, IDC_ARROW).unwrap();
        // Settings' window, with Z LAG Dock's icon (resource 1, build.rs) in its caption and taskbar button.
        let icon = LoadIconW(Some(inst), PCWSTR(1 as _)).unwrap_or_default();
        let wc = WNDCLASSW { lpfnWndProc: Some(framed_proc), hInstance: inst, lpszClassName: FRAMED_CLASS, hCursor: cursor, hIcon: icon, ..Default::default() };
        RegisterClassW(&wc);
        let h = CreateWindowExW(WINDOW_EX_STYLE(0), w!("Z LAG Dock-msg"), None, WINDOW_STYLE(0), 0, 0, 0, 0, Some(HWND_MESSAGE), None, Some(inst), None).unwrap();
        MSG_HWND.store(h.0 as isize, Ordering::Release);
        zlagdock_core::shell::apps::mark_own(h.0 as isize);
        zlagdock_core::shell::sysicons::watch_power(h);
    }
    // Hosted, a restart (after a crash or a quit) runs this again on the same thread, where the
    // platform is already set: that's an error to ignore, not to panic on (it looped for good).
    _ = slint::platform::set_platform(Box::new(Plat));
    zlagdock_core::bus::set_sink(BusSink);
    });
}

/* ---------------- input to Slint ---------------- */

/// Lets go of the Shift, Ctrl and Alt that Slint has down and the keyboard doesn't. It keeps one state for
/// all of Z LAG Dock's windows, and a release made in another app (Win+Shift+S, Ctrl+Esc) never comes: with
/// Shift the wheel scrolled sideways, with Ctrl nothing could be typed.
fn let_go(win: &MinimalSoftwareWindow) {
    let held = |k: VIRTUAL_KEY| unsafe { GetKeyState(k.0 as i32) < 0 };
    let mut now = i_slint_core::items::KeyboardModifiers::default();
    (now.shift, now.control, now.alt) = (held(VK_SHIFT), held(VK_CONTROL), held(VK_MENU));
    i_slint_core::window::WindowInner::from_pub(win.window()).release_modifiers_not_held(now);
}

/// Hand a pointer message to Slint too (TouchArea hover visuals), `k` = physical px per logical.
fn forward(win: &MinimalSoftwareWindow, m: Msg, k: f32) {
    let_go(win);
    // A press whose release never came: ended off the window, so it clicks nothing. Slint would go on
    // giving what was pressed all of the pointer's: nothing else scrolled or took a click.
    if matches!(m, Msg::Leave | Msg::Down(..))
        && let Some((_, button)) = PRESSED.take().filter(|p| std::ptr::eq(p.0, win))
    {
        win.dispatch_event(WindowEvent::PointerReleased { position: slint::LogicalPosition::new(-1e4, -1e4), button });
    }
    let at = |x: i32, y: i32| slint::LogicalPosition::new(x as f32 / k, y as f32 / k);
    let button = |b: Button| match b {
        Button::Left => PointerEventButton::Left,
        Button::Right => PointerEventButton::Right,
        Button::Middle => PointerEventButton::Middle,
    };
    let ev = match m {
        Msg::Move(x, y) => WindowEvent::PointerMoved { position: at(x, y) },
        Msg::Leave => WindowEvent::PointerExited,
        Msg::Down(b, x, y) => WindowEvent::PointerPressed { position: at(x, y), button: button(b) },
        Msg::Up(b, x, y) => WindowEvent::PointerReleased { position: at(x, y), button: button(b) },
        // A notch as winit gives it (phase Moved): Flickables glide over it, as in a browser.
        // PointerScrolled is phase Cancelled, which jumps the whole notch at once.
        Msg::Wheel(d, x, y) => WindowEvent::internal(i_slint_core::input::BackendMouseEvent::Wheel {
            position: i_slint_core::lengths::LogicalPoint::new(x as f32 / k, y as f32 / k),
            delta_x: 0.0,
            delta_y: d as f32,
            phase: i_slint_core::input::TouchPhase::Moved,
        }),
        _ => return,
    };
    match m {
        Msg::Down(b, ..) => PRESSED.set(Some((win, button(b)))),
        Msg::Up(..) => PRESSED.set(None),
        _ => {}
    }
    win.dispatch_event(ev);
}

/// The keys go somewhere: what had the focus may be gone (its page changed), and Slint would drop
/// them, Esc and Ctrl+K too. Then the window's first stop takes them, its `KitKeys`.
pub(crate) fn refocus(win: &MinimalSoftwareWindow) {
    let inner = i_slint_core::window::WindowInner::from_pub(win.window());
    let gone = inner.focus_item.borrow().upgrade().is_none();
    if gone {
        inner.focus_next_item();
    }
}

/// Give Slint's focused text field a key (virtual-key code): the editing keys, the modifiers
/// and Ctrl+letter shortcuts. Typed characters come through [`text`].
pub(crate) fn key(win: &MinimalSoftwareWindow, vk: u32, down: bool) {
    let state = |k: VIRTUAL_KEY| unsafe { GetKeyState(k.0 as i32) < 0 };
    let special = match VIRTUAL_KEY(vk as u16) {
        VK_BACK => Some(Key::Backspace),
        VK_DELETE => Some(Key::Delete),
        VK_LEFT => Some(Key::LeftArrow),
        VK_RIGHT => Some(Key::RightArrow),
        VK_UP => Some(Key::UpArrow),
        VK_DOWN => Some(Key::DownArrow),
        VK_HOME => Some(Key::Home),
        VK_END => Some(Key::End),
        VK_RETURN => Some(Key::Return),
        VK_ESCAPE => Some(Key::Escape),
        VK_TAB => Some(Key::Tab), // Slint goes to the next control (Shift held: the previous one)
        VK_SHIFT => Some(Key::Shift),
        VK_CONTROL => Some(Key::Control),
        VK_MENU => Some(Key::Alt),
        _ => None,
    };
    // Ctrl+A / C / V...: the shortcut's letter (WM_CHAR would give a control character). AltGr
    // is Ctrl+Alt: its letters are typing.
    let text = match special {
        Some(k) => char::from(k),
        None if (0x41..=0x5a).contains(&vk) && state(VK_CONTROL) && !state(VK_MENU) => (vk as u8 + 32) as char,
        None => return,
    };
    let text = text.to_string().into();
    win.dispatch_event(if down { WindowEvent::KeyPressed { text } } else { WindowEvent::KeyReleased { text } });
}

/// A typed character to the focused text field.
pub(crate) fn text(win: &MinimalSoftwareWindow, c: char) {
    let_go(win);
    let text: slint::SharedString = c.to_string().into();
    let state = |k: VIRTUAL_KEY| unsafe { GetKeyState(k.0 as i32) < 0 };
    // AltGr (Ctrl+Alt) types: Slint ignores text typed while Control is held, so lift it.
    let altgr = state(VK_CONTROL) && state(VK_MENU);
    let ctrl = || char::from(Key::Control).to_string();
    if altgr {
        win.dispatch_event(WindowEvent::KeyReleased { text: ctrl().into() });
    }
    win.dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
    win.dispatch_event(WindowEvent::KeyReleased { text });
    if altgr {
        win.dispatch_event(WindowEvent::KeyPressed { text: ctrl().into() });
    }
}

/// A `Msg::Char` to the focused text field: a surrogate pair (an emoji) makes one character;
/// control characters are left out (their keys come through [`key`]).
fn char_unit(win: &MinimalSoftwareWindow, hi: &std::cell::Cell<u16>, u: u32) {
    let u = u as u16;
    if (0xD800..0xDC00).contains(&u) {
        hi.set(u);
        return;
    }
    let c = if (0xDC00..0xE000).contains(&u) { char::decode_utf16([hi.replace(0), u]).next().and_then(Result::ok) } else { char::from_u32(u32::from(u)) };
    if let Some(c) = c.filter(|c| !c.is_control()) {
        text(win, c);
    }
}

/* ---------------- layered windows ---------------- */

thread_local! {
    static IN_MEMORY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// From now on this thread's layered windows are only drawn in memory: Settings acts out what's new
/// with the bar's own (settings_app/show.rs), and opens no other.
pub fn in_memory() {
    IN_MEMORY.set(true);
}

/// A topmost, never-activating, per-pixel-alpha window showing one Slint component.
/// A picture laid over what Slint drew: one that is another many times a second (media's waves). Slint
/// went through the whole bar for each; this costs the picture's own pixels.
#[derive(Clone)]
pub struct Over {
    /// Its top-left in the window, px.
    pub at: (i32, i32),
    pub img: slint::SharedPixelBuffer<slint::Rgba8Pixel>,
    /// Drawn in this colour, only its alpha counts (None: in its own).
    pub tint: Option<[u8; 3]>,
    pub opacity: f32,
}

impl PartialEq for Over {
    fn eq(&self, o: &Over) -> bool {
        // (Both are kept: the same address is the same picture.)
        (self.at, self.tint, self.opacity) == (o.at, o.tint, o.opacity) && self.img.as_bytes().as_ptr() == o.img.as_bytes().as_ptr() && self.img.size() == o.img.size()
    }
}

impl Over {
    /// Its box in a window `w` x `h`.
    fn rect(&self, (w, h): (i32, i32)) -> RECT {
        let (x, y) = self.at;
        RECT { left: x.clamp(0, w), top: y.clamp(0, h), right: (x + self.img.width() as i32).clamp(0, w), bottom: (y + self.img.height() as i32).clamp(0, h) }
    }

    /// Onto `buf`; what was there, to put it back (`lift`).
    fn lay(&self, buf: &mut [Bgra], size: (i32, i32)) -> Vec<Bgra> {
        let (r, src, o) = (self.rect(size), self.img.as_slice(), (self.opacity.clamp(0.0, 1.0) * 256.0) as u32);
        let mut under = Vec::with_capacity(((r.right - r.left) * (r.bottom - r.top)) as usize);
        for y in r.top..r.bottom {
            let row = &mut buf[(y * size.0 + r.left) as usize..(y * size.0 + r.right) as usize];
            under.extend_from_slice(row);
            let from = &src[((y - self.at.1) * self.img.width() as i32 + r.left - self.at.0) as usize..];
            for (d, s) in row.iter_mut().zip(from).filter(|p| p.1.a > 0) {
                let a = s.a as u32 * o / 256;
                let [cr, cg, cb] = self.tint.unwrap_or([s.r, s.g, s.b]).map(|c| (c as u32 * a / 255) as u8);
                d.blend(PremultipliedRgbaColor { red: cr, green: cg, blue: cb, alpha: a as u8 });
            }
        }
        under
    }

    fn lift(&self, buf: &mut [Bgra], size: (i32, i32), under: &[Bgra]) {
        let r = self.rect(size);
        for (y, row) in (r.top..r.bottom).zip(under.chunks_exact(((r.right - r.left) as usize).max(1))) {
            buf[(y * size.0 + r.left) as usize..(y * size.0 + r.right) as usize].copy_from_slice(row);
        }
    }
}

/// A window coming or going: Windows fades and moves the whole of it, nothing is drawn again (a
/// panel redrawn at every step took a millisecond or more of each frame). It comes fast from the
/// first frame and lands softly; it goes quicker.
struct Passage {
    /// None: its first picture isn't up yet.
    since: Option<Instant>,
    /// Where it started: how much of it showed, how far along `way` it was (1: all of it).
    from: (f32, f32),
    out: bool,
    /// Physical px, from its place towards the bar's side.
    way: POINT,
}

impl Passage {
    const FADE_IN: f32 = 0.15;
    const LAND: f32 = 0.24;
    const OUT: f32 = 0.12;

    /// After `t` seconds: how much of it shows and how far it is, 0..1; None: it has arrived.
    fn at(&self, t: f32) -> Option<(f32, f32)> {
        let (a, w) = self.from;
        if self.out {
            let p = t / Self::OUT;
            return (p < 1.0).then(|| (a * (1.0 - p * p), w + (1.0 - w) * p * p));
        }
        let left = 1.0 - (t / Self::FADE_IN).min(1.0);
        (t < Self::LAND).then(|| (1.0 - (1.0 - a) * left * left, w * (1.0 - t / Self::LAND).powi(4)))
    }

    fn now(&self) -> (f32, f32) {
        let to = if self.out { (0.0, 1.0) } else { (1.0, 0.0) };
        self.since.map_or(self.from, |t| self.at(t.elapsed().as_secs_f32()).unwrap_or(to))
    }
}

pub struct Layered {
    pub hwnd: HWND,
    pub win: Rc<MinimalSoftwareWindow>,
    memdc: HDC,
    dib: Option<HBITMAP>,
    bits: *mut Bgra,
    /// The stamped copy pushed to the screen: Slint's own buffer (`bits`) must stay exactly
    /// what Slint rendered, or its reused-buffer damage tracking skips the pixels our stamps
    /// zeroed (holes, faint) and the surface never heals.
    smemdc: HDC,
    sdib: Option<HBITMAP>,
    sbits: *mut Bgra,
    ssize: SIZE,
    /// Physical px, screen coords.
    pub pos: POINT,
    pub size: SIZE,
    pub scale: f32,
    /// The next update must cover the whole window (new DIB / size).
    full: bool,
    /// The picture fades out towards the window's ends (left and right; a tall one's, top and bottom): over how many px, how much
    /// at each (0 not, 1 to nothing). For what moves past them, which is drawn again as it goes.
    pub fade: (f32, f32, f32),
    /// Parts drawn blurred (window px, how much in px), within their own outline: a bubble melting
    /// into its panel. What's in them has to be drawn again every frame meanwhile, or `whole`.
    pub melt: Vec<(RECT, f32)>,
    /// How much of the whole of it shows ([`Layered::set_alpha`]).
    pub alpha: u8,
    /// How far from `pos` it's shown ([`Layered::shift`]).
    off: POINT,
    /// Coming or going ([`Layered::come`], [`Layered::go`]).
    passage: Option<Passage>,
    /// The pictures over Slint's ([`Layered::lay`]), and those in the buffer with what's under them.
    over: Vec<Over>,
    laid: Vec<(Over, Vec<Bgra>)>,
    /// A panel pouring out of its island: Slint draws only what's in it (cast.rs).
    pub cast: Option<Cast>,
    caster: Option<cast::Caster>,
    /// Slint's last picture isn't what's in the buffer: it draws all of it.
    lost: bool,
    /// Draw all of it again while something melts, and once more after.
    pub whole: bool,
    melted: bool,
    tmp: Vec<Bgra>,
    /// A typed character's first half (a high surrogate: an emoji), waiting for its second.
    hi: std::cell::Cell<u16>,
}

impl Layered {
    /// Hand a pointer message to Slint too (TouchArea hover visuals), `k` = physical px per logical.
    pub fn forward(&self, m: Msg, k: f32) {
        forward(&self.win, m, k);
    }

    /// Give Slint's focused text field a key (virtual-key code): the editing keys, the modifiers
    /// and Ctrl+letter shortcuts. Typed characters come through [`Layered::char_unit`].
    pub fn key(&self, vk: u32, down: bool) {
        key(&self.win, vk, down);
    }

    /// A typed character to the focused text field.
    pub fn text(&self, c: char) {
        text(&self.win, c);
    }

    /// Before a key, in a window built on the kit: see [`refocus`].
    pub fn refocus(&self) {
        refocus(&self.win);
    }

    /// A `Msg::Char` to the focused text field: a surrogate pair (an emoji) makes one character;
    /// control characters are left out (their keys come through [`Layered::key`]).
    pub fn char_unit(&self, u: u32) {
        char_unit(&self.win, &self.hi, u);
    }

    /// The window is the active one (a text field draws its caret, takes keys).
    pub fn activate(&self) {
        self.win.dispatch_event(WindowEvent::WindowActiveChanged(true));
    }

    pub fn new(win: Rc<MinimalSoftwareWindow>) -> Self {
        if IN_MEMORY.get() {
            return Self::headless(win);
        }
        let hwnd = unsafe {
            let inst = module();
            let ex = WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
            CreateWindowExW(ex, w!("Z LAG Dock-layered"), w!("Z LAG Dock"), WS_POPUP, 0, 0, 1, 1, None, None, Some(inst.into()), None).unwrap()
        };
        let memdc = unsafe { CreateCompatibleDC(None) };
        let smemdc = unsafe { CreateCompatibleDC(None) };
        Layered { hwnd, win, memdc, dib: None, bits: std::ptr::null_mut(), smemdc, sdib: None, sbits: std::ptr::null_mut(), ssize: SIZE::default(), pos: POINT::default(), size: SIZE::default(), scale: 1.0, full: true, fade: Default::default(), alpha: 255, off: POINT::default(), passage: None, over: Vec::new(), laid: Vec::new(), cast: None, caster: None, lost: false, melt: Vec::new(), whole: false, melted: false, tmp: Vec::new(), hi: Default::default() }
    }

    /// One with no window behind it: drawn in memory only.
    pub fn headless(win: Rc<MinimalSoftwareWindow>) -> Self {
        let memdc = unsafe { CreateCompatibleDC(None) };
        let smemdc = unsafe { CreateCompatibleDC(None) };
        Layered { hwnd: HWND::default(), win, memdc, dib: None, bits: std::ptr::null_mut(), smemdc, sdib: None, sbits: std::ptr::null_mut(), ssize: SIZE::default(), pos: POINT::default(), size: SIZE::default(), scale: 1.0, full: true, fade: Default::default(), alpha: 255, off: POINT::default(), passage: None, over: Vec::new(), laid: Vec::new(), cast: None, caster: None, lost: false, melt: Vec::new(), whole: false, melted: false, tmp: Vec::new(), hi: Default::default() }
    }

    /// What was drawn, row by row (nothing before it has a size).
    pub fn picture(&self) -> &[Bgra] {
        // The DIB lives as long as `self.dib`, `size` big; only `render` writes to it.
        if self.bits.is_null() { &[] } else { unsafe { std::slice::from_raw_parts(self.bits, (self.size.cx * self.size.cy) as usize) } }
    }

    /// The same as premultiplied (r, g, b, a).
    #[cfg(test)]
    pub fn pixels(&self) -> Vec<[u8; 4]> {
        self.picture().iter().map(|p| [p.r, p.g, p.b, p.a]).collect()
    }

    /// Put the window at `pos` with `size` (physical px) and DPI `scale`. A new size gets a new
    /// DIB and a full repaint; a new position only moves it.
    pub fn place(&mut self, pos: POINT, size: SIZE, scale: f32) {
        let h = self.hwnd.0 as isize;
        HOMES.with_borrow_mut(|v| {
            v.retain(|x| x.0 != h);
            v.push((h, POINT { x: pos.x + self.off.x, y: pos.y + self.off.y }));
        });
        if scale != self.scale {
            self.scale = scale;
            self.win.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: scale });
            self.full = true;
            crate::widgets::diaglog("place: scale change");
        }
        if size != self.size || self.dib.is_none() {
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: size.cx, biHeight: -size.cy, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            let dib = unsafe { CreateDIBSection(Some(self.memdc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0).unwrap() };
            unsafe { SelectObject(self.memdc, HGDIOBJ(dib.0)) };
            if let Some(old) = self.dib.replace(dib) {
                unsafe { _ = DeleteObject(HGDIOBJ(old.0)) };
            }
            (self.bits, self.size, self.caster) = (bits as *mut Bgra, size, None);
            crate::widgets::diaglog(&format!("place: realloc {}x{}", size.cx, size.cy));
            self.laid.clear();
            self.win.set_size(slint::PhysicalSize::new(size.cx as u32, size.cy as u32));
            self.full = true;
        }
        if pos != self.pos {
            self.pos = pos;
            self.full = true;
            crate::widgets::diaglog(&format!("place: pos {} {}", pos.x, pos.y));
        }
        self.win.request_redraw();
    }

    /// Render what changed and push it to the screen. True if something was drawn.
    pub fn render(&mut self) -> bool {
        self.pass();
        let drawn = self.draw();
        if drawn {
            register_alpha(self.hwnd.0 as isize, self.bits, self.size);
        }
        // (A big panel's first picture takes a few frames' time: its way in starts once it's up.)
        if let Some(p) = self.passage.as_mut().filter(|p| p.since.is_none() && !self.bits.is_null()) {
            p.since = Some(Instant::now());
        }
        drawn
    }

    fn draw(&mut self) -> bool {
        if self.bits.is_null() {
            return false;
        }
        // What its `changed` handlers set (a ring's value) for data that came after the clock's turn.
        i_slint_core::properties::ChangeTracker::run_change_handlers();
        let (w, h) = (self.size.cx, self.size.cy);
        // The DIB lives as long as `self.dib`; nothing else writes to it.
        let buf = unsafe { std::slice::from_raw_parts_mut(self.bits, (w * h) as usize) };
        let mut drawn = false;
        if let Some(c) = &self.cast {
            // Its own buffer for what's in it; the window's gets the shape with that on it.
            let new = self.caster.is_none();
            if new {
                self.caster = Some(cast::Caster::new(buf.len()));
                buf.fill(Bgra::background());
                self.full = true;
                self.win.request_redraw();
            }
            let Some(k) = &mut self.caster else { return false };
            let mut dirty = None;
            self.win.draw_if_needed(|r| {
                r.set_repaint_buffer_type(if new { RepaintBufferType::NewBuffer } else { RepaintBufferType::ReusedBuffer });
                let region = r.render(&mut k.under, w as usize);
                let (o, s) = (region.bounding_box_origin(), region.bounding_box_size());
                if s.width > 0 {
                    dirty = Some(RECT { left: o.x, top: o.y, right: o.x + s.width as i32, bottom: o.y + s.height as i32 });
                }
            });
            self.lost = true;
            let at = k.cast(buf, (w as usize, h as usize), c, new, dirty);
            if at.is_none() && !self.full {
                spite("render: cast produced nothing");
                return false;
            }
            self.push(at.unwrap_or_default());
            return true;
        }
        if std::mem::take(&mut self.lost) {
            self.caster = None;
            buf.fill(Bgra::background());
            self.full = true;
            self.melted = true;
            spite("render: surface lost, full redraw");
        }
        self.melt.retain(|m| m.1 >= 1.0);
        // A fresh (reallocated/moved) buffer holds nothing: Slint must repaint all of it
        // into it, not just the damage it thinks is already there (`full`).
        let again = (self.whole && !self.melt.is_empty()) || self.melted || self.full;
        if self.full {
            spite("draw: full window, new buffer");
        }
        self.melted = self.whole && !self.melt.is_empty();
        if again {
            self.win.request_redraw();
        }
        let mut at = None;
        self.win.draw_if_needed(|r| {
            for (o, under) in self.laid.drain(..).rev() {
                o.lift(buf, (w, h), &under);
            }
            r.set_repaint_buffer_type(if again { RepaintBufferType::NewBuffer } else { RepaintBufferType::ReusedBuffer });
            let region = r.render(buf, w as usize);
            for (at, px) in &self.melt {
                melt(buf, (w, h), *at, *px as i32, &mut self.tmp);
            }
            if (self.fade.1, self.fade.2) != (0.0, 0.0) {
                region.iter().for_each(|(o, s)| fade_ends(buf, w, (o.x, o.y, s.width as i32, s.height as i32), self.fade));
            }
            let (o, s) = (region.bounding_box_origin(), region.bounding_box_size());
            if self.full {
                spite(&format!("draw: region {}x{} @{},{}", s.width, s.height, o.x, o.y));
            }
            if s.width == 0 {
                if self.full {
                    spite("render: empty region on a full draw");
                } else {
                    return;
                }
            }
            at = Some(RECT { left: o.x, top: o.y, right: o.x + s.width as i32, bottom: o.y + s.height as i32 });
        });
        if let Some(at) = at {
            // (`laid` is empty: what Slint drew it over goes to the screen with them.)
            let at = self.over.iter().map(|o| o.rect((w, h))).fold(at, around);
            self.laid = self.over.iter().map(|o| (o.clone(), o.lay(buf, (w, h)))).collect();
            self.push(at);
            drawn = true;
        }
        self.relay() || drawn
    }

    /// These pictures over what Slint drew, from the next frame on.
    pub fn lay(&mut self, over: Vec<Over>) {
        self.over = over;
    }

    /// They changed: only they are drawn again.
    pub fn relay(&mut self) -> bool {
        if self.bits.is_null() || self.full || self.over.iter().eq(self.laid.iter().map(|l| &l.0)) {
            return false;
        }
        let size = (self.size.cx, self.size.cy);
        // The DIB lives as long as `self.dib`; nothing else writes to it.
        let buf = unsafe { std::slice::from_raw_parts_mut(self.bits, (size.0 * size.1) as usize) };
        let mut at: Option<RECT> = None;
        let mut grow = |r: RECT| at = Some(at.map_or(r, |a| around(a, r)));
        for (o, under) in self.laid.drain(..).rev() {
            o.lift(buf, size, &under);
            grow(o.rect(size));
        }
        for o in &self.over {
            grow(o.rect(size));
            self.laid.push((o.clone(), o.lay(buf, size)));
        }
        self.push(at.unwrap_or_default());
        true
    }

    /// Nothing pours any more: its second buffer goes.
    pub fn uncast(&mut self) {
        (self.cast, self.caster) = (None, None);
    }

    /// Show this much of the whole window (255: as it's drawn). Windows does it: nothing is drawn or
    /// sent again, which on one as big as the screen took longer than a fast display's frame.
    pub fn set_alpha(&mut self, a: u8) {
        if std::mem::replace(&mut self.alpha, a) != a && !self.full {
            let blend = self.blend();
            let info = UPDATELAYEREDWINDOWINFO { cbSize: size_of::<UPDATELAYEREDWINDOWINFO>() as u32, pblend: &blend, dwFlags: ULW_ALPHA, ..Default::default() };
            unsafe { _ = UpdateLayeredWindowIndirect(self.hwnd, &info) };
        }
    }

    /// Show it this far from its place, this much of it: the same way, nothing drawn again.
    pub fn shift(&mut self, off: POINT, alpha: u8) {
        if off != self.off || alpha != self.alpha {
            crate::widgets::diaglog(&format!("shift: off={} {} a={}", off.x, off.y, alpha));
        }
        if std::mem::replace(&mut self.off, off) != off && !self.hwnd.is_invalid() {
            let at = self.shown_at();
            let h = self.hwnd.0 as isize;
            HOMES.with_borrow_mut(|v| v.iter_mut().filter(|x| x.0 == h).for_each(|x| x.1 = at));
            if !self.full {
                // Both in one call: the same picture of the desktop has both.
                self.alpha = alpha;
                let blend = self.blend();
                let info = UPDATELAYEREDWINDOWINFO { cbSize: size_of::<UPDATELAYEREDWINDOWINFO>() as u32, pptDst: &at, pblend: &blend, dwFlags: ULW_ALPHA, ..Default::default() };
                if unsafe { UpdateLayeredWindowIndirect(self.hwnd, &info) }.as_bool() {
                    return;
                }
            }
            unsafe { _ = SetWindowPos(self.hwnd, None, at.x, at.y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE) };
        }
        self.set_alpha(alpha);
    }

    /// It comes, once its first picture is up: fading in as it travels `px` (logical) from the
    /// bar's `side`. One still on its way out turns round where it is. At once with Windows'
    /// animations off.
    pub fn come(&mut self, side: Position, px: f32) {
        if !crate::bar::arrange::animations() {
            return self.here();
        }
        let d = (px * self.scale).round() as i32;
        let way = match side {
            Position::Bottom => POINT { x: 0, y: d },
            Position::Top => POINT { x: 0, y: -d },
            Position::Left => POINT { x: -d, y: 0 },
            Position::Right => POINT { x: d, y: 0 },
        };
        let from = self.passage.as_ref().filter(|p| p.out).map_or((0.0, 1.0), Passage::now);
        self.passage = Some(Passage { since: None, from, out: false, way });
        self.pass();
    }

    /// It goes the way it came, the pointer through it: gone once it's no longer [`Layered::passing`].
    pub fn go(&mut self) {
        self.click_through();
        let (from, way) = self.passage.as_ref().map_or(((1.0, 0.0), POINT::default()), |p| (p.now(), p.way));
        let since = Some(Instant::now()).filter(|_| crate::bar::arrange::animations());
        self.passage = since.map(|_| Passage { since, from, out: true, way });
    }

    /// In its place, all of it.
    pub fn here(&mut self) {
        self.passage = None;
        self.shift(POINT::default(), 255);
    }

    /// Still coming or going.
    pub fn passing(&self) -> bool {
        let there = (self.alpha, self.off) == (255, POINT::default()); // (its last step may be left)
        self.passage.as_ref().is_some_and(|p| p.since.is_none_or(|t| p.at(t.elapsed().as_secs_f32()).is_some()) || !(p.out || there))
    }

    /// One step of it.
    fn pass(&mut self) {
        if let Some(p) = &self.passage {
            let ((a, w), way) = (p.now(), p.way);
            self.shift(POINT { x: (way.x as f32 * w).round() as i32, y: (way.y as f32 * w).round() as i32 }, (a * 255.0).round() as u8);
        }
    }

    /// Surface alpha at a client pixel (0 outside): the vanish probe reads the bar's own
    /// pixels to tell a blank surface from a covered window.
    pub fn alpha_at(&self, x: i32, y: i32) -> u8 {
        if self.bits.is_null() || x < 0 || y < 0 || x >= self.size.cx || y >= self.size.cy {
            return 0;
        }
        unsafe { (*self.bits.add((y * self.size.cx + x) as usize)).a }
    }

    pub fn shown_at(&self) -> POINT {
        POINT { x: self.pos.x + self.off.x, y: self.pos.y + self.off.y }
    }

    fn blend(&self) -> BLENDFUNCTION {
        BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, SourceConstantAlpha: self.alpha, AlphaFormat: AC_SRC_ALPHA as u8, ..Default::default() }
    }

    /// Windows passes the pointer through alpha-0 pixels before WM_NCHITTEST is ever asked, so the
    /// marked solids get a faint but real alpha where nothing is drawn: the faintest single bit
    /// was too little on some builds (their solids never got HTCLIENT and the bar stayed
    /// click-through), so they are stamped at [`HIT_ALPHA`], the hit-test alpha cut-off.
    fn stamp_solids(&mut self) {
        if self.bits.is_null() {
            return;
        }
        let (h, at, w, ht) = (self.hwnd.0 as isize, self.pos, self.size.cx, self.size.cy);
        SOLIDS.with_borrow(|v| {
            for (_, r) in v.iter().filter(|x| x.0 == h) {
                for y in (r.top - at.y).max(0)..(r.bottom - at.y).min(ht) {
                    for x in (r.left - at.x).max(0)..(r.right - at.x).min(w) {
                        let px = unsafe { &mut *self.bits.add((y * w + x) as usize) };
                        px.a = px.a.max(HIT_ALPHA);
                    }
                }
            }
        });
    }

    /// The buffer to the screen, changed inside `dirty` (all of it when it's new, or the window moved).
    /// The mirror of `stamp_solids`: inside a hole the surface is fully transparent, so the
    /// pointer (Windows hit-tests layered windows by alpha alone; WM_NCHITTEST is not sent)
    /// passes to whatever is behind, shadow or not.
    fn stamp_holes(&mut self) {
        if self.bits.is_null() {
            return;
        }
        let (h, at, w, ht) = (self.hwnd.0 as isize, self.pos, self.size.cx, self.size.cy);
        let zero = |r: &RECT| {
            for y in (r.top - at.y).max(0)..(r.bottom - at.y).min(ht) {
                for x in (r.left - at.x).max(0)..(r.right - at.x).min(w) {
                    let px = unsafe { &mut *self.bits.add((y * w + x) as usize) };
                    px.a = 0;
                }
            }
        };
        HOLES.with_borrow(|v| {
            for (_, r) in v.iter().filter(|x| x.0 == h) {
                zero(r);
            }
        });
        HOLE1.with_borrow(|v| {
            for (_, r) in v.iter().filter(|x| x.0 == h) {
                zero(r);
            }
        });
    }

    /// Clear pixels that are (nearly) invisible (alpha below [`HIT_ALPHA`]) to fully transparent.
    ///
    /// A layered window lets the pointer through its alpha-0 pixels itself, to any window behind
    /// it, whatever process owns it. Pixels with a little alpha (a faint shadow or glow) do reach
    /// `WM_NCHITTEST`, and `HTTRANSPARENT` there only skips to windows of the same thread: the
    /// click would be lost instead of reaching the app behind. Zeroing them keeps that space
    /// really click-through.
    fn clear_faint(&mut self) {
        if self.bits.is_null() {
            return;
        }
        let buf = unsafe { std::slice::from_raw_parts_mut(self.bits, (self.size.cx * self.size.cy) as usize) };
        for p in buf.iter_mut() {
            if p.a < HIT_ALPHA {
                *p = Bgra::background();
            }
        }
    }

    /// A second DIB the size of the picture, for stamping a copy in [`Layered::push`].
    fn scratch(&mut self) -> Option<()> {
        if self.ssize == self.size && !self.sbits.is_null() {
            return Some(());
        }
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: self.size.cx, biHeight: -self.size.cy, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let dib = unsafe { CreateDIBSection(Some(self.smemdc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0).ok()? };
        unsafe { SelectObject(self.smemdc, HGDIOBJ(dib.0)) };
        if let Some(old) = self.sdib.replace(dib) {
            unsafe { _ = DeleteObject(HGDIOBJ(old.0)) };
        }
        (self.sbits, self.ssize) = (bits as *mut Bgra, self.size);
        Some(())
    }

    /// The next picture covers the whole window again (a watchdog's remedy for a surface
    /// Slint believes is current but isn't).
    pub fn invalidate(&mut self) {
        self.full = true;
        self.win.request_redraw();
    }

    fn push(&mut self, dirty: RECT) {
        let (ccx, ccy) = (self.size.cx / 2, (self.size.cy / 2 + 7).min(self.size.cy.saturating_sub(1)));
        let pre_a = self.alpha_at(ccx, ccy);
        // Stamp a copy, never Slint's buffer: with a reused buffer Slint redraws only what
        // it thinks changed, so pixels we zeroed in place would stay zero on screen for good.
        let scratched = !self.bits.is_null() && self.size.cx > 0 && self.size.cy > 0 && self.scratch().is_some();
        let src_dc;
        if scratched {
            let n = (self.size.cx * self.size.cy) as usize;
            unsafe { std::ptr::copy_nonoverlapping(self.bits, self.sbits, n) };
            let mine = self.bits;
            self.bits = self.sbits;
            self.stamp_solids();
            self.stamp_holes();
            self.clear_faint();
            self.bits = mine;
            src_dc = self.smemdc;
        } else {
            self.stamp_solids();
            self.stamp_holes();
            self.clear_faint();
            src_dc = self.memdc;
        }
        let post_a = if scratched && !self.sbits.is_null() {
            unsafe { (*self.sbits.add((ccy * self.size.cx + ccx) as usize)).a }
        } else {
            self.alpha_at(ccx, ccy)
        };
        {
            static PREV: std::sync::Mutex<Option<(isize, u8)>> = std::sync::Mutex::new(None);
            let h = self.hwnd.0 as isize;
            let mut prev = PREV.lock().unwrap_or_else(|e| e.into_inner());
            if let Some((ph, pa)) = *prev {
                if ph == h && (pa >= HIT_ALPHA) != (post_a >= HIT_ALPHA) {
                    let srects = SOLIDS.with_borrow(|v| v.iter().filter(|x| x.0 == h).map(|x| x.1).collect::<Vec<_>>());
                    let nsol = srects.len();
                    let in_sol = srects.iter().any(|r| ccx >= r.left - self.pos.x && ccx < r.right - self.pos.x && ccy >= r.top - self.pos.y && ccy < r.bottom - self.pos.y) as u8;
                    let a3 = |x: i32| self.alpha_at(x, ccy);
                    let solstr = srects.iter().map(|r| format!("{}:{},{}-{}", r.left, r.top, r.right, r.bottom)).collect::<Vec<_>>().join(" ");
                    let nhole = HOLES.with_borrow(|v| v.iter().filter(|x| x.0 == h).count()) + HOLE1.with_borrow(|v| v.iter().filter(|x| x.0 == h).count());
                    crate::widgets::diaglog(&format!("vpush: hw={} {}->{} preA={} dirty={}x{}@{},{} full={} pos={}x{} size={}x{} cast={} whole={} melt={} off={}x{} a={} solids={} holes={} ins={} sol=[{}] a350={} a512={} a680={}", h, pa, post_a, pre_a, dirty.right - dirty.left, dirty.bottom - dirty.top, dirty.left, dirty.top, self.full as u8, self.pos.x, self.pos.y, self.size.cx, self.size.cy, self.cast.is_some() as u8, self.whole as u8, self.melt.len(), self.off.x, self.off.y, self.alpha, nsol, nhole, in_sol, solstr, a3(350), a3(512), a3(680)));
                }
            }
            *prev = Some((h, post_a));
        }
        let was_full = self.full;
        let (src, at) = (POINT::default(), self.shown_at());
        let blend = self.blend();
        let info = UPDATELAYEREDWINDOWINFO {
            cbSize: size_of::<UPDATELAYEREDWINDOWINFO>() as u32,
            pptDst: &at,
            psize: &self.size,
            hdcSrc: src_dc,
            pptSrc: &src,
            pblend: &blend,
            dwFlags: ULW_ALPHA,
            prcDirty: if self.full { std::ptr::null() } else { &dirty },
            ..Default::default()
        };
        let ok = unsafe { UpdateLayeredWindowIndirect(self.hwnd, &info) }.as_bool();
        if !ok {
            spite("push: UpdateLayeredWindowIndirect failed");
            crate::widgets::diaglog(&format!("ulwifail: hw={} dirty={}x{}@{},{} full={} dst={},{} src={},{} err={}", self.hwnd.0 as isize, dirty.right - dirty.left, dirty.bottom - dirty.top, dirty.left, dirty.top, self.full as u8, at.x, at.y, src.x, src.y, std::io::Error::last_os_error().raw_os_error().unwrap_or(-1)));
        } else if !self.full {
            static N_OK: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            if N_OK.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < 3 {
                crate::widgets::diaglog(&format!("ulwiok: hw={} dirty={}x{}@{},{} dst={},{}", self.hwnd.0 as isize, dirty.right - dirty.left, dirty.bottom - dirty.top, dirty.left, dirty.top, at.x, at.y));
            }
        }
        self.full = false;
        if !self.bits.is_null() {
            static LASTP: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let nowp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
            if nowp >= LASTP.load(std::sync::atomic::Ordering::Relaxed) + 1 {
                LASTP.store(nowp, std::sync::atomic::Ordering::Relaxed);
                let pb = if scratched { self.sbits } else { self.bits };
                let mut op = 0u32;
                let mut i = 0usize;
                while i < (self.size.cx.max(0) * self.size.cy.max(0)) as usize {
                    if unsafe { (*pb.add(i)).a } >= 128 {
                        op += 1;
                    }
                    i += 7;
                }
                let dst = self.shown_at();
                crate::widgets::diaglog(&format!("push: hw={} {}x{} full={} dirty={}x{} dst={},{} ok={} err={} opaque={op}", self.hwnd.0 as isize, self.size.cx, self.size.cy, was_full as u8, dirty.right - dirty.left, dirty.bottom - dirty.top, dst.x, dst.y, ok as u8, if ok { 0 } else { std::io::Error::last_os_error().raw_os_error().unwrap_or(-1) }));
            }
        }
    }

    pub fn show(&self, on: bool) {
        unsafe { _ = ShowWindow(self.hwnd, if on { SW_SHOWNOACTIVATE } else { SW_HIDE }) };
        if on {
            self.raise();
        }
    }

    /// Back to the top of the topmost band. Windows sometimes leaves a normal window above it
    /// (seen after an app left fullscreen): it then covers whatever the dock draws above its bar.
    pub fn raise(&self) {
        unsafe { _ = SetWindowPos(self.hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) };
    }

    /// In the topmost band (above every window) or with the other windows: a widget panel floating
    /// on the desktop, pinned or not. Either way it comes to the top of its band.
    pub fn set_topmost(&self, on: bool) {
        let after = if on { HWND_TOPMOST } else { HWND_NOTOPMOST };
        unsafe { _ = SetWindowPos(self.hwnd, Some(after), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) };
        if !on {
            self.to_front();
        }
    }

    /// Above the other windows of its band, without taking the focus (it never activates: a click
    /// on it doesn't bring it forward by itself).
    pub fn to_front(&self) {
        unsafe { _ = SetWindowPos(self.hwnd, Some(HWND_TOP), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) };
    }

    /* ---- focus (menus and Start take it) ---- */

    /// Make this window the active one (the context menu: keyboard, and `Msg::Deactivate` when
    /// the user goes elsewhere).
    pub fn take_focus(&self) {
        use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
        if self.hwnd.is_invalid() {
            return; // a test's
        }
        unsafe {
            let ex = GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE);
            SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, ex & !(WS_EX_NOACTIVATE.0 as isize));
            // Windows only gives the front to the program that had the last input, and a Win key taken by
            // the hook counts as nobody's: an input of ours that does nothing makes it this one.
            use windows::Win32::UI::Input::KeyboardAndMouse::{INPUT, INPUT_MOUSE, SendInput, SetFocus};
            SendInput(&[INPUT { r#type: INPUT_MOUSE, ..Default::default() }], size_of::<INPUT>() as i32);
            SwitchToThisWindow(self.hwnd, true);
            // Windows may still keep the app in front (its foreground lock): sharing that app's
            // input state for a moment lets this window take it, so the keys come here.
            let fg = GetForegroundWindow();
            if fg != self.hwnd && !fg.is_invalid() {
                let (them, me) = (GetWindowThreadProcessId(fg, None), GetCurrentThreadId());
                if them != me && AttachThreadInput(me, them, true).as_bool() {
                    _ = SetForegroundWindow(self.hwnd);
                    _ = AttachThreadInput(me, them, false);
                }
            }
            // In front with the keys going nowhere is no use either.
            if GetForegroundWindow() == self.hwnd {
                _ = SetFocus(Some(self.hwnd));
            }
        }
    }

    /// The keys come here.
    pub fn focused(&self) -> bool {
        use windows::Win32::UI::Input::KeyboardAndMouse::GetFocus;
        self.hwnd.is_invalid() || unsafe { GetForegroundWindow() == self.hwnd && GetFocus() == self.hwnd }
    }

    /// All of it lets the pointer through, opaque pixels too (the peek overlay).
    pub fn click_through(&self) {
        unsafe {
            let ex = GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE);
            SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, ex | WS_EX_TRANSPARENT.0 as isize);
        }
    }

    /// Takes the pointer again after [`Layered::click_through`] (a kept window shown again).
    pub fn solid(&self) {
        unsafe {
            let ex = GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE);
            SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, ex & !(WS_EX_TRANSPARENT.0 as isize));
        }
    }

    /// Leave the pointer inside each of `rects` (screen px) to the window behind this one.
    pub fn holes(&self, rects: &[RECT]) {
        let h = self.hwnd.0 as isize;
        HOLES.with_borrow_mut(|v| {
            v.retain(|x| x.0 != h);
            v.extend(rects.iter().filter(|r| r.right > r.left && r.bottom > r.top).map(|&r| (h, r)));
        });
    }

    /// Leave the pointer inside `r` (screen px) to Z LAG Dock's window behind this one; None: nowhere.
    pub fn hole(&self, r: Option<RECT>) {
        let h = self.hwnd.0 as isize;
        HOLE1.with_borrow_mut(|v| {
            v.retain(|x| x.0 != h);
            v.extend(r.map(|r| (h, r)));
        });
    }

    /// Keep the pointer for each of `rects` (screen px) even where this window draws nothing.
    /// Only the rects given: everywhere else stays transparent to the pointer.
    pub fn solid_rects(&mut self, rects: &[RECT]) {
        let h = self.hwnd.0 as isize;
        let new: Vec<(isize, RECT)> = rects.iter().filter(|r| r.right > r.left && r.bottom > r.top).map(|&r| (h, r)).collect();
        let changed = SOLIDS.with_borrow_mut(|v| {
            let same = v.iter().filter(|x| x.0 == h).eq(new.iter());
            if !same {
                v.retain(|x| x.0 != h);
                v.extend(new);
            }
            !same
        });
        if changed && !self.bits.is_null() && !self.full {
            self.push(RECT { left: 0, top: 0, right: self.size.cx, bottom: self.size.cy });
        }
    }

    /// Hear drags over this window (`Msg::DragOver` / `DragLeave`) and, with `pin`, take dropped
    /// files (`Dropped`: the dock's bar pins them; the previews only follow the drag). Needs
    /// `OleInitialize` on this thread (main.rs).
    pub fn accept_files(&self, pin: bool) {
        use zlagdock_core::shell::dragdrop::{Drag, accept};
        let h = self.hwnd;
        let client = move |x: i32, y: i32| {
            let mut p = POINT { x, y };
            unsafe { _ = ScreenToClient(h, &mut p) };
            (p.x, p.y)
        };
        accept(h, pin, move |d| match d {
            Drag::Over(x, y) => {
                let (x, y) = client(x, y);
                push(h, Msg::DragOver(x, y));
            }
            Drag::Leave => push(h, Msg::DragLeave),
            Drag::Drop(x, y, files) => {
                let (x, y) = client(x, y);
                DROPPED.set(files);
                push(h, Msg::Dropped(x, y));
            }
        });
    }

    /// Show it just below `above` in the z-order. When a normal window is over `above` (see
    /// [`Layered::raise`]) that one comes up first: this one would open behind the apps with it.
    pub fn show_under(&self, above: HWND) {
        unbury(above);
        unsafe { _ = SetWindowPos(self.hwnd, Some(above), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW) };
    }
}

/// The box around both.
fn around(a: RECT, b: RECT) -> RECT {
    RECT { left: a.left.min(b.left), top: a.top.min(b.top), right: a.right.max(b.right), bottom: a.bottom.max(b.bottom) }
}

/// Bring `h`, a topmost window, back over the normal ones when one is over it.
pub fn unbury(h: HWND) {
    if buried(h) {
        unsafe { _ = SetWindowPos(h, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) };
    }
}

/// A normal window is over `h`, a topmost one.
fn buried(h: HWND) -> bool {
    let over = |h: HWND| unsafe { GetWindow(h, GW_HWNDPREV) }.ok();
    // (The order may change on the way: never round and round.)
    std::iter::successors(over(h), |&h| over(h)).take(1000).any(|h| unsafe { IsWindowVisible(h).as_bool() && GetWindowLongPtrW(h, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 == 0 })
}

/// A line at the screen's edge that hears the pointer, and a file dragged there, while the bar is
/// away. As good as invisible (1/255), not wholly: Windows passes the pointer through what is.
/// Its messages only wake the loop, which looks where the pointer is.
pub struct EdgeLine(HWND);

impl EdgeLine {
    pub fn new(r: RECT) -> Self {
        unsafe {
            let inst = module();
            let ex = WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
            let h = CreateWindowExW(ex, w!("Z LAG Dock-layered"), w!("Z LAG Dock"), WS_POPUP, r.left, r.top, r.right - r.left, r.bottom - r.top, None, None, Some(inst.into()), None).unwrap_or_default();
            _ = SetLayeredWindowAttributes(h, Default::default(), 1, LWA_ALPHA);
            zlagdock_core::shell::dragdrop::accept(h, false, move |_| push(h, Msg::Leave));
            _ = ShowWindow(h, SW_SHOWNOACTIVATE);
            EdgeLine(h)
        }
    }
}

impl Drop for EdgeLine {
    fn drop(&mut self) {
        HOVERED.with_borrow_mut(|v| v.retain(|&x| x != self.0.0 as isize));
        zlagdock_core::shell::dragdrop::refuse(self.0);
        unsafe { _ = DestroyWindow(self.0) };
    }
}

/// `Layered::fade` on box `(x, y, w, h)` of `buf`, just drawn, `width` px a row.
/// Temporary: throttled diag (the visual test reads the tail; remove with the other diag logging).
pub(crate) fn spite(tag: &str) {
    static LAST_R: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    static LAST_N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let last = if tag.starts_with("nchittest") { &LAST_N } else { &LAST_R };
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    if now >= last.load(std::sync::atomic::Ordering::Relaxed) + 3 {
        last.store(now, std::sync::atomic::Ordering::Relaxed);
        crate::widgets::diaglog(tag);
    }
}

fn fade_ends(buf: &mut [Bgra], width: i32, (x, y, w, h): (i32, i32, i32, i32), (px, left, right): (f32, f32, f32)) {
    let keep = |far: i32, by: f32| 1.0 - by * (1.0 - far as f32 / px).max(0.0);
    let high = buf.len() as i32 / width;
    let tall = high > width;
    let (long, along, across) = if tall { (high, y..y + h, x..x + w) } else { (width, x..x + w, y..y + h) };
    for a in along {
        let m = keep(a, left) * keep(long - 1 - a, right);
        if m < 1.0 {
            for p in across.clone().map(|c| (if tall { a * width + c } else { c * width + a }) as usize) {
                let c = &mut buf[p];
                [c.b, c.g, c.r, c.a] = [c.b, c.g, c.r, c.a].map(|v| (v as f32 * m) as u8);
            }
        }
    }
}

/// Box `at` of `buf` (`w` x `h`) blurred over `r` px each way, keeping its outline (its alpha): two
/// running sums, so it costs the same whatever `r`. `tmp`: kept from one frame to the next.
fn melt(buf: &mut [Bgra], (w, h): (i32, i32), at: RECT, r: i32, tmp: &mut Vec<Bgra>) {
    let (x0, y0) = (at.left.max(0) as usize, at.top.max(0) as usize);
    let (x1, y1) = (at.right.min(w).max(0) as usize, at.bottom.min(h).max(0) as usize);
    if x1 <= x0 || y1 <= y0 || r < 1 {
        return;
    }
    let (w, bw, bh, r) = (w as usize, x1 - x0, y1 - y0, r as usize);
    let c = |p: Bgra| [p.b as u32, p.g as u32, p.r as u32, p.a as u32];
    let mul = (1u32 << 16) / (2 * r + 1) as u32;
    let mean = |s: [u32; 4]| {
        let v = s.map(|v| ((v * mul + (1 << 15)) >> 16) as u8);
        Bgra { b: v[0], g: v[1], r: v[2], a: v[3] }
    };
    tmp.clear();
    tmp.resize(bw * bh, Bgra::background());
    for y in 0..bh {
        let row = &buf[(y0 + y) * w + x0..][..bw];
        let mut s = [0u32; 4];
        for i in 0..=2 * r {
            let p = c(row[i.saturating_sub(r).min(bw - 1)]);
            (0..4).for_each(|k| s[k] += p[k]);
        }
        for (x, out) in tmp[y * bw..][..bw].iter_mut().enumerate() {
            *out = mean(s);
            let (add, sub) = (c(row[(x + r + 1).min(bw - 1)]), c(row[x.saturating_sub(r)]));
            (0..4).for_each(|k| s[k] = s[k] + add[k] - sub[k]);
        }
    }
    let line = |y: usize| &tmp[y * bw..][..bw];
    let mut sums = vec![[0u32; 4]; bw];
    for i in 0..=2 * r {
        for (s, p) in sums.iter_mut().zip(line(i.saturating_sub(r).min(bh - 1))) {
            let p = c(*p);
            (0..4).for_each(|k| s[k] += p[k]);
        }
    }
    for y in 0..bh {
        let (add, sub) = (line((y + r + 1).min(bh - 1)), line(y.saturating_sub(r)));
        for (x, out) in buf[(y0 + y) * w + x0..][..bw].iter_mut().enumerate() {
            let (v, a) = (mean(sums[x]), out.a);
            *out = if v.a == a || v.a == 0 {
                Bgra { a, ..v }
            } else {
                let f = |c: u8| (c as u32 * a as u32 / v.a as u32).min(a as u32) as u8;
                Bgra { b: f(v.b), g: f(v.g), r: f(v.r), a }
            };
            let (p, m) = (c(add[x]), c(sub[x]));
            (0..4).for_each(|k| sums[x][k] = sums[x][k] + p[k] - m[k]);
        }
    }
}

#[test]
fn melting_blurs_inside_the_outline() {
    let px = |v: u8, a: u8| Bgra { b: v, g: v, r: v, a };
    // A white dot on opaque black, a see-through column at the left.
    let mut buf: Vec<Bgra> = (0..81).map(|i| if i % 9 == 0 { px(0, 0) } else { px(if i == 40 { 255 } else { 0 }, 255) }).collect();
    melt(&mut buf, (9, 9), RECT { left: 0, top: 0, right: 9, bottom: 9 }, 1, &mut Vec::new());
    assert!(buf[40].r > 20 && buf[40].r < 40 && buf[30].r == buf[50].r && buf[30].r > 20 && buf[42].r == 0);
    assert!((0..81).all(|i| buf[i].a == if i % 9 == 0 { 0 } else { 255 }));
    // Past the window's edges, only what's in it.
    melt(&mut buf, (9, 9), RECT { left: -5, top: 6, right: 40, bottom: 90 }, 3, &mut Vec::new());
}

impl Drop for Layered {
    fn drop(&mut self) {
        let h = self.hwnd.0 as isize;
        HOMES.with_borrow_mut(|v| v.retain(|x| x.0 != h));
        HOVERED.with_borrow_mut(|v| v.retain(|&x| x != h));
        self.hole(None);
        zlagdock_core::shell::dragdrop::refuse(self.hwnd);
        unsafe {
            _ = DestroyWindow(self.hwnd);
            _ = DeleteDC(self.memdc);
            if let Some(d) = self.dib {
                _ = DeleteObject(HGDIOBJ(d.0));
            }
        }
    }
}

/* ---------------- framed windows ---------------- */

/// Window class of Settings' window: a second `--settings` finds it by this.
pub const FRAMED_CLASS: PCWSTR = w!("Z LAG Dock-settings");

/// What a framed window draws into, shared with its window procedure: it redraws while the user
/// drags its edge (Windows runs its own loop then, not ours) and repaints what was covered.
struct Surface {
    win: Rc<MinimalSoftwareWindow>,
    memdc: HDC,
    dib: Option<HBITMAP>,
    bits: *mut Bgra,
    size: SIZE,
}

impl Surface {
    /// A new client size (physical px): a new DIB, all of it drawn again.
    fn resize(&mut self, size: SIZE) {
        if size.cx <= 0 || size.cy <= 0 || (size == self.size && self.dib.is_some()) {
            return;
        }
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: size.cx, biHeight: -size.cy, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let Ok(dib) = (unsafe { CreateDIBSection(Some(self.memdc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0) }) else { return };
        unsafe { SelectObject(self.memdc, HGDIOBJ(dib.0)) };
        if let Some(old) = self.dib.replace(dib) {
            unsafe { _ = DeleteObject(HGDIOBJ(old.0)) };
        }
        (self.bits, self.size) = (bits as *mut Bgra, size);
        self.win.set_size(slint::PhysicalSize::new(size.cx as u32, size.cy as u32));
        self.win.request_redraw();
    }

    /// Render what changed into the DIB and copy that part onto window `h`. True if something was drawn.
    fn draw(&mut self, h: HWND) -> bool {
        if self.bits.is_null() {
            return false;
        }
        let w = self.size.cx;
        // The DIB lives as long as `self.dib`; nothing else writes to it.
        let buf = unsafe { std::slice::from_raw_parts_mut(self.bits, (w * self.size.cy) as usize) };
        let memdc = self.memdc;
        let mut drawn = false;
        self.win.draw_if_needed(|r| {
            let region = r.render(buf, w as usize);
            let (o, s) = (region.bounding_box_origin(), region.bounding_box_size());
            if s.width == 0 || s.height == 0 {
                return;
            }
            unsafe {
                let dc = GetDC(Some(h));
                _ = BitBlt(dc, o.x, o.y, s.width as i32, s.height as i32, Some(memdc), o.x, o.y, SRCCOPY);
                ReleaseDC(Some(h), dc);
            }
            drawn = true;
        });
        drawn
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            _ = DeleteDC(self.memdc);
            if let Some(d) = self.dib {
                _ = DeleteObject(HGDIOBJ(d.0));
            }
        }
    }
}

thread_local! {
    /// The framed windows' surfaces, by window.
    static SURFACES: RefCell<Vec<(isize, Rc<RefCell<Surface>>)>> = const { RefCell::new(Vec::new()) };
    /// Its smallest client size (logical px).
    static MIN_SIZE: std::cell::Cell<(f32, f32)> = const { std::cell::Cell::new((0.0, 0.0)) };
    /// The close button, Alt+F4 or the taskbar's "Close window" was used.
    static CLOSING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Texts other processes sent it (`WM_COPYDATA`: a second `--settings` passing its page on).
    static SENT: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

fn surface(h: HWND) -> Option<Rc<RefCell<Surface>>> {
    SURFACES.with_borrow(|v| v.iter().find(|x| x.0 == h.0 as isize).map(|x| x.1.clone()))
}

/// A framed window was asked to close since the last call.
pub fn take_close() -> bool {
    CLOSING.take()
}

/// What other processes sent a framed window since the last call.
pub fn take_sent() -> Vec<String> {
    SENT.take()
}

/// The Settings window (one per process, the single instance's), as the owner of the dialogs it
/// opens from other threads: 0 when there's none.
pub fn framed_hwnd() -> isize {
    unsafe { FindWindowW(FRAMED_CLASS, None) }.map_or(0, |h| h.0 as isize)
}

/// Send `text` to the framed window of another process (its `take_sent`). False: none is open.
pub fn send_to_framed(text: &str) -> bool {
    let Ok(h) = (unsafe { FindWindowW(FRAMED_CLASS, None) }) else { return false };
    let bytes: Vec<u16> = text.encode_utf16().collect();
    let cds = COPYDATASTRUCT { dwData: 1, cbData: (bytes.len() * 2) as u32, lpData: bytes.as_ptr() as *mut _ };
    unsafe { SendMessageW(h, WM_COPYDATA, None, Some(LPARAM(&cds as *const _ as isize))) };
    // We usually got the last input (a click on the bar): bring it up.
    unsafe {
        if IsIconic(h).as_bool() {
            _ = ShowWindow(h, SW_RESTORE);
        }
        SwitchToThisWindow(h, true);
    }
    true
}

unsafe extern "system" fn framed_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if input(h, msg, wp, lp) {
        return unsafe { DefWindowProcW(h, msg, wp, lp) };
    }
    match msg {
        // Live while the edge is dragged: lay out and draw at once (our loop waits meanwhile).
        WM_SIZE if wp.0 as u32 != SIZE_MINIMIZED => {
            if let Some(s) = surface(h) {
                let size = SIZE { cx: (lp.0 & 0xffff) as i32, cy: ((lp.0 >> 16) & 0xffff) as i32 };
                s.borrow_mut().resize(size);
                slint::platform::update_timers_and_animations();
                s.borrow_mut().draw(h);
            }
            return LRESULT(0);
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            unsafe {
                let dc = BeginPaint(h, &mut ps);
                if let Some(s) = surface(h) {
                    let s = s.borrow();
                    let r = ps.rcPaint;
                    _ = BitBlt(dc, r.left, r.top, r.right - r.left, r.bottom - r.top, Some(s.memdc), r.left, r.top, SRCCOPY);
                }
                _ = EndPaint(h, &ps);
            }
            return LRESULT(0);
        }
        // Everything is drawn by Slint: no background flash before it.
        WM_ERASEBKGND => return LRESULT(1),
        // Moved to a monitor of another scale: Windows' suggested rect, the content at that scale.
        WM_DPICHANGED => {
            let k = ((wp.0 >> 16) & 0xffff) as f32 / 96.0;
            if let Some(s) = surface(h) {
                let win = s.borrow().win.clone();
                win.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: k });
            }
            let r = unsafe { *(lp.0 as *const RECT) };
            unsafe { _ = SetWindowPos(h, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE) };
            return LRESULT(0);
        }
        // Not smaller than its content allows (logical px at its monitor's scale, plus the frame).
        WM_GETMINMAXINFO => {
            let (mw, mh) = MIN_SIZE.get();
            if mw > 0.0 {
                let dpi = unsafe { windows::Win32::UI::HiDpi::GetDpiForWindow(h) }.max(96);
                let k = dpi as f32 / 96.0;
                let mut r = RECT { left: 0, top: 0, right: (mw * k) as i32, bottom: (mh * k) as i32 };
                unsafe { _ = windows::Win32::UI::HiDpi::AdjustWindowRectExForDpi(&mut r, WS_OVERLAPPEDWINDOW, false.into(), WINDOW_EX_STYLE(0), dpi) };
                let mmi = unsafe { &mut *(lp.0 as *mut MINMAXINFO) };
                mmi.ptMinTrackSize = POINT { x: r.right - r.left, y: r.bottom - r.top };
            }
            return LRESULT(0);
        }
        WM_ACTIVATE => {
            let on = wp.0 & 0xffff != WA_INACTIVE as usize;
            if let Some(s) = surface(h) {
                let win = s.borrow().win.clone();
                win.dispatch_event(WindowEvent::WindowActiveChanged(on));
            }
            if !on {
                push(h, Msg::Deactivate);
            }
        }
        WM_COPYDATA => {
            let cds = unsafe { &*(lp.0 as *const COPYDATASTRUCT) };
            if cds.dwData == 1 && !cds.lpData.is_null() {
                let units = unsafe { std::slice::from_raw_parts(cds.lpData as *const u16, cds.cbData as usize / 2) };
                SENT.with_borrow_mut(|v| v.push(String::from_utf16_lossy(units)));
                wake();
            }
            return LRESULT(1);
        }
        WM_CREATE => zlagdock_core::shell::apps::mark_own(h.0 as isize),
        WM_DESTROY => zlagdock_core::shell::apps::unmark_own(h.0 as isize),
        // The app decides (pending saves first): `take_close`.
        WM_CLOSE => {
            CLOSING.set(true);
            return LRESULT(0);
        }
        WM_DISPLAYCHANGE => push(h, Msg::Displays),
        WM_SETTINGCHANGE => push(h, Msg::Displays), // the animation switch, the accent...
        _ => {}
    }
    unsafe { DefWindowProcW(h, msg, wp, lp) }
}

/// A normal top-level window showing one Slint component: frame, dark caption, resizable, snaps,
/// follows its monitor's scale. It's opaque (the component paints its whole background).
pub struct Framed {
    pub hwnd: HWND,
    pub win: Rc<MinimalSoftwareWindow>,
    surface: Rc<RefCell<Surface>>,
    hi: std::cell::Cell<u16>,
}

impl Framed {
    /// Titled `title`, `w`×`h` logical px (cut to the work area), at least `min`, centred on the
    /// monitor under the pointer. Hidden until [`Framed::show`].
    pub fn new(win: Rc<MinimalSoftwareWindow>, title: &str, (w, h): (f32, f32), min: (f32, f32)) -> Self {
        use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForMonitor, MDT_EFFECTIVE_DPI};
        MIN_SIZE.set(min);
        let hwnd = unsafe {
            let inst = module();
            let mut p = POINT::default();
            _ = GetCursorPos(&mut p);
            let mon = MonitorFromPoint(p, MONITOR_DEFAULTTOPRIMARY);
            let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            _ = GetMonitorInfoW(mon, &mut mi);
            let (mut dx, mut dy) = (96, 96);
            _ = GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
            let k = dx.max(96) as f32 / 96.0;
            let wa = mi.rcWork;
            let mut r = RECT { left: 0, top: 0, right: (w * k) as i32, bottom: (h * k) as i32 };
            _ = AdjustWindowRectExForDpi(&mut r, WS_OVERLAPPEDWINDOW, false.into(), WINDOW_EX_STYLE(0), dx.max(96));
            let ow = (r.right - r.left).min(wa.right - wa.left);
            let oh = (r.bottom - r.top).min(wa.bottom - wa.top);
            let x = wa.left + (wa.right - wa.left - ow) / 2;
            let y = wa.top + (wa.bottom - wa.top - oh) / 2;
            let title = windows::core::HSTRING::from(title);
            CreateWindowExW(WINDOW_EX_STYLE(0), FRAMED_CLASS, &title, WS_OVERLAPPEDWINDOW, x, y, ow, oh, None, None, Some(inst.into()), None).unwrap()
        };
        // Windows' dark caption, coloured as the page around it (Kit.bg #1c1d22, COLORREF BGR).
        unsafe {
            use windows::Win32::Graphics::Dwm::{DWMWINDOWATTRIBUTE, DwmSetWindowAttribute};
            let dark: i32 = 1;
            _ = DwmSetWindowAttribute(hwnd, DWMWINDOWATTRIBUTE(20), &dark as *const i32 as *const _, 4);
            let caption: u32 = 0x00221d1c;
            _ = DwmSetWindowAttribute(hwnd, DWMWINDOWATTRIBUTE(35), &caption as *const u32 as *const _, 4);
        }
        let memdc = unsafe { CreateCompatibleDC(None) };
        let surface = Rc::new(RefCell::new(Surface { win: win.clone(), memdc, dib: None, bits: std::ptr::null_mut(), size: SIZE::default() }));
        SURFACES.with_borrow_mut(|v| v.push((hwnd.0 as isize, surface.clone())));
        let k = unsafe { windows::Win32::UI::HiDpi::GetDpiForWindow(hwnd) }.max(96) as f32 / 96.0;
        win.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: k });
        let mut rc = RECT::default();
        unsafe { _ = GetClientRect(hwnd, &mut rc) };
        surface.borrow_mut().resize(SIZE { cx: rc.right, cy: rc.bottom });
        Framed { hwnd, win, surface, hi: Default::default() }
    }

    /// Draw the first frame, then show it in front, active.
    pub fn show(&self) {
        self.render();
        unsafe {
            _ = ShowWindow(self.hwnd, SW_SHOWNORMAL);
            SwitchToThisWindow(self.hwnd, true);
        }
    }

    /// Render what changed and copy it to the screen. True if something was drawn.
    pub fn render(&self) -> bool {
        self.surface.borrow_mut().draw(self.hwnd)
    }

    /// Its monitor's scale (physical px per logical).
    pub fn scale(&self) -> f32 {
        unsafe { windows::Win32::UI::HiDpi::GetDpiForWindow(self.hwnd) }.max(96) as f32 / 96.0
    }

    /// The pointer on it, to Slint.
    pub fn forward(&self, m: Msg) {
        forward(&self.win, m, self.scale());
    }

    /// A key to Slint's focused element.
    pub fn key(&self, vk: u32, down: bool) {
        refocus(&self.win);
        key(&self.win, vk, down);
    }

    /// A `Msg::Char` to the focused text field.
    pub fn char_unit(&self, u: u32) {
        char_unit(&self.win, &self.hi, u);
    }
}

impl Drop for Framed {
    fn drop(&mut self) {
        let h = self.hwnd.0 as isize;
        SURFACES.with_borrow_mut(|v| v.retain(|x| x.0 != h));
        HOVERED.with_borrow_mut(|v| v.retain(|&x| x != h));
        unsafe { _ = DestroyWindow(self.hwnd) };
    }
}

/* ---------------- sleeping ---------------- */

pub struct Sleeper(HANDLE);

impl Sleeper {
    pub fn new() -> Self {
        Sleeper(unsafe { CreateWaitableTimerExW(None, None, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS.0).unwrap() })
    }
    /// Until a message arrives or `wait` passes (None: no timeout, zero wakeups).
    pub fn sleep(&self, wait: Option<Duration>) {
        unsafe {
            match wait {
                Some(d) => {
                    let due = -(d.as_nanos() as i64 / 100).max(1); // relative, 100 ns units
                    _ = SetWaitableTimer(self.0, &due, 0, None, None, false);
                    MsgWaitForMultipleObjectsEx(Some(&[self.0]), INFINITE, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
                }
                None => {
                    MsgWaitForMultipleObjectsEx(None, INFINITE, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
                }
            }
        }
    }
}

#[test]
fn what_is_laid_over_lifts_off_clean() {
    use slint::Rgba8Pixel;
    let was: Vec<Bgra> = (0..48).map(|i| Bgra { b: i, g: i, r: i, a: 200 }).collect();
    let mut buf = was.clone();
    let same = |a: &[Bgra], b: &[Bgra]| a.iter().zip(b).all(|(a, b)| (a.b, a.g, a.r, a.a) == (b.b, b.g, b.r, b.a));
    // 4 x 4 of it, half of it past the window's right end.
    let mut img = slint::SharedPixelBuffer::<Rgba8Pixel>::new(4, 4);
    img.make_mut_slice().fill(Rgba8Pixel { r: 9, g: 9, b: 9, a: 255 });
    let o = Over { at: (6, 1), img, tint: Some([255, 0, 0]), opacity: 1.0 };
    let under = o.lay(&mut buf, (8, 6));
    assert_eq!((under.len(), buf[14].r, buf[14].g, buf[14].a, buf[13].r), (8, 255, 0, 255, 13));
    o.lift(&mut buf, (8, 6), &under);
    assert!(same(&buf, &was));
    // Wholly outside: nothing.
    assert!(Over { at: (90, -9), ..o }.lay(&mut buf, (8, 6)).is_empty() && same(&buf, &was));
}

#[cfg(test)]
mod passage_tests {
    use super::Passage;

    #[test]
    fn it_comes_fast_lands_softly_and_turns_round_where_it_is() {
        let p = |from, out| Passage { since: None, from, out, way: Default::default() };
        let come = p((0.0, 1.0), false);
        let steps: Vec<_> = (0..200).map_while(|i| come.at(i as f32 / 240.0)).collect();
        assert_eq!(steps[0], (0.0, 1.0));
        assert!(steps.windows(2).all(|w| w[1].0 >= w[0].0 && w[1].1 < w[0].1));
        // The last step before it's there is no jump; the first is the longest.
        let last = steps[steps.len() - 1];
        assert!(last.0 == 1.0 && last.1 < 0.001, "{last:?}");
        assert!(steps[0].1 - steps[1].1 > steps[5].1 - steps[6].1);
        // Closed halfway: it goes from there, all of it by the end.
        let half = come.at(0.05).unwrap();
        let go = p(half, true);
        assert_eq!(go.at(0.0), Some(half));
        let end = go.at(Passage::OUT * 0.999).unwrap();
        assert!(end.0 < 0.01 && end.1 > 0.99 && go.at(Passage::OUT).is_none());
    }
}
