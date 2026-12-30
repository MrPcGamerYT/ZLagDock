//! System tray icons without Explorer's taskbar.
//!
//! `Shell_NotifyIcon` finds the tray with `FindWindow("Shell_TrayWnd")` and sends it a
//! WM_COPYDATA. We register a topmost window of that class so apps talk to us first, keep our
//! own copy of their icons, and forward every message to Explorer's real tray so it stays in
//! sync (and nothing is lost if Z LAG Dock quits or crashes).

use crate::shell::apps::bitmap_bgra;
use crate::shell::taskbar::explorer_tray;
use std::sync::atomic::{AtomicIsize, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{DeleteObject, GetMonitorInfoW, HGDIOBJ, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::WindowsAndMessaging::{
    ChangeWindowMessageFilterEx, DispatchMessageW, GetMessageW, KillTimer, MSG, MSGFLT_ALLOW, PostQuitMessage, SetTimer,
    TranslateMessage, WM_TIMER,
    AllowSetForegroundWindow, CreateWindowExW, GetShellWindow, FindWindowW, GetForegroundWindow, IsWindowVisible,
    SetForegroundWindow, GetWindowLongPtrW, GWL_EXSTYLE, DefWindowProcW, DestroyWindow, GetCursorPos,
    GetIconInfo, GetWindowThreadProcessId, HICON, HWND_BOTTOM, HWND_BROADCAST, HWND_NOTOPMOST, HWND_TOPMOST, ICONINFO,
    IsWindow, PostMessageW, RegisterClassExW, RegisterWindowMessageW, SMTO_ABORTIFHUNG,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, WS_CHILD, WS_VISIBLE, SendMessageTimeoutW, SetWindowPos,
    WM_CONTEXTMENU, WM_COPYDATA, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_RBUTTONDOWN,
    InSendMessage, WM_COMMAND, WM_MBUTTONDOWN, WM_MBUTTONUP, WM_MOUSEMOVE, WM_RBUTTONUP, WM_USER, WNDCLASSEXW, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP, EVENT_OBJECT_REORDER, WINEVENT_OUTOFCONTEXT, HWND_MESSAGE, SetParent,
};
use windows::core::{GUID, PCWSTR, w};

// Shell_NotifyIcon wire format. Handles are 32-bit here even on 64-bit Windows.
const NIM_ADD: u32 = 0;
const NIM_MODIFY: u32 = 1;
const NIM_DELETE: u32 = 2;
const NIM_SETVERSION: u32 = 4;
const NIF_MESSAGE: u32 = 0x1;
const NIF_ICON: u32 = 0x2;
const NIF_TIP: u32 = 0x4;
const NIF_STATE: u32 = 0x8;
const NIF_GUID: u32 = 0x20;
const NIF_SHOWTIP: u32 = 0x80;
const NIS_HIDDEN: u32 = 0x1;
const NIN_SELECT: u32 = WM_USER;
const NIN_POPUPOPEN: u32 = WM_USER + 6;
const NIN_POPUPCLOSE: u32 = WM_USER + 7;

#[repr(C)]
#[derive(Clone, Copy)]
struct NotifyIconData32 {
    cb_size: u32,
    hwnd: u32,
    uid: u32,
    flags: u32,
    callback: u32,
    hicon: u32,
    tip: [u16; 128],
    state: u32,
    state_mask: u32,
    info: [u16; 256],
    version: u32,
    info_title: [u16; 64],
    info_flags: u32,
    guid: GUID,
    balloon_icon: u32,
}

/// What `Shell_NotifyIconGetRect` sends (WM_COPYDATA, dwData 3): which icon, and what it wants
/// back as the result's low / high words: 1 its top left, 2 its width and height. shell32 asks 2
/// first (0 = no such icon) and adds it to 1 for the rect's right / bottom (seen in its code).
#[repr(C)]
#[derive(Clone, Copy)]
struct IconIdentifier {
    magic: u32,
    message: u32,
    cb_size: u32,
    padding: u32,
    hwnd: u32,
    uid: u32,
    guid: GUID,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct ShellTrayData {
    signature: i32,
    message: u32,
    nid: NotifyIconData32,
}

struct Icon {
    hwnd: isize,
    uid: u32,
    guid: Option<GUID>,
    /// Whose it is (`canonical_app`), read once: it's asked for on every change, also with its window gone.
    app: String,
    /// Its app took it out: it stays `GRACE`, for one that puts it back at once (`update`).
    gone: Option<Instant>,
    callback: u32,
    hicon: isize,
    tip: String,
    /// Its tooltip is ours to draw even from a version 4 icon (`NIF_SHOWTIP`).
    showtip: bool,
    version: u32,
    hidden: bool,
    /// From the last Z LAG Dock (`restore`); its app hasn't said anything since.
    restored: bool,
    /// Straight RGBA, as decoded from the HICON.
    rgba: Option<Rgba>,
    /// Where the dock showed it when it was last clicked (screen px): what `Shell_NotifyIconGetRect` answers.
    rect: Option<RECT>,
}

#[derive(Clone)]
pub struct Rgba {
    pub w: u32,
    pub h: u32,
    pub px: Arc<Vec<u8>>,
}

impl Icon {
    fn key(&self) -> String {
        match self.guid {
            Some(g) => format!("{g:?}"),
            None => format!("{}:{}", self.hwnd, self.uid),
        }
    }
    /// Same icon across restarts (hwnds change): for remembering pinned icons.
    fn id(&self) -> String {
        match self.guid {
            Some(g) => format!("{g:?}"),
            None => format!("{}:{}", self.app, self.uid),
        }
    }
}

static ICONS: Mutex<Vec<Icon>> = Mutex::new(Vec::new());
static OURS: Mutex<isize> = Mutex::new(0);
/// `bypass` is running (depth): `raise` leaves the window where it is meanwhile.
static BYPASSING: AtomicUsize = AtomicUsize::new(0);
/// Our `TrayNotifyWnd` (child of our Shell_TrayWnd): apps find the tray's rect through it.
static NOTIFY: AtomicIsize = AtomicIsize::new(0);
static HOOK: AtomicIsize = AtomicIsize::new(0);

/// Sign-extend a 32-bit handle from the wire format.
fn handle(v: u32) -> isize {
    v as i32 as isize
}

/// The process of window `hwnd` (0: no such window).
fn pid_of(hwnd: isize) -> u32 {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(HWND(hwnd as _), Some(&mut pid)) };
    pid
}

/// The app (`canonical_app`) of window `hwnd`.
fn app_of(hwnd: isize) -> String {
    let exe = crate::shell::apps::exe_path(HWND(hwnd as _)).unwrap_or_default();
    crate::shell::apps::canonical_app(&exe)
}

/// Asked for their icons again (`rebroadcast`), most apps just add them; some (Steam) take theirs out
/// first and take up to 2.5 s to add it. One taken out this soon after we asked stays this long,
/// for it to come back. Any other goes at once, as in Windows.
const GRACE: Duration = Duration::from_secs(5);

/// To see what an app does with its icon: create `Z LAG Dock-tray.log` in the temp folder.
fn log(msg: u32, nid: &NotifyIconData32) {
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new().append(true).open(std::env::temp_dir().join("Z LAG Dock-tray.log")) {
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis();
        _ = writeln!(f, "{t} {} msg {msg} hwnd {:x} uid {} flags {:x} icon {:x} state {:x}/{:x}", app_of(handle(nid.hwnd)), nid.hwnd, nid.uid, nid.flags, nid.hicon, nid.state, nid.state_mask);
    }
}

/// (whether we took it: what the app is told, whether anything the dock shows or uses changed:
/// some apps send the same icon again several times a second).
fn update(msg: u32, nid: &NotifyIconData32) -> (bool, bool) {
    let guid = (nid.flags & NIF_GUID != 0 && nid.guid != GUID::zeroed()).then_some(nid.guid);
    let (hwnd, uid) = (handle(nid.hwnd), nid.uid);
    let mut icons = ICONS.lock().unwrap_or_else(|e| e.into_inner());
    let with_picture = nid.flags & NIF_ICON != 0 && nid.hicon != 0;
    let same = |i: &Icon| match guid {
        Some(g) => i.guid == Some(g),
        None => i.guid.is_none() && i.hwnd == hwnd && i.uid == uid,
    };
    // An app that answers `rebroadcast` adds all of its icons again: any other kept for it (`restore`)
    // is an old one.
    let had = icons.len();
    if msg == NIM_ADD && broadcast_within(GRACE) && icons.iter().any(|i| i.restored) {
        let pid = pid_of(hwnd);
        icons.retain(|i| !i.restored || same(i) || pid_of(i.hwnd) != pid);
    }
    let dropped = icons.len() != had;
    let mut pos = icons.iter().position(same);
    if msg == NIM_ADD || (msg == NIM_MODIFY && with_picture) {
        // Taken out a moment ago (maybe from a window of its app that's gone): the same one is back.
        pos = pos.or_else(|| {
            let app = guid.is_none().then(|| app_of(hwnd)).filter(|a| !a.is_empty())?;
            icons.iter().position(|i| i.gone.is_some() && i.guid.is_none() && i.uid == uid && i.app == app)
        });
        if let Some(i) = pos.map(|p| &mut icons[p]).filter(|i| i.gone.is_some()) {
            (i.gone, i.hwnd, i.callback, i.version, i.hidden) = (None, hwnd, 0, 0, false);
            i.tip.clear();
        }
    } else {
        pos = pos.filter(|&p| icons[p].gone.is_none());
    }

    match msg {
        // Nothing to redraw yet: `GONE_TIMER` says when it's really gone.
        NIM_DELETE => match pos {
            Some(p) => {
                if broadcast_within(GRACE) {
                    icons[p].gone = Some(Instant::now());
                    return (true, false);
                }
                icons.remove(p);
                return (true, true);
            }
            None => return (false, false),
        },
        NIM_ADD | NIM_MODIFY | NIM_SETVERSION => {
            let state = |i: &Icon| (i.callback, i.version, i.hidden, i.tip.clone(), i.rgba.as_ref().map(|r| Arc::as_ptr(&r.px) as *const u8 as usize));
            let before = pos.map(|p| state(&icons[p]));
            let i = match pos {
                Some(p) => &mut icons[p],
                // A modify with its picture for one we never saw added counts as the add: its
                // NIM_ADD can miss us (sent while `bypass` had our window out of the way, or while
                // the dock was busy past Shell_NotifyIcon's timeout), and apps like qBittorrent (Qt)
                // then only ever modify it (its tooltip, every few seconds): it never showed.
                None if msg == NIM_ADD || (msg == NIM_MODIFY && with_picture) => {
                    icons.push(Icon { hwnd, uid, guid, app: app_of(hwnd), gone: None, callback: 0, hicon: 0, tip: String::new(), showtip: false, version: 0, hidden: false, restored: false, rgba: None, rect: None });
                    icons.last_mut().unwrap()
                }
                None => return (false, false),
            };
            i.restored = false;
            if msg == NIM_SETVERSION {
                i.version = nid.version;
            }
            if nid.flags & NIF_MESSAGE != 0 {
                i.callback = nid.callback;
            }
            if nid.flags & NIF_ICON != 0 {
                // Read every time, not only for a new handle: an app that destroys its icon and
                // makes the next one can get the same handle back (the old picture stayed). The
                // same pixels keep the old ones: nothing to redraw.
                i.hicon = handle(nid.hicon);
                match icon_rgba(HICON(i.hicon as _)) {
                    Some(new) if i.rgba.as_ref().is_some_and(|o| o.w == new.w && o.h == new.h && o.px == new.px) => {}
                    Some(new) => i.rgba = Some(new),
                    // Unreadable (gone by the time we read it, or none): the last picture stays
                    // rather than the icon vanishing from the dock; `visible` tries again while
                    // it has none.
                    None => {}
                }
            }
            if nid.flags & NIF_TIP != 0 {
                let n = nid.tip.iter().position(|&c| c == 0).unwrap_or(nid.tip.len());
                i.tip = String::from_utf16_lossy(&nid.tip[..n]);
                i.showtip = nid.flags & NIF_SHOWTIP != 0;
            }
            if nid.flags & NIF_STATE != 0 && nid.state_mask & NIS_HIDDEN != 0 {
                i.hidden = nid.state & NIS_HIDDEN != 0;
            }
            // One with no picture yet is always news: `visible` tries to read it again.
            return (true, dropped || i.rgba.is_none() || before != Some(state(i)));
        }
        _ => (false, false),
    }
}

/// One of our own messages to the tray window, registered (nothing else sends it by chance).
fn own_msg(cell: &'static OnceLock<u32>, name: PCWSTR) -> u32 {
    *cell.get_or_init(|| unsafe { RegisterWindowMessageW(name) })
}
fn taskbar_created() -> u32 {
    static M: OnceLock<u32> = OnceLock::new();
    own_msg(&M, w!("TaskbarCreated"))
}
/// From `on_reorder`: Explorer's tray was in front a while, so tray messages may have gone to it.
fn resync_msg() -> u32 {
    static M: OnceLock<u32> = OnceLock::new();
    own_msg(&M, w!("Z LAG Dock.tray.resync"))
}
/// From `stop`: destroy the window on its own thread and end that thread.
fn close_msg() -> u32 {
    static M: OnceLock<u32> = OnceLock::new();
    own_msg(&M, w!("Z LAG Dock.tray.close"))
}
const RESYNC_TIMER: usize = 1;
/// An icon taken out is past its `GRACE`.
const GONE_TIMER: usize = 2;
/// After a missed stretch, wait this long for the dust to settle (Explorer still setting up its
/// tray), then ask the apps for their icons again.
const RESYNC_DELAY_MS: u32 = 1500;
/// At most this often for `on_reorder`'s resyncs: each one has every app send its icons again.
const RESYNC_EVERY: Duration = Duration::from_secs(30);
/// Explorer re-topmosts its tray now and then: ours is back in front in a few ms, and nothing is
/// asked for. Only past this many ms.
const MISSED_MS: u32 = 300;
/// When we last broadcast TaskbarCreated (our own comes back to our window too).
static BROADCAST: Mutex<Option<Instant>> = Mutex::new(None);

/// We broadcast TaskbarCreated less than `d` ago: one arriving now is most likely our own.
pub fn broadcast_within(d: Duration) -> bool {
    BROADCAST.lock().is_ok_and(|b| b.is_some_and(|t| t.elapsed() < d))
}

unsafe extern "system" fn wndproc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // Explorer's tray was (re)created (it restarted, or rebuilt its taskbar on a DPI or display
    // change) and told every app: they registered again with whichever "Shell_TrayWnd" FindWindow
    // gave them, maybe its new one, in front of ours. Those icons would be missing for good (apps
    // only add once): ours in front again, then ask them once more. Our own broadcast comes back
    // here too: not that one.
    if msg == taskbar_created() {
        if !broadcast_within(Duration::from_secs(3)) {
            raise();
            unsafe { SetTimer(Some(h), RESYNC_TIMER, RESYNC_DELAY_MS, None) };
        }
        return LRESULT(0);
    }
    if msg == resync_msg() {
        if !broadcast_within(RESYNC_EVERY) {
            unsafe { SetTimer(Some(h), RESYNC_TIMER, RESYNC_DELAY_MS, None) };
        }
        return LRESULT(0);
    }
    if msg == WM_TIMER && wp.0 == RESYNC_TIMER {
        unsafe { _ = KillTimer(Some(h), RESYNC_TIMER) };
        rebroadcast();
        return LRESULT(0);
    }
    if msg == WM_TIMER && wp.0 == GONE_TIMER {
        unsafe { _ = KillTimer(Some(h), GONE_TIMER) };
        crate::bus::emit(crate::bus::Event::Tray);
        return LRESULT(0);
    }
    if msg == close_msg() {
        let hook = HOOK.swap(0, Ordering::Relaxed);
        unsafe {
            if hook != 0 {
                _ = UnhookWinEvent(HWINEVENTHOOK(hook as _)); // installed on this thread
            }
            _ = DestroyWindow(h);
            PostQuitMessage(0);
        }
        return LRESULT(1);
    }
    if msg == WM_COPYDATA {
        let cds = unsafe { &*(lp.0 as *const COPYDATASTRUCT) };
        // dwData 3 = Shell_NotifyIconGetRect: apps (FortiClient, Electron's tray...) place their
        // menu by it. Explorer would answer with where its own hidden taskbar has the icon, far
        // from the dock: answer with where the dock showed it.
        if cds.dwData == 3 && cds.cbData as usize >= size_of::<IconIdentifier>() {
            let id = unsafe { std::ptr::read_unaligned(cds.lpData as *const IconIdentifier) };
            if let Some(r) = icon_rect(&id) {
                // Not the bottom right corner for 2: FortiClient opened its menu at the icon's
                // `right`, which then came out twice as far from the screen's left: at its edge.
                let (x, y) = if id.message == 2 { (r.right - r.left, r.bottom - r.top) } else { (r.left, r.top) };
                return LRESULT(((x as u16 as u32) | ((y as u16 as u32) << 16)) as i32 as isize);
            }
        }
        // dwData 1 = Shell_NotifyIcon. The rest (0 = SHAppBarMessage, 3 for an icon we never
        // showed…) is only Explorer's business; it gets all of them below.
        // What the app is told for an icon message we keep (None: Explorer's answer).
        let mut ours = None;
        if cds.dwData == 1 && cds.cbData as usize >= 8 + 24 {
            let mut data: ShellTrayData = unsafe { std::mem::zeroed() };
            let n = (cds.cbData as usize).min(size_of::<ShellTrayData>());
            unsafe { std::ptr::copy_nonoverlapping(cds.lpData as *const u8, &mut data as *mut _ as *mut u8, n) };
            log(data.message, &data.nid);
            let (applied, changed) = update(data.message, &data.nid);
            if changed {
                crate::bus::emit(crate::bus::Event::Tray);
            }
            if applied && data.message == NIM_DELETE {
                unsafe { SetTimer(Some(h), GONE_TIMER, GRACE.as_millis() as u32 + 50, None) };
            }
            if matches!(data.message, NIM_ADD | NIM_MODIFY | NIM_DELETE | NIM_SETVERSION) {
                ours = Some(applied);
            }
        }
        if let Some(explorer) = explorer_tray() {
            let mut result = 0usize;
            unsafe {
                SendMessageTimeoutW(explorer, msg, wp, lp, SMTO_ABORTIFHUNG, 2000, Some(&mut result));
            }
            // The icons are ours: the app hears whether we took it, not Explorer's answer. Its
            // hidden tray can refuse every icon for a whole session (seen on Windows 11: every
            // NIM_ADD failed, even shell32's own); apps that check then add theirs again and again
            // (FortiClient made a new window and re-added its plain icon every second, so the dock
            // lost its "connected" picture and a click found a window already gone; GlobalProtect
            // retried every 5 s).
            return LRESULT(if ours == Some(true) { 1 } else { result as isize });
        }
        return LRESULT(ours.map_or(1, isize::from));
    }
    // What else apps and scripts ask the taskbar for (WM_COMMAND: "minimize all", the Run box...) is
    // Explorer's to do. Not the registered ones, broadcast: it has had those itself.
    if (msg == WM_COMMAND || (WM_USER..0xC000).contains(&msg))
        && h.0 as isize != NOTIFY.load(Ordering::Relaxed)
        && let Some(explorer) = explorer_tray()
    {
        let mut result = 0usize;
        unsafe {
            if InSendMessage().as_bool() {
                SendMessageTimeoutW(explorer, msg, wp, lp, SMTO_ABORTIFHUNG, 2000, Some(&mut result));
            } else {
                _ = PostMessageW(Some(explorer), msg, wp, lp);
            }
        }
        return LRESULT(result as isize);
    }
    unsafe { DefWindowProcW(h, msg, wp, lp) }
}

/// The rect the dock last showed the icon at, for `Shell_NotifyIconGetRect`.
fn icon_rect(id: &IconIdentifier) -> Option<RECT> {
    let guid = (id.guid != GUID::zeroed()).then_some(id.guid);
    let icons = ICONS.lock().ok()?;
    let i = icons.iter().find(|i| match guid {
        Some(g) => i.guid == Some(g),
        None => i.guid.is_none() && i.hwnd == handle(id.hwnd) && i.uid == id.uid,
    })?;
    i.rect
}

/// Create our tray window and ask every app to (re)register its icons.
///
/// The window lives on a thread of its own that only answers it. Apps wait for Shell_NotifyIcon's
/// answer a few seconds at most, then go on, and many destroy the icon they passed right away:
/// on the UI thread, busy building the docks at sign-in or drawing, their messages got read late,
/// the icon already gone (an icon with no picture never shows), and a whole session could start
/// with an empty tray. Here they're read while the app still waits.
pub fn start() {
    restore();
    let (tx, rx) = std::sync::mpsc::channel::<isize>();
    let spawned = std::thread::Builder::new().name("tray".into()).spawn(move || unsafe {
        let h = create();
        _ = tx.send(h.map_or(0, |h| h.0 as isize));
        if h.is_none() {
            return;
        }
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).0 > 0 {
            _ = TranslateMessage(&m);
            DispatchMessageW(&m);
        }
    });
    if spawned.is_err() {
        return;
    }
    let h = rx.recv_timeout(Duration::from_secs(5)).unwrap_or(0);
    if h == 0 {
        return;
    }
    *OURS.lock().unwrap_or_else(|e| e.into_inner()) = h;
    crate::shell::taskband::start(HWND(h as _));
    rebroadcast();
}

