//! What has been copied, for the clipboard widget (a history like Maccy's or KDE's Klipper):
//! text (with its HTML and RTF versions, so it pastes formatted, or plain on request) and files
//! (Explorer's copy: their paths). Pictures and other formats aren't kept.
//!
//! One listener for the whole process, however many widgets there are: a message-only window on a
//! thread of its own ([`start`], once) with `AddClipboardFormatListener`, asleep in `GetMessageW`
//! until Windows posts `WM_CLIPBOARDUPDATE`. Nothing is polled. The same thread does every other
//! clipboard and disk job, asked by posting to that window: putting an item back on the clipboard
//! (and pressing Ctrl+V for it, [`paste`]) and writing the file. Each widget [`subscribe`]s with
//! what it wants ([`Want`]) and a callback that wakes it (its `Inbox`); it then reads [`items`].
//!
//! - Privacy: a copy marked `ExcludeClipboardContentFromMonitorProcessing` or `Clipboard Viewer
//!   Ignore`, or with `CanIncludeInClipboardHistory` set to 0 (password managers, Windows' own
//!   Win+V respects the same), is not kept ([`private`]).
//! - The same content copied again moves up instead of being added twice ([`add`]); Z LAG Dock's own
//!   writes are not captured at all (the clipboard's sequence number after them).
//! - Pinned items stay and don't count towards the limit ([`trim`]); they're kept in
//!   `clipboard.json` in Z LAG Dock's folder (`settings::dir`), and the rest of the history too while a
//!   widget asks to remember it (else that part lives in memory only). Clearing writes the file
//!   again, so what's cleared is gone from the disk too.
//!
//! GlobalAlloc / GlobalLock come from kernel32 declared here (raw-dylib): core's `windows`
//! features don't include Win32_System_Memory.
use serde::{Deserialize, Serialize};
use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::atomic::{AtomicIsize, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Once, OnceLock};
use std::time::Duration;
use std::{fs, thread};
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::DataExchange::{
    AddClipboardFormatListener, CloseClipboard, EmptyClipboard, EnumClipboardFormats, GetClipboardData, GetClipboardSequenceNumber, OpenClipboard, RegisterClipboardFormatW,
    SetClipboardData,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP, MAPVK_VK_TO_VSC, MapVirtualKeyW, SendInput, VIRTUAL_KEY, VK_CONTROL};
use windows::Win32::UI::Shell::{DROPFILES, DragQueryFileW, HDROP};
use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, HWND_MESSAGE, MSG, PostMessageW, RegisterClassExW, WINDOW_EX_STYLE, WINDOW_STYLE, WNDCLASSEXW};
use windows::core::w;

// kernel32's global memory functions (the clipboard's data is global memory).
#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GlobalAlloc(flags: u32, bytes: usize) -> *mut c_void;
    fn GlobalFree(mem: *mut c_void) -> *mut c_void;
    fn GlobalLock(mem: *mut c_void) -> *mut c_void;
    fn GlobalUnlock(mem: *mut c_void) -> i32;
    fn GlobalSize(mem: *mut c_void) -> usize;
}

const CF_UNICODETEXT: u32 = 13;
const CF_HDROP: u32 = 15;
const GMEM_MOVEABLE: u32 = 0x0002;
const WM_CLIPBOARDUPDATE: u32 = 0x031D;
/// WM_APP + 1: write the file (from any thread).
const WM_SAVE: u32 = 0x8001;
/// WM_APP + 2: item `wparam` back on the clipboard; `lparam` bit 0: as plain text, bit 1: and
/// press Ctrl+V.
const WM_PUT: u32 = 0x8002;

/// A text longer than this (bytes of UTF-16: some 256 000 characters) isn't kept: a history of
/// whole documents isn't what it's for, and cutting one would paste something else.
const MAX_TEXT: usize = 512 * 1024;
/// An HTML or RTF version longer than this is left out (the item keeps its plain text).
const MAX_RICH: usize = 1024 * 1024;
/// A copy of more files than this isn't kept.
const MAX_FILES: usize = 1000;
/// What [`preview`] keeps of a text, characters (the panel shows two lines of it at most).
pub const PREVIEW: usize = 160;
/// The file in Z LAG Dock's folder.
const FILE: &str = "clipboard.json";