/// The tray window and its TrayNotifyWnd, on the calling thread (`start`'s own).
unsafe fn create() -> Option<HWND> {
    unsafe {
        let inst = crate::shell::apps::module();
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(wndproc),
            hInstance: inst.into(),
            lpszClassName: w!("Shell_TrayWnd"),
            ..Default::default()
        };
        RegisterClassExW(&class);
        let h = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            w!("Shell_TrayWnd"),
            w!(""),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(inst.into()),
            None,
        )
        .ok()?;
        // Ours by the own-window registry too: hosted inside Explorer the pid is Explorer's, and
        // `explorer_tray` (taskbar.rs) must still tell our Shell_TrayWnd from Explorer's.
        crate::shell::apps::mark_own(h.0 as isize);
        // Run elevated (as admin), UIPI would drop what apps of a lower level send us: every icon
        // (Explorer lets the same through).
        for m in [WM_COPYDATA, taskbar_created()] {
            _ = ChangeWindowMessageFilterEx(h, m, MSGFLT_ALLOW, None);
        }
        // Apps that place their menu by the taskbar / tray (FindWindow Shell_TrayWnd, then its
        // TrayNotifyWnd, GetWindowRect) got an empty rect from us: menu in a screen corner.
        let child = WNDCLASSEXW { cbSize: size_of::<WNDCLASSEXW>() as u32, lpfnWndProc: Some(wndproc), hInstance: inst.into(), lpszClassName: w!("TrayNotifyWnd"), ..Default::default() };
        RegisterClassExW(&child);
        if let Ok(c) = CreateWindowExW(Default::default(), w!("TrayNotifyWnd"), w!(""), WS_CHILD | WS_VISIBLE, 0, 0, 0, 0, Some(h), None, Some(inst.into()), None) {
            NOTIFY.store(c.0 as isize, Ordering::Relaxed);
            crate::shell::apps::mark_own(c.0 as isize);
        }

        // Explorer re-topmosts its own Shell_TrayWnd now and then; stay in front of it so FindWindow
        // keeps finding ours. Z-order changes fire EVENT_OBJECT_REORDER: no poll. Delivered through
        // this thread's message loop.
        // ponytail: any REORDER (also an app's list view) costs one FindWindow; filter by hwnd if it shows.
        unsafe extern "system" fn on_reorder(_: HWINEVENTHOOK, _: u32, _: HWND, _: i32, _: i32, _: u32, time: u32) {
            if let Some(h) = raise()
                && unsafe { GetTickCount() }.wrapping_sub(time) > MISSED_MS
            {
                // Meanwhile apps' icons went to Explorer's: ask for them again (wndproc: a moment
                // later, at most every RESYNC_EVERY).
                _ = unsafe { PostMessageW(Some(h), resync_msg(), WPARAM(0), LPARAM(0)) };
            }
        }
        let hook = SetWinEventHook(EVENT_OBJECT_REORDER, EVENT_OBJECT_REORDER, None, Some(on_reorder), 0, 0, WINEVENT_OUTOFCONTEXT);
        HOOK.store(hook.0 as isize, Ordering::Relaxed);
        Some(h)
    }
}