/// What was copied.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Body {
    /// CF_UNICODETEXT, with the formatted versions the app put beside it ("HTML Format", "Rich
    /// Text Format"), byte for byte (UTF-8 and 7-bit text, both).
    Text {
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        html: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        rtf: Option<String>,
    },
    /// CF_HDROP: the files' and folders' paths.
    Files { paths: Vec<String> },
}

/// One item of the history.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Clip {
    /// Given when it's added or loaded (never saved): how the widgets name it.
    #[serde(skip)]
    pub id: u64,
    pub body: Body,
    #[serde(default)]
    pub pinned: bool,
}

/// What the panel shows of an item ([`items`]).
#[derive(Clone, PartialEq, Debug)]
pub struct Item {
    pub id: u64,
    pub pinned: bool,
    /// It has a formatted version: it can be pasted as plain text.
    pub rich: bool,
    pub what: What,
}

#[derive(Clone, PartialEq, Debug)]
pub enum What {
    /// Its [`preview`].
    Text(String),
    /// The first file's path, and how many more there are.
    Files { first: String, more: usize },
}

/// What a widget wants of the history.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Want {
    /// Unpinned items to keep (the largest any widget wants is kept).
    pub keep: usize,
    /// Keep them in the file too, across restarts (any widget asking is enough).
    pub remember: bool,
    /// New copies are taken in (false: its panel never shows; with no widget taking them in, the
    /// history stays as it is).
    pub on: bool,
}

/// How a widget is told the history changed (called from any thread).
pub type Wake = Arc<dyn Fn() + Send + Sync>;

struct Sub {
    token: u64,
    want: Want,
    on: Wake,
}

struct Store {
    /// Newest first; pinned ones keep their place.
    items: Vec<Clip>,
    next: u64,
    subs: Vec<Sub>,
    /// What the file holds now (written only when it would change).
    saved: Option<String>,
}

impl Store {
    fn keep(&self) -> usize {
        self.subs.iter().map(|s| s.want.keep).max().unwrap_or(0)
    }
    fn remember(&self) -> bool {
        self.subs.iter().any(|s| s.want.remember)
    }
    fn taking(&self) -> bool {
        self.subs.iter().any(|s| s.want.on)
    }
    fn wakes(&self) -> Vec<Wake> {
        self.subs.iter().map(|s| s.on.clone()).collect()
    }
}

static STORE: Mutex<Store> = Mutex::new(Store { items: Vec::new(), next: 1, subs: Vec::new(), saved: None });
/// The listener's window (0: not made yet, or it couldn't be).
static LISTENER: AtomicIsize = AtomicIsize::new(0);
/// The clipboard's sequence number after Z LAG Dock's own last write: that update isn't a copy.
static OWN: AtomicU32 = AtomicU32::new(0);
/// The item on the clipboard now as it was copied (its id, and the sequence number then): pasting
/// it again just presses Ctrl+V, so the formats Z LAG Dock doesn't keep (an image in a mail, a
/// spreadsheet's cells) are pasted too.
static CUR_ID: AtomicU64 = AtomicU64::new(0);
static CUR_SEQ: AtomicU32 = AtomicU32::new(0);

fn lock() -> MutexGuard<'static, Store> {
    STORE.lock().unwrap_or_else(|e| e.into_inner())
}

/* ---------------- the widgets' side (any thread) ---------------- */

/// A widget wants the history: `on` is called (from any thread) whenever it changes. Starts the
/// listener the first time. The token is for [`set_want`] and [`unsubscribe`].
pub fn subscribe(want: Want, on: Wake) -> u64 {
    static TOKENS: AtomicU64 = AtomicU64::new(1);
    let token = TOKENS.fetch_add(1, Ordering::Relaxed);
    lock().subs.push(Sub { token, want, on });
    start();
    token
}

/// A widget's options changed: what it wants now.
pub fn set_want(token: u64, want: Want) {
    let wakes = {
        let mut s = lock();
        let Some(sub) = s.subs.iter_mut().find(|x| x.token == token) else { return };
        if sub.want == want {
            return;
        }
        sub.want = want;
        let keep = s.keep();
        trim(&mut s.items, keep);
        s.wakes()
    };
    changed(wakes);
}

/// The widget is gone. Nothing is cleared or written: Z LAG Dock closing drops its widgets too.
pub fn unsubscribe(token: u64) {
    lock().subs.retain(|x| x.token != token);
}

/// The history as the panel lists it: pinned items first, then the rest, newest first.
pub fn items() -> Vec<Item> {
    let s = lock();
    s.items.iter().filter(|c| c.pinned).chain(s.items.iter().filter(|c| !c.pinned)).map(item).collect()
}

/// Item `id` back on the clipboard (`plain`: its text only), on top of the history, then, with
/// `keys`, Ctrl+V for the window in front (Z LAG Dock's panels never take the focus: it's the one the
/// user was typing in). Done on the listener's thread.
pub fn paste(id: u64, plain: bool, keys: bool) {
    post(WM_PUT, WPARAM(id as usize), LPARAM(isize::from(plain) | (isize::from(keys) << 1)));
}

/// Pin item `id`, or unpin it (it then counts as just copied, so the limit doesn't drop it at once).
pub fn pin(id: u64) {
    edit(|items| {
        let Some(i) = items.iter().position(|c| c.id == id) else { return };
        items[i].pinned = !items[i].pinned;
        if !items[i].pinned {
            let c = items.remove(i);
            items.insert(0, c);
        }
    });
}

pub fn remove(id: u64) {
    edit(|items| items.retain(|c| c.id != id));
}

/// Everything but the pinned items.
pub fn clear() {
    edit(|items| items.retain(|c| c.pinned));
}

fn edit(f: impl FnOnce(&mut Vec<Clip>)) {
    let wakes = {
        let mut s = lock();
        f(&mut s.items);
        let keep = s.keep();
        trim(&mut s.items, keep);
        s.wakes()
    };
    changed(wakes);
}

/// After a change from a widget: tell them all (outside the lock) and have the listener write the
/// file (if what it holds changed).
fn changed(wakes: Vec<Wake>) {
    for w in wakes {
        w();
    }
    post(WM_SAVE, WPARAM(0), LPARAM(0));
}

fn post(msg: u32, wp: WPARAM, lp: LPARAM) {
    let h = LISTENER.load(Ordering::Acquire);
    if h != 0 {
        unsafe { _ = PostMessageW(Some(HWND(h as _)), msg, wp, lp) };
    }
}

/* ---------------- pure logic ---------------- */

/// What the panel shows of a text: its first [`PREVIEW`] characters, every run of spaces, tabs
/// and line breaks one space, "…" when there's more.
pub fn preview(text: &str) -> String {
    let mut out = String::new();
    let (mut n, mut gap) = (0, false);
    for ch in text.chars() {
        if ch.is_whitespace() || ch.is_control() {
            gap = true;
            continue;
        }
        if n >= PREVIEW {
            out.push('…');
            break;
        }
        if gap && !out.is_empty() {
            out.push(' ');
            n += 1;
        }
        gap = false;
        out.push(ch);
        n += 1;
    }
    out
}

fn item(c: &Clip) -> Item {
    let (rich, what) = match &c.body {
        Body::Text { text, html, rtf } => (html.is_some() || rtf.is_some(), What::Text(preview(text))),
        Body::Files { paths } => (false, What::Files { first: paths.first().cloned().unwrap_or_default(), more: paths.len().saturating_sub(1) }),
    };
    Item { id: c.id, pinned: c.pinned, rich, what }
}