/// Put our tray window back in front of Explorer's if something got above it (also after Explorer
/// restarts): it, if so. Nothing to do while `bypass` has it out of the way.
pub fn raise() -> Option<HWND> {
    if BYPASSING.load(Ordering::Acquire) != 0 {
        return None;
    }
    let ours = *OURS.lock().unwrap_or_else(|e| e.into_inner());
    if ours == 0 {
        return None;
    }
    let h = HWND(ours as _);
    unsafe {
        if FindWindowW(w!("Shell_TrayWnd"), None).is_ok_and(|f| f == h) {
            return None;
        }
        _ = SetWindowPos(h, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    }
    Some(h)
}

/// Run `f` with our tray window out of FindWindow's way. SHAppBarMessage also goes to the first
/// "Shell_TrayWnd" it finds, and through our forwarder Explorer mishandles appbar size/edge
/// changes (the reserved strip stops updating). `BYPASSING` pauses `raise` meanwhile.
///
/// No lock is held across `f`: a panic there (or any other thread stopping the tray) must not
/// wait on a lock this thread owns. The guard puts the window back even on a panic.
pub fn bypass<T>(f: impl FnOnce() -> T) -> T {
    let ours = *OURS.lock().unwrap_or_else(|e| e.into_inner());
    if ours == 0 {
        return f();
    }
    struct Back(isize);
    impl Drop for Back {
        fn drop(&mut self) {
            BYPASSING.fetch_sub(1, Ordering::AcqRel);
            let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
            unsafe { _ = SetWindowPos(HWND(self.0 as _), Some(HWND_TOPMOST), 0, 0, 0, 0, flags) };
        }
    }
    BYPASSING.fetch_add(1, Ordering::AcqRel);
    let _back = Back(ours);
    let h = HWND(ours as _);
    let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
    unsafe {
        _ = SetWindowPos(h, Some(HWND_NOTOPMOST), 0, 0, 0, 0, flags);
        _ = SetWindowPos(h, Some(HWND_BOTTOM), 0, 0, 0, 0, flags);
    }
    f()
}

/// Hand the tray back to Explorer: drop our window and have apps re-register with it.
pub fn stop() {
    let h = std::mem::take(&mut *OURS.lock().unwrap_or_else(|e| e.into_inner()));
    if h != 0 {
        let h = HWND(h as _);
        crate::shell::taskband::stop(h); // before the window goes (its property with it)
        unsafe {
            // Only its own thread can destroy it (wndproc's `close_msg`; called on that thread, a
            // panic there, it runs right here). Not done (that thread hung): make it unfindable
            // (message-only windows are invisible to FindWindow) so the apps that re-register below
            // get Explorer's tray, not a dying one.
            let mut done = 0usize;
            _ = SendMessageTimeoutW(h, close_msg(), WPARAM(0), LPARAM(0), SMTO_ABORTIFHUNG, 2000, Some(&mut done));
            if IsWindow(Some(h)).as_bool() {
                _ = SetParent(h, Some(HWND_MESSAGE));
            }
        }
        crate::shell::apps::unmark_own(h.0 as isize);
        let c = NOTIFY.load(Ordering::Relaxed);
        if c != 0 {
            crate::shell::apps::unmark_own(c);
        }
        keep(); // (its thread is done with the icons)
        crate::shell::taskband::nudge(); // apps re-init their taskbar calls with Explorer's tray
        rebroadcast();
    }
}

/// Tell every app to register its icons again (with whoever owns the tray now). Also for a
/// frontend that crashed without `stop` (`--restore-taskbar`).
pub fn rebroadcast() {
    if let Ok(mut b) = BROADCAST.lock() {
        *b = Some(Instant::now());
    }
    unsafe { _ = PostMessageW(Some(HWND_BROADCAST), taskbar_created(), WPARAM(0), LPARAM(0)) };
}

/// An icon on disk, between a Z LAG Dock that closes and the next (an update, a restart): some apps
/// (NVIDIA's) add theirs once and never again, whatever TaskbarCreated says.
#[derive(serde::Serialize, serde::Deserialize)]
struct Kept {
    hwnd: isize,
    /// Whose window it was: the number can be another's by now.
    pid: u32,
    app: String,
    uid: u32,
    guid: Option<u128>,
    callback: u32,
    version: u32,
    tip: String,
    showtip: bool,
    hidden: bool,
    w: u32,
    h: u32,
    px: Vec<u8>,
}

/// Longer than this without Z LAG Dock, an app may well have taken its icon out meanwhile.
const KEPT_FOR: Duration = Duration::from_secs(120);

fn kept_path() -> std::path::PathBuf {
    crate::settings::dir().join("tray.json")
}

fn keep() {
    // (`try_lock`: `stop` runs right after a panic too, maybe with another thread holding it.)
    let Ok(icons) = ICONS.try_lock() else { return };
    let kept: Vec<Kept> = icons
        .iter()
        .filter(|i| i.gone.is_none())
        .filter_map(|i| {
            let p = i.rgba.as_ref()?;
            Some(Kept { hwnd: i.hwnd, pid: pid_of(i.hwnd), app: i.app.clone(), uid: i.uid, guid: i.guid.map(|g| g.to_u128()), callback: i.callback, version: i.version, tip: i.tip.clone(), showtip: i.showtip, hidden: i.hidden, w: p.w, h: p.h, px: p.px.to_vec() })
        })
        .collect();
    if let Ok(text) = serde_json::to_vec(&kept) {
        _ = std::fs::write(kept_path(), text);
    }
}

/// The icons the last Z LAG Dock had, of the apps still there, until each says otherwise.
fn restore() {
    let p = kept_path();
    let fresh = std::fs::metadata(&p).and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|e| e < KEPT_FOR));
    let kept: Vec<Kept> = fresh.then(|| std::fs::read(&p).ok()).flatten().and_then(|t| serde_json::from_slice(&t).ok()).unwrap_or_default();
    _ = std::fs::remove_file(&p);
    let mut icons = ICONS.lock().unwrap_or_else(|e| e.into_inner());
    for k in kept {
        if k.pid == 0 || pid_of(k.hwnd) != k.pid || app_of(k.hwnd) != k.app || k.px.len() != k.w as usize * k.h as usize * 4 {
            continue;
        }
        let rgba = Some(Rgba { w: k.w, h: k.h, px: Arc::new(k.px) });
        icons.push(Icon { hwnd: k.hwnd, uid: k.uid, guid: k.guid.map(GUID::from_u128), app: k.app, gone: None, callback: k.callback, hicon: 0, tip: k.tip, showtip: k.showtip, version: k.version, hidden: k.hidden, restored: true, rgba, rect: None });
    }
}