/// The same content (the formatted versions aside: copying it again from elsewhere is the same item).
fn same(a: &Body, b: &Body) -> bool {
    match (a, b) {
        (Body::Text { text: x, .. }, Body::Text { text: y, .. }) => x == y,
        (Body::Files { paths: x }, Body::Files { paths: y }) => x == y,
        _ => false,
    }
}

/// `body` was copied: on top, with id `id`; already in the list, that item moves to the top with
/// its id instead (a pinned one stays where it is), its formats the new ones. The item's id.
fn add(items: &mut Vec<Clip>, body: Body, id: u64) -> u64 {
    let Some(i) = items.iter().position(|c| same(&c.body, &body)) else {
        items.insert(0, Clip { id, body, pinned: false });
        return id;
    };
    items[i].body = body;
    let id = items[i].id;
    if !items[i].pinned {
        let c = items.remove(i);
        items.insert(0, c);
    }
    id
}

/// Item `id` is used again: on top unless pinned. What it holds.
fn touch(items: &mut Vec<Clip>, id: u64) -> Option<Body> {
    let i = items.iter().position(|c| c.id == id)?;
    if items[i].pinned {
        return Some(items[i].body.clone());
    }
    let c = items.remove(i);
    let body = c.body.clone();
    items.insert(0, c);
    Some(body)
}

/// The `keep` newest unpinned items stay, and every pinned one.
fn trim(items: &mut Vec<Clip>, keep: usize) {
    let mut n = 0;
    items.retain(|c| {
        if c.pinned {
            return true;
        }
        n += 1;
        n <= keep
    });
}

/// The registered formats it looks for (0: couldn't be registered).
#[derive(Clone, Copy, Default)]
struct Marks {
    /// "ExcludeClipboardContentFromMonitorProcessing": keep me out of any history.
    exclude: u32,
    /// "Clipboard Viewer Ignore": the older mark for the same (KeePass and others set both).
    ignore: u32,
    /// "CanIncludeInClipboardHistory": a DWORD, 0 = not in Windows' history (nor in ours).
    history: u32,
    html: u32,
    rtf: u32,
}

/// The copy asks to be left out of histories. `formats`: what's on the clipboard; `history`: the
/// value of `CanIncludeInClipboardHistory`, if it's there.
fn private(formats: &[u32], m: &Marks, history: Option<u32>) -> bool {
    let has = |f: u32| f != 0 && formats.contains(&f);
    has(m.exclude) || has(m.ignore) || history == Some(0)
}

#[derive(Serialize)]
struct DiskOut<'a> {
    items: Vec<&'a Clip>,
}

#[derive(Deserialize, Default)]
struct DiskIn {
    #[serde(default)]
    items: Vec<Clip>,
}

/// The file's content: the pinned items, and the rest while `remember`.
fn to_disk(items: &[Clip], remember: bool) -> String {
    serde_json::to_string(&DiskOut { items: items.iter().filter(|c| remember || c.pinned).collect() }).unwrap_or_default()
}

/// The file's items (ids still 0); a broken file gives none.
fn from_disk(text: &str) -> Vec<Clip> {
    serde_json::from_str::<DiskIn>(text).map(|d| d.items).unwrap_or_default()
}

fn file() -> PathBuf {
    crate::settings::dir().join(FILE)
}

/* ---------------- the listener's thread ---------------- */

fn start() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        _ = thread::Builder::new().name("clipboard".into()).spawn(listen);
    });
}

fn listen() {
    load();
    unsafe {
        let inst = GetModuleHandleW(None).unwrap_or_default();
        let class = WNDCLASSEXW { cbSize: size_of::<WNDCLASSEXW>() as u32, lpfnWndProc: Some(wndproc), hInstance: inst.into(), lpszClassName: w!("ZLagDock_clipboard"), ..Default::default() };
        RegisterClassExW(&class);
        let Ok(h) = CreateWindowExW(WINDOW_EX_STYLE(0), w!("ZLagDock_clipboard"), None, WINDOW_STYLE(0), 0, 0, 0, 0, Some(HWND_MESSAGE), None, Some(inst.into()), None) else { return };
        LISTENER.store(h.0 as isize, Ordering::Release);
        _ = AddClipboardFormatListener(h);
        // What's on the clipboard already is the newest item.
        update(h);
        persist();
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).0 > 0 {
            DispatchMessageW(&m);
        }
    }
}

unsafe extern "system" fn wndproc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_CLIPBOARDUPDATE => update(h),
        WM_SAVE => persist(),
        WM_PUT => put(h, wp.0 as u64, lp.0 & 1 != 0, lp.0 & 2 != 0),
        _ => return unsafe { DefWindowProcW(h, msg, wp, lp) },
    }
    LRESULT(0)
}

/// The file's items under what's there (nothing is captured before this runs): the unpinned ones
/// only while a widget remembers them.
fn load() {
    let text = fs::read_to_string(file()).ok();
    let wakes = {
        let mut s = lock();
        let mut items = text.as_deref().map(from_disk).unwrap_or_default();
        if !s.remember() {
            items.retain(|c| c.pinned);
        }
        for c in &mut items {
            c.id = s.next;
            s.next += 1;
        }
        s.items.extend(items);
        let keep = s.keep();
        trim(&mut s.items, keep);
        // No file yet: nothing to write until there's something to keep.
        s.saved = Some(text.unwrap_or_else(|| to_disk(&[], false)));
        s.wakes()
    };
    for w in wakes {
        w();
    }
}

/// Write the file if what it should hold changed (temp file + rename: never half a file).
fn persist() {
    let json = {
        let mut s = lock();
        let j = to_disk(&s.items, s.remember());
        if s.saved.as_deref() == Some(j.as_str()) {
            return;
        }
        s.saved = Some(j.clone());
        j
    };
    let path = file();
    let tmp = path.with_extension("json.tmp");
    if let Some(dir) = path.parent() {
        _ = fs::create_dir_all(dir);
    }
    if fs::write(&tmp, json.as_bytes()).is_ok() {
        _ = fs::rename(&tmp, &path);
    }
}

/// Something was copied: into the history unless it's Z LAG Dock's own write, private, or of a kind
/// it doesn't keep.
fn update(h: HWND) {
    let seq = unsafe { GetClipboardSequenceNumber() };
    if seq == OWN.load(Ordering::Acquire) || !lock().taking() {
        return;
    }
    let Some(body) = read(h) else { return };
    let wakes = {
        let mut s = lock();
        let id = s.next;
        let got = add(&mut s.items, body, id);
        if got == id {
            s.next += 1;
        }
        let keep = s.keep();
        trim(&mut s.items, keep);
        CUR_ID.store(got, Ordering::Release);
        CUR_SEQ.store(seq, Ordering::Release);
        s.wakes()
    };
    for w in wakes {
        w();
    }
    persist();
}

/// The clipboard, opened for window `h`: another app may hold it for a moment, so it's tried a few
/// times (some half a second in all).
fn open(h: HWND) -> bool {
    for i in 0..10u64 {
        if unsafe { OpenClipboard(Some(h)) }.is_ok() {
            return true;
        }
        thread::sleep(Duration::from_millis(10 + 10 * i));
    }
    false
}

fn marks() -> Marks {
    static M: OnceLock<Marks> = OnceLock::new();
    *M.get_or_init(|| unsafe {
        Marks {
            exclude: RegisterClipboardFormatW(w!("ExcludeClipboardContentFromMonitorProcessing")),
            ignore: RegisterClipboardFormatW(w!("Clipboard Viewer Ignore")),
            history: RegisterClipboardFormatW(w!("CanIncludeInClipboardHistory")),
            html: RegisterClipboardFormatW(w!("HTML Format")),
            rtf: RegisterClipboardFormatW(w!("Rich Text Format")),
        }
    })
}

fn read(h: HWND) -> Option<Body> {
    let m = marks();
    if !open(h) {
        return None;
    }
    let body = unsafe { read_open(&m) };
    unsafe { _ = CloseClipboard() };
    body
}