pub(crate) fn icon_rgba(icon: HICON) -> Option<Rgba> {
    unsafe {
        let mut info = ICONINFO::default();
        GetIconInfo(icon, &mut info).ok()?;
        let color = bitmap_bgra(info.hbmColor);
        let mask = bitmap_bgra(info.hbmMask);
        _ = DeleteObject(HGDIOBJ(info.hbmColor.0));
        _ = DeleteObject(HGDIOBJ(info.hbmMask.0));
        let (w, h, mut px) = color?;
        // Old-style icons have no alpha: take transparency from the AND mask (white = see-through).
        let has_alpha = px.chunks(4).any(|p| p[3] != 0);
        for (i, p) in px.chunks_mut(4).enumerate() {
            p.swap(0, 2);
            if !has_alpha {
                let transparent = mask.as_ref().is_some_and(|(_, _, m)| m.get(i * 4).is_some_and(|&v| v != 0));
                p[3] = if transparent { 0 } else { 255 };
            }
        }
        Some(Rgba { w, h, px: Arc::new(px) })
    }
}

/// Live, visible icons: drops the ones whose app died without NIM_DELETE.
fn visible(icons: &mut Vec<Icon>) -> impl Iterator<Item = &mut Icon> {
    icons.retain(|i| i.gone.map_or_else(|| unsafe { IsWindow(Some(HWND(i.hwnd as _))).as_bool() }, |t| t.elapsed() < GRACE));
    // One whose picture couldn't be read when it came: read again (cheap, and only for those).
    for i in icons.iter_mut().filter(|i| i.rgba.is_none() && i.hicon != 0) {
        i.rgba = icon_rgba(HICON(i.hicon as _));
    }
    icons.iter_mut().filter(|i| !i.hidden && i.rgba.is_some())
}