/// The clipboard's content, while it's open.
unsafe fn read_open(m: &Marks) -> Option<Body> {
    unsafe {
        let mut formats = Vec::new();
        let mut f = 0;
        loop {
            f = EnumClipboardFormats(f);
            if f == 0 || formats.len() >= 512 {
                break;
            }
            formats.push(f);
        }
        let history = if m.history != 0 && formats.contains(&m.history) {
            bytes(m.history, 64).and_then(|b| b.get(..4).map(|x| u32::from_le_bytes([x[0], x[1], x[2], x[3]])))
        } else {
            None
        };
        if private(&formats, m, history) {
            return None;
        }
        // Files first: an app that puts both puts their paths as the text.
        if formats.contains(&CF_HDROP) {
            let drop = HDROP(GetClipboardData(CF_HDROP).ok()?.0);
            let n = DragQueryFileW(drop, u32::MAX, None);
            if n == 0 || n as usize > MAX_FILES {
                return None;
            }
            let mut paths = Vec::new();
            for i in 0..n {
                let len = DragQueryFileW(drop, i, None) as usize;
                let mut buf = vec![0u16; len + 1];
                let got = DragQueryFileW(drop, i, Some(&mut buf)) as usize;
                if got > 0 {
                    paths.push(String::from_utf16_lossy(&buf[..got.min(buf.len())]));
                }
            }
            return (!paths.is_empty()).then_some(Body::Files { paths });
        }
        // Pictures and anything else without a text: not kept.
        if !formats.contains(&CF_UNICODETEXT) {
            return None;
        }
        let raw = bytes(CF_UNICODETEXT, MAX_TEXT)?;
        let units: Vec<u16> = raw.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).take_while(|&u| u != 0).collect();
        let text = String::from_utf16_lossy(&units);
        if text.trim().is_empty() {
            return None;
        }
        let rich = |f: u32| -> Option<String> {
            if f == 0 || !formats.contains(&f) {
                return None;
            }
            let b = bytes(f, MAX_RICH)?;
            let end = b.iter().position(|&x| x == 0).unwrap_or(b.len());
            (end > 0).then(|| String::from_utf8_lossy(&b[..end]).into_owned())
        };
        let (html, rtf) = (rich(m.html), rich(m.rtf));
        Some(Body::Text { text, html, rtf })
    }
}

/// Format `fmt`'s bytes, while the clipboard is open (None: not there, or more than `max`).
unsafe fn bytes(fmt: u32, max: usize) -> Option<Vec<u8>> {
    unsafe {
        let h = GetClipboardData(fmt).ok()?;
        let size = GlobalSize(h.0);
        if size == 0 || size > max {
            return None;
        }
        let p = GlobalLock(h.0);
        if p.is_null() {
            return None;
        }
        let v = std::slice::from_raw_parts(p as *const u8, size).to_vec();
        _ = GlobalUnlock(h.0);
        Some(v)
    }
}

/// Item `id` back on the clipboard (on top of the history), then Ctrl+V (`keys`).
fn put(h: HWND, id: u64, plain: bool, keys: bool) {
    let (body, wakes) = {
        let mut s = lock();
        let Some(body) = touch(&mut s.items, id) else { return };
        (body, s.wakes())
    };
    for w in wakes {
        w();
    }
    persist();
    // Still on the clipboard as it was copied: paste that, with every format the app put.
    let current = !plain && CUR_ID.load(Ordering::Acquire) == id && unsafe { GetClipboardSequenceNumber() } == CUR_SEQ.load(Ordering::Acquire);
    if !current && !write(h, &body, plain, id) {
        return;
    }
    if keys {
        ctrl_v();
    }
}

/// `body` on the clipboard, owned by the listener's window.
fn write(h: HWND, body: &Body, plain: bool, id: u64) -> bool {
    let m = marks();
    if !open(h) {
        return false;
    }
    let ok = unsafe {
        _ = EmptyClipboard();
        let ok = match body {
            Body::Text { text, html, rtf } => {
                let wide: Vec<u8> = text.encode_utf16().chain(Some(0)).flat_map(u16::to_le_bytes).collect();
                let ok = set(CF_UNICODETEXT, &wide);
                if !plain {
                    for (f, x) in [(m.html, html), (m.rtf, rtf)] {
                        if let Some(x) = x
                            && f != 0
                        {
                            let mut b = x.as_bytes().to_vec();
                            b.push(0);
                            set(f, &b);
                        }
                    }
                }
                ok
            }
            // DROPFILES, then the paths: wide, each 0-ended, one more 0 at the end (as Explorer's
            // Copy puts them: Paste in Explorer copies the files).
            Body::Files { paths } => {
                let head = size_of::<DROPFILES>();
                let df = DROPFILES { pFiles: head as u32, fWide: true.into(), ..Default::default() };
                let mut data = std::slice::from_raw_parts(&df as *const DROPFILES as *const u8, head).to_vec();
                data.extend(paths.iter().flat_map(|p| p.encode_utf16().chain(Some(0))).chain(Some(0)).flat_map(u16::to_le_bytes));
                set(CF_HDROP, &data)
            }
        };
        _ = CloseClipboard();
        ok
    };
    let seq = unsafe { GetClipboardSequenceNumber() };
    OWN.store(seq, Ordering::Release);
    CUR_SEQ.store(seq, Ordering::Release);
    // Its plain text only: pasting it again normally must write the formats back.
    CUR_ID.store(if plain { 0 } else { id }, Ordering::Release);
    ok
}

/// One format's bytes onto the open clipboard (which owns the memory once that works).
unsafe fn set(fmt: u32, data: &[u8]) -> bool {
    unsafe {
        let mem = GlobalAlloc(GMEM_MOVEABLE, data.len().max(1));
        if mem.is_null() {
            return false;
        }
        let p = GlobalLock(mem);
        if p.is_null() {
            _ = GlobalFree(mem);
            return false;
        }
        std::ptr::copy_nonoverlapping(data.as_ptr(), p as *mut u8, data.len());
        _ = GlobalUnlock(mem);
        if SetClipboardData(fmt, Some(HANDLE(mem))).is_err() {
            _ = GlobalFree(mem);
            return false;
        }
        true
    }
}