/// A visible icon as raw pixels.
pub struct RawItem {
    pub key: String,
    pub id: String,
    pub tip: String,
    pub icon: Rgba,
}

pub fn tray_raw() -> Vec<RawItem> {
    let mut icons = ICONS.lock().unwrap_or_else(|e| e.into_inner());
    visible(&mut icons).filter_map(|i| Some(RawItem { key: i.key(), id: i.id(), tip: i.tip.clone(), icon: i.rgba.clone()? })).collect()
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Click {
    Left,
    Right,
    /// The second press of a double click.
    Double,
    Middle,
}

/// Forward a click to the app that owns the icon, the way Explorer would. `at`: the icon's box on
/// screen (physical px), which apps that ask `Shell_NotifyIconGetRect` get (None: around the pointer).
pub fn tray_click(key: &str, button: Click, at: Option<RECT>) {
    let mut pt = POINT::default();
    unsafe { _ = GetCursorPos(&mut pt) };
    // Copied out, the lock let go: the app may ask for the rect (our window, on the main thread) meanwhile.
    let (hwnd, version, uid, callback) = {
        let mut icons = ICONS.lock().unwrap_or_else(|e| e.into_inner());
        let Some(i) = icons.iter_mut().find(|i| i.key() == key) else { return };
        i.rect = Some(at.unwrap_or(RECT { left: pt.x - 12, top: pt.y - 12, right: pt.x + 12, bottom: pt.y + 12 }));
        (HWND(i.hwnd as _), i.version, i.uid, i.callback)
    };
    unsafe {
        // Let the app bring its own window/menu to the front.
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        _ = AllowSetForegroundWindow(pid);
    }
    place_near(pt);
    // The dock never takes focus, so the allowance above is void (only the foreground process
    // may grant it). Without the foreground, an app's tray menu can't close when you click
    // elsewhere.
    force_foreground(hwnd);
    let xy = (pt.x as u16 as usize) | ((pt.y as u16 as usize) << 16);
    let send = |msg: u32| {
        let (w, l) = if version >= 4 {
            (xy, (msg as usize & 0xffff) | ((uid as usize & 0xffff) << 16))
        } else if msg == WM_CONTEXTMENU {
            // Old icons too: Epic (version 0) opens its menu on this, at the point in wParam
            // (with the uid there it opened at the screen's top left). Tried by hand.
            (xy, msg as usize)
        } else {
            (uid as usize, msg as usize)
        };
        unsafe { _ = PostMessageW(Some(hwnd), callback, WPARAM(w), LPARAM(l as isize)) };
    };
    match button {
        Click::Right => {
            send(WM_RBUTTONDOWN);
            send(WM_RBUTTONUP);
            send(WM_CONTEXTMENU);
        }
        // Same as a real double click on the taskbar: the second press arrives as DBLCLK.
        Click::Double => {
            send(WM_LBUTTONDBLCLK);
            send(WM_LBUTTONUP);
        }
        Click::Middle => {
            send(WM_MBUTTONDOWN);
            send(WM_MBUTTONUP);
        }
        Click::Left => {
            send(WM_LBUTTONDOWN);
            send(WM_LBUTTONUP);
            if version >= 4 {
                send(NIN_SELECT);
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Hover {
    /// The pointer moved over it.
    Over,
    /// It has rested there: time for its tooltip.
    Rest,
    /// It left, after a `Rest` the app took.
    Leave,
}

/// Whether the app shows something of its own over icon `key` in place of our tooltip (`Hover::Rest`).
pub fn own_tip(key: &str) -> bool {
    ICONS.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|i| i.key() == key && i.version >= 4 && !i.showtip && i.callback != 0)
}

/// Tell the app that owns icon `key` about the pointer, as Explorer does: some write their tooltip only
/// then. `Rest`: true when the app shows something of its own there, so no tooltip of ours. Only
/// posts, never waits on the app.
pub fn tray_hover(key: &str, what: Hover, at: Option<RECT>) -> bool {
    let mut pt = POINT::default();
    unsafe { _ = GetCursorPos(&mut pt) };
    let mut icons = ICONS.lock().unwrap_or_else(|e| e.into_inner());
    let Some(i) = icons.iter_mut().find(|i| i.key() == key) else { return false };
    let msg = match what {
        Hover::Over => WM_MOUSEMOVE,
        _ if i.version < 4 || i.showtip => return false,
        Hover::Rest => NIN_POPUPOPEN,
        Hover::Leave => NIN_POPUPCLOSE,
    };
    i.rect = at.or(i.rect);
    let (w, l) = if i.version >= 4 {
        ((pt.x as u16 as usize) | ((pt.y as u16 as usize) << 16), msg as usize | ((i.uid as usize & 0xffff) << 16))
    } else {
        (i.uid as usize, msg as usize)
    };
    i.callback != 0 && unsafe { PostMessageW(Some(HWND(i.hwnd as _)), i.callback, WPARAM(w), LPARAM(l as isize)) }.is_ok()
}

/// Give our Shell_TrayWnd a believable rect for a click at `pt`: a strip across that monitor
/// as tall as a taskbar, around the pointer, and its TrayNotifyWnd as the icon under it.
fn place_near(pt: POINT) {
    let (h, c) = (*OURS.lock().unwrap_or_else(|e| e.into_inner()), NOTIFY.load(Ordering::Relaxed));
    if h == 0 {
        return;
    }
    unsafe {
        let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !GetMonitorInfoW(MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST), &mut mi).as_bool() {
            return;
        }
        let m = mi.rcMonitor;
        let top = (pt.y - 24).clamp(m.top, (m.bottom - 48).max(m.top));
        let _ = SetWindowPos(HWND(h as _), None, m.left, top, m.right - m.left, 48, SWP_NOZORDER | SWP_NOACTIVATE);
        if c != 0 {
            let _ = SetWindowPos(HWND(c as _), None, (pt.x - 12 - m.left).max(0), pt.y - 12 - top, 24, 24, SWP_NOZORDER | SWP_NOACTIVATE);
        }
    }
}

/// SetForegroundWindow from a process that isn't in front: borrow the foreground thread's
/// input state for the call.
fn force_foreground(hwnd: HWND) {
    unsafe {
        let fg = GetWindowThreadProcessId(GetForegroundWindow(), None);
        let me = GetCurrentThreadId();
        let attached = fg != me && AttachThreadInput(me, fg, true).as_bool();
        _ = SetForegroundWindow(hwnd);
        if attached {
            _ = AttachThreadInput(me, fg, false);
        }
    }
}

/// Close an app's open tray menu: menus close when they lose the foreground, and a click on
/// the (never-activating) dock doesn't take it from them. Hand it to the desktop instead.
pub fn dismiss_menu() {
    if menu_open() {
        force_foreground(unsafe { GetShellWindow() });
    }
}

/// Is a tray icon's context menu still up? Either a classic popup menu (#32768) or a menu the
/// app draws itself (Steam's comes from another process, steamwebhelper): a topmost, non-app
/// window in front. Picking an item or clicking elsewhere moves the foreground away from it.
pub fn menu_open() -> bool {
    unsafe {
        if FindWindowW(w!("#32768"), None).is_ok_and(|h| IsWindowVisible(h).as_bool()) {
            return true;
        }
        let fg = GetForegroundWindow();
        let ex = GetWindowLongPtrW(fg, GWL_EXSTYLE) as u32;
        ex & WS_EX_TOPMOST.0 != 0 && !crate::shell::apps::is_app_window(fg)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::UI::WindowsAndMessaging::{GetDesktopWindow, IDI_APPLICATION, LoadIconW};

    /// Both change the one table.
    static ONE: Mutex<()> = Mutex::new(());

    /// What reaches the app: the middle button, the pointer, and for a version 4 icon without
    /// NIF_SHOWTIP the moment to show and hide something of its own (then no tooltip of ours).
    #[test]
    fn the_app_hears_the_pointer() {
        use windows::Win32::UI::WindowsAndMessaging::{PM_REMOVE, PeekMessageW};
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let h = unsafe { CreateWindowExW(Default::default(), w!("Static"), w!(""), WS_POPUP, 0, 0, 0, 0, None, None, None, None) }.unwrap();
        let mut nid: NotifyIconData32 = unsafe { std::mem::zeroed() };
        (nid.hwnd, nid.uid, nid.callback, nid.flags) = (h.0 as usize as u32, 79_001, WM_USER + 100, NIF_MESSAGE | NIF_TIP);
        update(NIM_ADD, &nid);
        let key = format!("{}:79001", h.0 as isize);
        let heard = || {
            let mut m = MSG::default();
            let mut all = Vec::new();
            while unsafe { PeekMessageW(&mut m, Some(h), WM_USER + 100, WM_USER + 100, PM_REMOVE) }.as_bool() {
                all.push((m.wParam.0, m.lParam.0 as u32));
            }
            all
        };
        tray_click(&key, Click::Middle, None);
        assert_eq!(heard(), [(79_001, WM_MBUTTONDOWN), (79_001, WM_MBUTTONUP)]);
        assert!(tray_hover(&key, Hover::Over, None) && !tray_hover(&key, Hover::Rest, None));
        assert_eq!(heard(), [(79_001, WM_MOUSEMOVE)]);
        nid.version = 4;
        update(NIM_SETVERSION, &nid);
        assert!(tray_hover(&key, Hover::Rest, None) && tray_hover(&key, Hover::Leave, None));
        let id = (79_001 & 0xffff) << 16; // version 4: the icon's number beside the message
        assert_eq!(heard().iter().map(|m| m.1).collect::<Vec<_>>(), [NIN_POPUPOPEN | id, NIN_POPUPCLOSE | id]);
        nid.flags |= NIF_SHOWTIP;
        update(NIM_MODIFY, &nid);
        assert!(!tray_hover(&key, Hover::Rest, None) && heard().is_empty());
        ICONS.lock().unwrap_or_else(|e| e.into_inner()).retain(|i| i.uid != 79_001);
        unsafe { _ = DestroyWindow(h) };
    }

    /// Through a restart: an icon whose app never adds it again is still there; when the app does
    /// speak, what it no longer has goes, and one whose window is another's isn't brought back.
    #[test]
    fn icons_outlive_a_restart() {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let mut nid: NotifyIconData32 = unsafe { std::mem::zeroed() };
        nid.hwnd = unsafe { GetDesktopWindow() }.0 as usize as u32;
        nid.hicon = unsafe { LoadIconW(None, IDI_APPLICATION) }.unwrap().0 as usize as u32;
        nid.flags = NIF_ICON | NIF_MESSAGE;
        std::fs::create_dir_all(crate::settings::dir()).unwrap();
        let shown = || tray_raw().into_iter().filter_map(|i| i.id.rsplit(':').next()?.parse::<u32>().ok()).filter(|u| (78_001..=78_002).contains(u)).collect::<Vec<_>>();
        for uid in [78_001, 78_002] {
            nid.uid = uid;
            update(NIM_ADD, &nid);
        }
        keep();
        ICONS.lock().unwrap_or_else(|e| e.into_inner()).clear();
        restore();
        assert_eq!(shown(), [78_001, 78_002]);
        assert!(!kept_path().exists());
        *BROADCAST.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
        assert_eq!(update(NIM_ADD, &nid), (true, true)); // 78_002 again: 78_001 was an old one
        assert_eq!(shown(), [78_002]);
        ICONS.lock().unwrap_or_else(|e| e.into_inner())[0].hwnd = 1; // no such window
        keep();
        ICONS.lock().unwrap_or_else(|e| e.into_inner()).clear();
        restore();
        assert!(shown().is_empty());
        *BROADCAST.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    /// Taken out and added again because we asked for it (Steam): it never leaves. Else it goes at once.
    #[test]
    fn an_icon_asked_for_again_never_left() {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        *BROADCAST.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
        let mut nid: NotifyIconData32 = unsafe { std::mem::zeroed() };
        nid.hwnd = unsafe { GetDesktopWindow() }.0 as usize as u32;
        nid.hicon = unsafe { LoadIconW(None, IDI_APPLICATION) }.unwrap().0 as usize as u32;
        (nid.uid, nid.flags) = (77_001, NIF_ICON | NIF_MESSAGE);
        let shown = || tray_raw().into_iter().filter(|i| i.id.ends_with(":77001")).map(|i| (i.id, Arc::as_ptr(&i.icon.px))).collect::<Vec<_>>();
        assert_eq!(update(NIM_ADD, &nid), (true, true));
        let was = shown();
        assert_eq!(was.len(), 1);
        assert_eq!(update(NIM_DELETE, &nid), (true, false));
        assert_eq!(shown(), was);
        // While it's out, it's out for its app.
        assert_eq!(update(NIM_DELETE, &nid), (false, false));
        assert_eq!(update(NIM_SETVERSION, &nid), (false, false));
        assert_eq!(update(NIM_ADD, &nid), (true, false));
        assert_eq!(shown(), was);
        *BROADCAST.lock().unwrap_or_else(|e| e.into_inner()) = Instant::now().checked_sub(GRACE);
        assert_eq!(update(NIM_DELETE, &nid), (true, true));
        assert!(shown().is_empty());
    }
}