/// Ctrl+V as typed, in one `SendInput` (marked as Z LAG Dock's: the Win key hook lets it through). An
/// app running as administrator doesn't take it from Z LAG Dock (Windows' UIPI): the item is on the
/// clipboard anyway.
fn ctrl_v() {
    let ev = |vk: VIRTUAL_KEY, up: bool| {
        let f = if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) };
        let scan = unsafe { MapVirtualKeyW(vk.0 as u32, MAPVK_VK_TO_VSC) } as u16;
        INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, wScan: scan, dwFlags: f, dwExtraInfo: crate::shell::apps::SENT, ..Default::default() } } }
    };
    let v = VIRTUAL_KEY(u16::from(b'V'));
    let seq = [ev(VK_CONTROL, false), ev(v, false), ev(v, true), ev(VK_CONTROL, true)];
    unsafe { SendInput(&seq, size_of::<INPUT>() as i32) };
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(t: &str) -> Body {
        Body::Text { text: t.into(), html: None, rtf: None }
    }

    fn ids(items: &[Clip]) -> Vec<u64> {
        items.iter().map(|c| c.id).collect()
    }

    #[test]
    fn dedupe() {
        let mut v = Vec::new();
        assert_eq!(add(&mut v, text("Hola mundo"), 1), 1);
        assert_eq!(add(&mut v, text("ACME"), 2), 2);
        // Copied again (now formatted): moves up with its id, its formats the new ones.
        let rich = Body::Text { text: "Hola mundo".into(), html: Some("<b>Hola mundo</b>".into()), rtf: None };
        assert_eq!(add(&mut v, rich.clone(), 3), 1);
        assert_eq!(ids(&v), [1, 2]);
        assert_eq!(v[0].body, rich);
        // Files and a text with the same words aren't the same.
        assert_eq!(add(&mut v, Body::Files { paths: vec![r"C:\Demo\ACME".into()] }, 4), 4);
        assert_eq!(add(&mut v, text(r"C:\Demo\ACME"), 5), 5);
        assert_eq!(ids(&v), [5, 4, 1, 2]);
        // A pinned one stays where it is.
        v[3].pinned = true;
        assert_eq!(add(&mut v, text("ACME"), 6), 2);
        assert_eq!(ids(&v), [5, 4, 1, 2]);
        // Used again from the list: on top (a pinned one doesn't move).
        assert_eq!(touch(&mut v, 1), Some(rich));
        assert_eq!(ids(&v), [1, 5, 4, 2]);
        assert!(touch(&mut v, 2).is_some() && touch(&mut v, 99).is_none());
        assert_eq!(ids(&v), [1, 5, 4, 2]);
    }

    #[test]
    fn trimming() {
        let mut v: Vec<Clip> = (1..=6).map(|i| Clip { id: i, body: text(&i.to_string()), pinned: i == 2 || i == 6 }).collect();
        trim(&mut v, 2);
        // The two newest unpinned, and every pinned one, in place.
        assert_eq!(ids(&v), [1, 2, 3, 6]);
        trim(&mut v, 0);
        assert_eq!(ids(&v), [2, 6]);
    }

    #[test]
    fn privacy() {
        let m = Marks { exclude: 0xC100, ignore: 0xC101, history: 0xC102, html: 0xC103, rtf: 0xC104 };
        assert!(!private(&[CF_UNICODETEXT, 0xC103], &m, None));
        assert!(private(&[CF_UNICODETEXT, 0xC100], &m, None));
        assert!(private(&[CF_UNICODETEXT, 0xC101], &m, None));
        // CanIncludeInClipboardHistory: 0 leaves it out, 1 lets it in.
        assert!(private(&[CF_UNICODETEXT, 0xC102], &m, Some(0)));
        assert!(!private(&[CF_UNICODETEXT, 0xC102], &m, Some(1)));
        // A format that couldn't be registered (0) matches nothing.
        assert!(!private(&[0, CF_UNICODETEXT], &Marks::default(), None));
    }

    #[test]
    fn previews() {
        assert_eq!(preview("  Hola\r\n\tmundo  "), "Hola mundo");
        let long = "a".repeat(PREVIEW + 5);
        let p = preview(&long);
        assert_eq!(p.chars().count(), PREVIEW + 1);
        assert!(p.ends_with('…'));
        let i = item(&Clip { id: 7, body: Body::Files { paths: vec![r"C:\Demo\a.txt".into(), r"C:\Demo\b.txt".into()] }, pinned: true });
        assert_eq!(i, Item { id: 7, pinned: true, rich: false, what: What::Files { first: r"C:\Demo\a.txt".into(), more: 1 } });
    }

    #[test]
    fn disk_round_trip() {
        let v = vec![
            Clip { id: 1, body: Body::Text { text: "Hola mundo".into(), html: Some("<i>Hola</i>".into()), rtf: Some(r"{\rtf1 Hola}".into()) }, pinned: true },
            Clip { id: 2, body: text("ACME"), pinned: false },
            Clip { id: 3, body: Body::Files { paths: vec![r"C:\Demo\Presupuesto ACME.xlsx".into()] }, pinned: false },
        ];
        // Not remembering: the pinned ones only.
        let back = from_disk(&to_disk(&v, false));
        assert_eq!(back.len(), 1);
        assert_eq!((back[0].id, &back[0].body, back[0].pinned), (0, &v[0].body, true));
        let back = from_disk(&to_disk(&v, true));
        assert_eq!(back.iter().map(|c| (&c.body, c.pinned)).collect::<Vec<_>>(), v.iter().map(|c| (&c.body, c.pinned)).collect::<Vec<_>>());
        // A broken or empty file: nothing.
        assert!(from_disk("{").is_empty() && from_disk("{}").is_empty());
    }
}
