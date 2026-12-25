//! Window previews and peek.
//!
//! Hovering an app tile with windows for `previewDelay` ms opens one `Layered` popup over it
//! ([`PreviewUi`]: the box, headers and close buttons) with a live DWM thumbnail per window,
//! registered on the popup's own HWND: DWM composes thumbnails on top of whatever the destination
//! window shows, a per-pixel-alpha layered one included, so no second window or child is needed.
//! Moving to another tile swaps the content at once; leaving both the tile and the popup closes it
//! after a short grace. Hovering a card peeks (`settings.peek`): a click-through window under the
//! popup dims that monitor and shows the window full size where it is.
//!
//! An app in a folder's panel (folder.rs) has them too ([`Preview::hover_panel`]): beside the panel,
//! so they don't cover its other apps.
//!
//! Under the cards, an app with a media session (Spotify, a browser playing a video) gets its
//! previous / play-pause / next buttons (`previewMedia`), and an app with sound its volume mixer row
//! (`previewVolume`): the speaker mutes it, the slider and the wheel (anywhere on the popup, or on
//! the app's icon while it's open) set it, and Space plays or pauses while the pointer
//! is on the popup (keyhook.rs). Both are the app's, not a
//! window's (Windows doesn't say which window plays). They're read on a worker thread (WinRT and
//! COM block) when the pointer comes onto the tile, so they are usually known by the time the popup
//! opens; the last reading of each app is kept, so the popup opens at its final size, and grows or
//! shrinks only when that changed. Read again after a button and on `Event::Media`; never polled.
//!
//! A drag (a file, text from a browser) held over the bar does what it does on Windows' taskbar, so
//! it can go on into a window that was behind: held on an app tile ([`Preview::drag_hover`]) the
//! previews open as on hover, and an app with one window (or with previews off) brings it up; held
//! on a card, that card's window comes up; held on "show desktop", the desktop. Nothing is dropped
//! on the popup (it only hears the drag), and no peek covers the window just brought up.
//!
//! Event driven: the dock's hover actions, the popup's mouse messages and one-shot timers. Closed,
//! nothing of it exists (windows, thumbnails, running timers) but the idle worker thread.
use crate::apps::Apps;
use crate::bar::dock::{Dock, Held};
use crate::platform::{self, Button, Layered, Msg};
use crate::ui::{PeekUi, PreviewCard, PreviewUi};
use crate::widgets::Inbox;
use zlagdock_core::media::now_playing::{self as np, AppMedia, MediaAction};
use zlagdock_core::media::volume;
use zlagdock_core::shell::apps as core;
use zlagdock_core::settings::{Position, Settings};
use slint::{ComponentHandle, ModelRc, Timer, TimerMode, VecModel};
use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HWND, POINT, RECT, SIZE};
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow};
use windows::Win32::UI::WindowsAndMessaging::{GetWindowPlacement, GetWindowRect, IsIconic, WINDOWPLACEMENT};

// Logical px, the numbers of the preview page's CSS.
/// Window margin around the box, for its shadow.
const PAD: f32 = 16.0;
/// Widest thumbnail.
const CARD_W: f32 = 220.0;
/// A card's side padding, the space between cards, the box's border + padding.
const SIDE: f32 = 6.0;
const GAP: f32 = 2.0;
const EDGE: f32 = 5.0;
/// Card top padding + header + its margin, and the bottom padding.
const HEAD: f32 = 30.0;
const FOOT: f32 = 6.0;
/// Space between the icon and the box.
const LIFT: f32 = 8.0;
/// Grace to cross from the icon to the previews, and after leaving the previews.
const GRACE_DOCK: u64 = 350;
const GRACE_POP: u64 = 300;
/// Hover on another app of a folder's panel before the open previews switch to it: the way to them
/// goes over the panel's other apps.
const SWITCH_MS: u64 = 200;
/// Hover on a card before the first peek.
const PEEK_MS: u64 = 400;
/// A drag held on an app tile or "show desktop", or on a card, before it brings that up.
const HOLD_MS: u64 = 600;
const HOLD_CARD_MS: u64 = 400;
// The rows under the cards (preview.slint draws them with the same numbers): the transport row
// (three 40 × 32 buttons 4 apart, 2 px down, centred) and the volume row (a 32 × 28 speaker, the
// slider's track from 38 px in to 48 px before the end, where the number goes, 8 px in). Their span is the
// box's content, at most `ROWS_W`, centred.
const MEDIA_H: f32 = 36.0;
const VOL_H: f32 = 32.0;
const ROWS_W: f32 = 300.0;
const BTN_W: f32 = 40.0;
const BTN_GAP: f32 = 4.0;
/// Volume per wheel notch over the popup (Windows' own step).
const WHEEL_STEP: f32 = 0.02;
/// After the user moved an app's volume, readings taken before it don't move the slider back.
const VOL_HOLD: Duration = Duration::from_millis(800);
/// A player updates its session a moment after a command: read it again after this.
const AFTER_CMD: Duration = Duration::from_millis(300);

struct Layout {
    /// Thumbnail width (the card is 12 px wider).
    cw: f32,
    thumbs: Vec<f32>,
    tallest: f32,
    /// Window width.
    w: f32,
    /// The rows under the cards that show.
    media: bool,
    vol: bool,
}

/// A control of the rows under the cards; its index is preview.slint's `ctl-hot`.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Ctl {
    Prev,
    Toggle,
    Next,
    Mute,
    Slider,
}

/// Card sizes for windows of these aspects (w / h) on a monitor `mon_w` logical px wide, with
/// the transport (`media`) and volume (`vol`) rows under them.
fn layout(aspects: &[f32], mon_w: f32, media: bool, vol: bool) -> Layout {
    let n = aspects.len().max(1) as f32;
    // Narrower cards when many windows wouldn't fit across the monitor.
    let cw = CARD_W.min((mon_w - 2.0 * PAD - 16.0) / n - 14.0).max(40.0).floor();
    // Boxes shaped like their window, so the thumbnail fills them (tall ones capped).
    let thumbs: Vec<f32> = aspects.iter().map(|a| (cw / a).max(50.0).min(cw * 1.1).round()).collect();
    let tallest = thumbs.iter().copied().fold(0.0, f32::max);
    Layout { cw, w: 2.0 * (PAD + EDGE) + n * (cw + 2.0 * SIDE) + (n - 1.0) * GAP, tallest, thumbs, media, vol }
}

impl Layout {
    fn card_x(&self, i: usize) -> f32 {
        PAD + EDGE + i as f32 * (self.cw + 2.0 * SIDE + GAP)
    }
    fn card_h(&self) -> f32 {
        HEAD + self.tallest + FOOT
    }
    /// Window height.
    fn h(&self) -> f32 {
        let rows = if self.media { MEDIA_H } else { 0.0 } + if self.vol { VOL_H } else { 0.0 };
        2.0 * (PAD + EDGE) + self.card_h() + rows
    }
    /// The rows' span (x, width) and the tops of the transport and volume rows (None: not shown).
    fn rows(&self) -> (f32, f32, Option<f32>, Option<f32>) {
        let inner = self.w - 2.0 * (PAD + EDGE);
        let w = inner.min(ROWS_W);
        let top = PAD + EDGE + self.card_h();
        let vol = top + if self.media { MEDIA_H } else { 0.0 };
        (PAD + EDGE + (inner - w) / 2.0, w, self.media.then_some(top), self.vol.then_some(vol))
    }
    /// The volume slider's track: x, width.
    fn track(&self) -> (f32, f32) {
        let (x, w, ..) = self.rows();
        (x + 38.0, w - 86.0)
    }
    /// The volume for a pointer at `x`: the knob's centre travels 7 px in from each end.
    fn slider_value(&self, x: f32) -> f32 {
        let (tx, tw) = self.track();
        ((x - tx - 7.0) / (tw - 14.0).max(1.0)).clamp(0.0, 1.0)
    }
    /// The control under logical (x, y).
    fn ctl(&self, x: f32, y: f32) -> Option<Ctl> {
        let (rx, rw, media, vol) = self.rows();
        if let Some(my) = media
            && (my + 2.0..my + 34.0).contains(&y)
        {
            let x0 = rx + (rw - 3.0 * BTN_W - 2.0 * BTN_GAP) / 2.0;
            let i = ((x - x0) / (BTN_W + BTN_GAP)).floor();
            if (0.0..3.0).contains(&i) && x - x0 - i * (BTN_W + BTN_GAP) < BTN_W {
                return Some([Ctl::Prev, Ctl::Toggle, Ctl::Next][i as usize]);
            }
        }
        if let Some(vy) = vol
            && (vy + 2.0..vy + VOL_H - 2.0).contains(&y)
        {
            if (rx..rx + 32.0).contains(&x) {
                return Some(Ctl::Mute);
            }
            // The knob reaches a little past the track's ends.
            let (tx, tw) = self.track();
            if (tx - 4.0..tx + tw + 4.0).contains(&x) {
                return Some(Ctl::Slider);
            }
        }
        None
    }
    /// (card, on its close button) under logical (x, y).
    fn hit(&self, x: f32, y: f32) -> Option<(usize, bool)> {
        let top = PAD + EDGE;
        if y < top || y >= top + self.card_h() {
            return None;
        }
        let w = self.cw + 2.0 * SIDE;
        let i = (0..self.thumbs.len()).find(|&i| x >= self.card_x(i) && x < self.card_x(i) + w)?;
        let (rx, ry) = (x - self.card_x(i), y - top);
        Some((i, rx >= w - 28.0 && rx < w - 6.0 && (4.0..26.0).contains(&ry)))
    }
}

/// Window position over the anchor (under it on a top dock, beside it on one at the left or
/// right edge): centred on it, inside the monitor. `at`: centre of the icon and the edge of it the
/// previews stand on; all physical px.
fn position(at: POINT, size: SIZE, pad: i32, edge: Position, mon: RECT) -> POINT {
    let clamp_x = |x: i32| x.clamp(mon.left, (mon.right - size.cx).max(mon.left));
    let clamp_y = |y: i32| y.clamp(mon.top, (mon.bottom - size.cy).max(mon.top));
    match edge {
        Position::Bottom => POINT { x: clamp_x(at.x - size.cx / 2), y: clamp_y(at.y - size.cy + pad) },
        Position::Top => POINT { x: clamp_x(at.x - size.cx / 2), y: clamp_y(at.y - pad) },
        Position::Left => POINT { x: clamp_x(at.x - pad), y: clamp_y(at.y - size.cy / 2) },
        Position::Right => POINT { x: clamp_x(at.x - size.cx + pad), y: clamp_y(at.y - size.cy / 2) },
    }
}

/// Window position for an app of a folder's panel: beyond the panel, where the bar's previews would
/// stand on the bar; without room there, at the panel's right, else at its left. `lift`: the space
/// between them; the rest as [`position`].
fn beside(s: &Spot, lift: i32, size: SIZE, pad: i32, edge: Position, mon: RECT) -> POINT {
    let b = s.panel;
    let stand = |e: Position| {
        let at = match e {
            Position::Bottom => POINT { x: s.at.x, y: b.top - lift },
            Position::Top => POINT { x: s.at.x, y: b.bottom + lift },
            Position::Left => POINT { x: b.right + lift, y: s.at.y },
            Position::Right => POINT { x: b.left - lift, y: s.at.y },
        };
        position(at, size, pad, e, mon)
    };
    let clear = |p: &POINT| p.x + pad >= b.right || p.x + size.cx - pad <= b.left || p.y + pad >= b.bottom || p.y + size.cy - pad <= b.top;
    let first = stand(edge);
    if clear(&first) {
        return first;
    }
    [stand(Position::Left), stand(Position::Right)].into_iter().find(clear).unwrap_or(first)
}

/// A registered DWM thumbnail, unregistered on drop.
pub(super) struct Thumb(isize);

impl Thumb {
    /// `src`'s live picture into `dest`'s rect `r` ([`Thumb::place`]).
    pub(super) fn new(dest: HWND, src: isize, r: RECT, fit: bool) -> Option<Thumb> {
        let t = Thumb(unsafe { DwmRegisterThumbnail(dest, HWND(src as _)).ok()? });
        t.place(r, fit, 1.0).then_some(t)
    }

    /// The picture in rect `r` (physical px in its window); `fit` keeps its aspect.
    pub(super) fn place(&self, r: RECT, fit: bool, opacity: f32) -> bool {
        self.cut(r, fit, opacity, None)
    }

    /// The same, only what's of it inside `shown`.
    pub(super) fn cut(&self, mut r: RECT, fit: bool, opacity: f32, shown: Option<RECT>) -> bool {
        let t = self;
        unsafe {
            if fit {
                let s = DwmQueryThumbnailSourceSize(t.0).unwrap_or_default();
                let (sw, sh) = (s.cx.max(1) as f32, s.cy.max(1) as f32);
                let (bw, bh) = ((r.right - r.left) as f32, (r.bottom - r.top) as f32);
                let k = (bw / sw).min(bh / sh);
                let (l, tp) = (r.left as f32 + (bw - sw * k) / 2.0, r.top as f32 + (bh - sh * k) / 2.0);
                r = RECT { left: l.round() as i32, top: tp.round() as i32, right: (l + sw * k).round() as i32, bottom: (tp + sh * k).round() as i32 };
            }
            else {
                // Full size, as the window is: the picture's own size (its rect can differ from it,
                // e.g. a minimized window's), centred on that rect, so it is never stretched.
                let s = DwmQueryThumbnailSourceSize(t.0).unwrap_or_default();
                if s.cx > 0 && s.cy > 0 {
                    let (cx, cy) = ((r.left + r.right) / 2, (r.top + r.bottom) / 2);
                    r = RECT { left: cx - s.cx / 2, top: cy - s.cy / 2, right: cx - s.cx / 2 + s.cx, bottom: cy - s.cy / 2 + s.cy };
                }
            }
            let mut props = DWM_THUMBNAIL_PROPERTIES {
                dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_VISIBLE | DWM_TNP_OPACITY | DWM_TNP_SOURCECLIENTAREAONLY,
                rcDestination: r,
                opacity: (opacity * 255.0) as u8,
                fVisible: true.into(),
                fSourceClientAreaOnly: false.into(),
                ..Default::default()
            };
            if let Some(c) = shown {
                let d = RECT { left: r.left.max(c.left), top: r.top.max(c.top), right: r.right.min(c.right), bottom: r.bottom.min(c.bottom) };
                let s = DwmQueryThumbnailSourceSize(t.0).unwrap_or_default();
                let part = |v: i32, from: i32, to: i32, whole: i32| ((v - from) as f32 / (to - from).max(1) as f32 * whole as f32).round() as i32;
                props.dwFlags |= DWM_TNP_RECTSOURCE;
                props.rcDestination = d;
                props.rcSource = RECT { left: part(d.left, r.left, r.right, s.cx), top: part(d.top, r.top, r.bottom, s.cy), right: part(d.right, r.left, r.right, s.cx), bottom: part(d.bottom, r.top, r.bottom, s.cy) };
                props.fVisible = (d.left < d.right && d.top < d.bottom).into();
            }
            DwmUpdateThumbnailProperties(t.0, &props).is_ok()
        }
    }
}

impl Drop for Thumb {
    fn drop(&mut self) {
        unsafe { _ = DwmUnregisterThumbnail(self.0) };
    }
}

/// A window's rect on screen (its restored one while minimized).
pub(super) fn window_rect(h: isize) -> RECT {
    let h = HWND(h as _);
    let mut r = RECT::default();
    unsafe {
        if IsIconic(h).as_bool() {
            let mut wp = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
            _ = GetWindowPlacement(h, &mut wp);
            r = wp.rcNormalPosition;
            // Restoring to maximized (WPF_RESTORETOMAXIMIZED): it comes back filling its monitor's work
            // area, not at that restored size.
            if wp.flags.0 & 2 != 0 {
                let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
                if windows::Win32::Graphics::Gdi::GetMonitorInfoW(windows::Win32::Graphics::Gdi::MonitorFromRect(&r, windows::Win32::Graphics::Gdi::MONITOR_DEFAULTTONEAREST), &mut mi).as_bool() {
                    r = mi.rcWork;
                }
            }
        } else {
            _ = GetWindowRect(h, &mut r);
        }
    }
    r
}

/// What the rows under the cards show for an app.
#[derive(Clone, Default, PartialEq)]
struct Live {
    media: Option<AppMedia>,
    /// Its volume mixer row: (the name `volume::sound_set` takes, volume, muted).
    vol: Option<(String, f32, bool)>,
}

/// A reading to take: app `app` (its key), whose windows are `hwnds`.
#[derive(Clone)]
struct Ask {
    app: String,
    hwnds: Vec<isize>,
    media: bool,
    vol: bool,
}

enum Job {
    Read(Ask),
    /// A transport command to that session, then read that app again.
    Media(String, MediaAction, Ask),
    Volume { name: String, volume: Option<f32>, muted: Option<bool> },
}

struct Worker {
    tx: Sender<Job>,
    inbox: Inbox<(String, Live)>,
}

fn send(w: &Option<Worker>, j: Job) {
    if let Some(w) = w {
        _ = w.tx.send(j);
    }
}

/// The app's media session (a playing one first) and its volume mixer row.
fn read(a: &Ask) -> Live {
    let mut exes: Vec<String> = a.hwnds.iter().filter_map(|&h| core::exe_path(HWND(h as _))).collect();
    exes.dedup();
    let media = a.media.then(|| {
        // "": a packaged app's session matches by its AUMID alone.
        let mine: Vec<AppMedia> = np::app_sessions().into_iter().filter(|m| exes.iter().map(String::as_str).chain([""]).any(|e| np::source_matches(&m.source, &a.app, e))).collect();
        mine.iter().find(|m| m.playing).or(mine.first()).cloned()
    });
    Live { media: media.flatten(), vol: if a.vol { volume::app_level(&exes) } else { None } }
}

/// The worker thread: commands in order, a burst's volumes merged, one reading per burst.
fn worker(rx: Receiver<Job>, inbox: Inbox<(String, Live)>) {
    while let Ok(first) = rx.recv() {
        let mut jobs = vec![first];
        jobs.extend(rx.try_iter());
        let (mut ask, mut acted) = (None, false);
        let mut vols: Vec<(String, Option<f32>, Option<bool>)> = Vec::new();
        for j in jobs {
            match j {
                Job::Read(a) => ask = Some(a),
                Job::Media(src, action, a) => {
                    _ = np::app_control(&src, action);
                    (ask, acted) = (Some(a), true);
                }
                Job::Volume { name, volume, muted } => match vols.iter_mut().find(|v| v.0 == name) {
                    Some(v) => (v.1, v.2) = (volume.or(v.1), muted.or(v.2)),
                    None => vols.push((name, volume, muted)),
                },
            }
        }
        for (name, v, m) in vols {
            volume::sound_set(volume::Target::Output, Some(name), v, m);
        }
        if let Some(a) = ask {
            if acted {
                std::thread::sleep(AFTER_CMD);
            }
            inbox.put((a.app.clone(), read(&a)));
        }
    }
}

/// An app of a folder's panel on screen (physical px): its icon's centre, the panel's box.
#[derive(Clone, Copy, PartialEq)]
pub struct Spot {
    pub at: POINT,
    pub panel: RECT,
}

/// The tile the pointer asked about: its dock and app, and where it is in a folder's panel (None: on
/// the bar).
#[derive(Clone, PartialEq)]
struct Target {
    dock: HWND,
    key: String,
    app: Rc<str>,
    spot: Option<Spot>,
}

impl Target {
    /// Its windows (hwnd, title), in the order of its cards (by HWND, as a tile's).
    fn wins(&self, apps: &Apps) -> Vec<(isize, String)> {
        if self.spot.is_some() {
            let mut w = apps.wins_of(&self.key, &self.app);
            w.sort_by_key(|w| w.0);
            return w;
        }
        apps.view(&self.key).iter().find(|t| t.app == self.app).map(|t| t.wins.iter().map(|w| (w.hwnd, w.title.clone())).collect()).unwrap_or_default()
    }
}

/// A monitor dimmed under a popup. Field order: the thumbnail is unregistered while its window
/// still exists.
pub(super) struct Peek {
    hwnd: isize,
    _thumb: Option<Thumb>,
    pub(super) ui: PeekUi,
    pub(super) layer: Layered,
    /// Coming or going, since when, from how much of it (0-1).
    shown: bool,
    since: Instant,
    from: f32,
}

impl Peek {
    /// Monitor `m` dimmed under window `under`, fading in (`fresh`) or at once.
    pub(super) fn new(m: RECT, under: HWND, fresh: bool) -> Peek {
        let (ui, win) = platform::create(|| PeekUi::new().unwrap());
        ui.show().unwrap();
        let mut layer = Layered::new(win);
        layer.click_through();
        layer.place(POINT { x: m.left, y: m.top }, SIZE { cx: m.right - m.left, cy: m.bottom - m.top }, 1.0);
        layer.set_alpha(if fresh { 0 } else { 255 });
        layer.render();
        layer.show_under(under);
        Peek { hwnd: 0, _thumb: None, ui, layer, shown: true, since: Instant::now(), from: if fresh { 0.0 } else { 1.0 } }
    }

    /// Fade out from where it is.
    pub(super) fn hide(&mut self) {
        (self.from, self.shown, self.since) = (self.at(), false, Instant::now());
    }

    /// How much of it shows now (ease-out).
    fn at(&self) -> f32 {
        let left = 1.0 - (self.since.elapsed().as_secs_f32() / 0.18).min(1.0);
        let to = self.shown as i32 as f32;
        to + (self.from - to) * left * left
    }

    pub(super) fn frame(&mut self) {
        self.layer.set_alpha((self.at() * 255.0).round() as u8);
        self.layer.render();
    }

    pub(super) fn animating(&self) -> bool {
        self.layer.alpha != if self.shown { 255 } else { 0 }
    }
}

struct Popup {
    of: Target,
    /// (hwnd, title), one card each.
    wins: Vec<(isize, String)>,
    lay: Layout,
    /// The rows wanted (`previewMedia`, `previewVolume`) and what they show.
    want: (bool, bool),
    live: Live,
    ctl_hot: Option<Ctl>,
    /// The control the left button went down on; dragging the slider.
    ctl_down: Option<Ctl>,
    drag: bool,
    /// When the user last moved the volume here.
    vol_set: Option<Instant>,
    // Before the layer, like `Peek`.
    thumbs: Vec<Thumb>,
    ui: PreviewUi,
    layer: Layered,
    anchor: POINT,
    mon: RECT,
    edge: Position,
    hz: u32,
    hot: Option<(usize, bool)>,
    /// What the left button went down on.
    down: Option<(usize, bool)>,
    fresh: bool,
}

#[derive(Default)]
struct Flags {
    open: Cell<bool>,
    close: Cell<bool>,
    peek: Cell<bool>,
    hold: Cell<bool>,
}

/// What a drag held still brings up when `hold_t` fires.
#[derive(Clone, Copy)]
enum Hold {
    Window(isize),
    Desktop,
}

#[derive(Default)]
pub struct Preview {
    peek: Option<Peek>,
    pop: Option<Popup>,
    /// Started on the first reading (never with both rows off).
    worker: Option<Worker>,
    /// The last reading of each app (key): a popup opens at its final size.
    seen: HashMap<String, Live>,
    /// The tile whose previews open when `open_t` fires.
    pending: Option<Target>,
    /// The window `peek_t` will show.
    peek_next: isize,
    /// What `hold_t` brings up.
    hold: Option<Hold>,
    /// The pointer is on the popup.
    inside: bool,
    /// The last app the pointer was on is a folder panel's, not a dock's: only the window it's on
    /// says that it left (the other's leave may come after).
    on_panel: bool,
    flags: Rc<Flags>,
    open_t: Timer,
    close_t: Timer,
    peek_t: Timer,
    hold_t: Timer,
}

/// (Re)start one-shot `t`: it raises its flag, which `frame` acts on.
fn after(t: &Timer, ms: u64, flags: &Rc<Flags>, which: fn(&Flags) -> &Cell<bool>) {
    let f = flags.clone();
    which(&f).set(false);
    t.start(TimerMode::SingleShot, Duration::from_millis(ms), move || which(&f).set(true));
}

fn cancel(t: &Timer, flag: &Cell<bool>) {
    t.stop();
    flag.set(false);
}

impl Preview {
    /// The pointer is over app tile `i` of dock `d` now (None: over no tile / left the dock).
    pub fn hover(&mut self, apps: &Apps, s: &Settings, d: &Dock, i: Option<usize>) {
        let tile = i.and_then(|i| apps.view(&d.mon.key).get(i)).filter(|t| s.previews && !t.wins.is_empty() && !t.leaving && !t.is_folder()); // a folder opens instead
        let on = tile.map(|t| (Target { dock: d.hwnd(), key: d.mon.key.clone(), app: t.app.clone(), spot: None }, t.wins.iter().map(|w| w.hwnd).collect()));
        if on.is_some() || !self.on_panel {
            self.over(s, on);
        }
    }

    /// The pointer is over an app of the folder panel over dock `d` now (its key, its windows, where
    /// it is), or over none of them.
    pub fn hover_panel(&mut self, s: &Settings, d: &Dock, on: Option<(String, Vec<isize>, Spot)>) {
        let on = on.filter(|(_, wins, _)| s.previews && !wins.is_empty()).map(|(app, wins, spot)| (Target { dock: d.hwnd(), key: d.mon.key.clone(), app: app.as_str().into(), spot: Some(spot) }, wins));
        if on.is_some() || self.on_panel {
            self.over(s, on);
        }
    }

    /// The pointer is over that app, with these windows (None: over none).
    fn over(&mut self, s: &Settings, on: Option<(Target, Vec<isize>)>) {
        cancel(&self.open_t, &self.flags.open);
        self.pending = None;
        let Some((target, hwnds)) = on else {
            if self.pop.is_some() {
                after(&self.close_t, GRACE_DOCK, &self.flags, |f| &f.close);
            }
            return;
        };
        self.on_panel = target.spot.is_some();
        cancel(&self.close_t, &self.flags.close);
        if self.pop.as_ref().is_some_and(|p| p.of == target) {
            return;
        }
        self.ask(s, &target.app, hwnds);
        self.pending = Some(target);
        if self.pop.is_none() {
            after(&self.open_t, s.preview_delay.max(0.0) as u64, &self.flags, |f| &f.open);
        } else if self.on_panel {
            after(&self.open_t, SWITCH_MS, &self.flags, |f| &f.open);
        } else {
            self.flags.open.set(true); // once up, moving to another icon switches at once
        }
    }

    /// The previews of an app of a folder's panel are up, or about to be.
    pub fn of_panel(&self) -> bool {
        self.pop.iter().map(|p| &p.of).chain(self.pending.iter()).any(|t| t.spot.is_some())
    }

    /// A drag over dock `d` moved onto app tile `i`, onto "show desktop", or off them. The previews
    /// follow it as they follow the pointer; held there (`HOLD_MS`) it brings up the app's window,
    /// with one (or with previews off: its front-most one; with several the cards choose, `msg`),
    /// or the desktop.
    pub fn drag_hover(&mut self, apps: &Apps, s: &Settings, d: &Dock, on: Option<Held>) {
        self.unhold();
        let app = match on {
            Some(Held::App(i)) => Some(i),
            _ => None,
        };
        self.hover(apps, s, d, app);
        self.hold = match on {
            Some(Held::Desktop) => Some(Hold::Desktop),
            Some(Held::App(i)) => {
                let t = apps.view(&d.mon.key).get(i).filter(|t| !t.leaving && !t.is_folder() && (t.wins.len() == 1 || (!s.previews && !t.wins.is_empty())));
                t.map(|t| Hold::Window(if t.wins.iter().any(|w| w.hwnd == t.recent) { t.recent } else { t.wins[0].hwnd }))
            }
            None => None,
        };
        if self.hold.is_some() {
            after(&self.hold_t, HOLD_MS, &self.flags, |f| &f.hold);
        }
    }

    /// A drag held somewhere brings nothing up any more.
    fn unhold(&mut self) {
        cancel(&self.hold_t, &self.flags.hold);
        self.hold = None;
    }

    /// Read app `app`'s rows (as the settings want them) on the worker.
    fn ask(&mut self, s: &Settings, app: &str, hwnds: Vec<isize>) {
        if !s.previews || !(s.preview_media || s.preview_volume) {
            return;
        }
        let w = self.worker.get_or_insert_with(|| {
            let (tx, rx) = channel();
            let inbox = Inbox::new();
            let i = inbox.clone();
            std::thread::spawn(move || worker(rx, i));
            Worker { tx, inbox }
        });
        _ = w.tx.send(Job::Read(Ask { app: app.into(), hwnds, media: s.preview_media, vol: s.preview_volume }));
    }

    /// A media session changed: the open popup's buttons read again.
    pub fn media_changed(&mut self, s: &Settings) {
        if let Some(p) = &self.pop {
            let (app, hwnds) = (p.of.app.to_string(), p.hwnds());
            self.ask(s, &app, hwnds);
        }
    }

    /// The pointer left the popup (or let go of the slider outside it).
    fn left(&mut self) {
        let Some(p) = &mut self.pop else { return };
        self.inside = false;
        p.down = None;
        p.set_hot(None);
        p.set_ctl(None, None);
        self.stop_peek();
        after(&self.close_t, GRACE_POP, &self.flags, |f| &f.close);
    }

    /// A click on control `c` of the rows.
    fn act(&mut self, c: Ctl) {
        let Some(p) = &mut self.pop else { return };
        match c {
            Ctl::Prev | Ctl::Toggle | Ctl::Next => {
                let Some(m) = &mut p.live.media else { return };
                let (ok, action) = match c {
                    Ctl::Prev => (m.prev, MediaAction::Previous),
                    Ctl::Toggle => (m.toggle, MediaAction::PlayPause),
                    _ => (m.next, MediaAction::Next),
                };
                if !ok {
                    return;
                }
                if c == Ctl::Toggle {
                    m.playing = !m.playing; // at once; the reading after the command confirms it
                }
                let src = m.source.clone();
                let ask = Ask { app: p.of.app.to_string(), hwnds: p.hwnds(), media: p.want.0, vol: p.want.1 };
                p.show_live();
                send(&self.worker, Job::Media(src, action, ask));
            }
            Ctl::Mute => {
                let Some(v) = &mut p.live.vol else { return };
                v.2 = !v.2;
                let job = Job::Volume { name: v.0.clone(), volume: None, muted: Some(v.2) };
                p.vol_set = Some(Instant::now());
                p.show_live();
                send(&self.worker, job);
            }
            Ctl::Slider => {}
        }
    }

    /// The user set the app's volume (slider, wheel): it unmutes it, like the volume mixer.
    fn set_volume(&mut self, v: f32) {
        let Some(p) = &mut self.pop else { return };
        let Some(l) = &mut p.live.vol else { return };
        let v = v.clamp(0.0, 1.0);
        if l.1 == v && !l.2 {
            return;
        }
        let unmute = std::mem::take(&mut l.2);
        l.1 = v;
        let job = Job::Volume { name: l.0.clone(), volume: Some(v), muted: unmute.then_some(false) };
        p.vol_set = Some(Instant::now());
        p.show_live();
        send(&self.worker, job);
    }

    /// The pointer is on the popup of an app that plays something: Space plays or pauses it.
    pub fn hears_space(&self) -> bool {
        self.inside && self.pop.as_ref().is_some_and(|p| p.live.media.as_ref().is_some_and(|m| m.toggle))
    }

    pub fn space(&mut self) {
        if self.hears_space() {
            self.act(Ctl::Toggle);
        }
    }

    /// Back on top (ZLagDock's Start was put over the bar: the previews still go over it).
    pub fn raise(&self) {
        if let Some(p) = &self.pop {
            p.layer.raise();
        }
    }

    pub fn hide(&mut self) {
        self.unhold();
        cancel(&self.open_t, &self.flags.open);
        cancel(&self.close_t, &self.flags.close);
        self.stop_peek();
        self.pending = None;
        self.inside = false;
        self.on_panel = false;
        self.pop = None;
    }

    fn stop_peek(&mut self) {
        cancel(&self.peek_t, &self.flags.peek);
        self.peek = None;
    }

    pub fn is_open(&self) -> bool {
        self.pop.is_some()
    }

    pub fn owns(&self, h: HWND) -> bool {
        self.pop.as_ref().is_some_and(|p| p.layer.hwnd == h)
    }

    /// Input on the popup's window.
    pub fn msg(&mut self, m: Msg, s: &Settings) {
        let Some(p) = &mut self.pop else { return };
        let k = p.layer.scale;
        let at = |x: i32, y: i32| (x as f32 / k, y as f32 / k);
        match m {
            Msg::Move(x, y) => {
                self.inside = true;
                cancel(&self.close_t, &self.flags.close);
                // Here from the dock: a tile it was about to switch to doesn't count any more.
                cancel(&self.open_t, &self.flags.open);
                self.pending = None;
                let (lx, ly) = at(x, y);
                if p.drag {
                    let v = p.lay.slider_value(lx);
                    return self.set_volume(v);
                }
                let ctl = p.lay.ctl(lx, ly);
                if ctl != p.ctl_hot {
                    p.set_ctl(ctl, p.ctl_down);
                }
                let hot = p.lay.hit(lx, ly);
                if hot != p.hot {
                    let moved = hot.map(|h| h.0) != p.hot.map(|h| h.0);
                    p.set_hot(hot);
                    if moved && s.peek {
                        // Off the cards (the box's edge, the rows) keeps peeking; only leaving it ends it.
                        cancel(&self.peek_t, &self.flags.peek);
                        if let Some((i, _)) = hot {
                            self.peek_next = p.wins[i].0;
                            if self.peek.is_some() {
                                self.flags.peek.set(true);
                            } else {
                                after(&self.peek_t, PEEK_MS, &self.flags, |f| &f.peek);
                            }
                        }
                    }
                }
            }
            // A drag over the cards (see `drag_hover`): held on one, its window comes up, for the
            // drag to go on into it. No close button to press, no peek over that window.
            Msg::DragOver(x, y) => {
                self.inside = true;
                cancel(&self.close_t, &self.flags.close);
                cancel(&self.open_t, &self.flags.open);
                self.pending = None;
                let (lx, ly) = at(x, y);
                let hot = p.lay.hit(lx, ly).map(|(i, _)| (i, false));
                if hot != p.hot {
                    p.set_hot(hot);
                    cancel(&self.hold_t, &self.flags.hold);
                    self.hold = hot.map(|(i, _)| Hold::Window(p.wins[i].0));
                    if self.hold.is_some() {
                        after(&self.hold_t, HOLD_CARD_MS, &self.flags, |f| &f.hold);
                    }
                }
            }
            Msg::DragLeave | Msg::Dropped(..) => {
                self.unhold();
                self.left();
            }
            // Dragging the slider holds the pointer (the window has the capture): not left yet.
            Msg::Leave if p.drag => {}
            Msg::Leave => self.left(),
            Msg::Down(Button::Left, x, y) => {
                let (lx, ly) = at(x, y);
                p.down = p.lay.hit(lx, ly);
                let c = p.lay.ctl(lx, ly);
                p.set_ctl(c, c);
                if c == Some(Ctl::Slider) {
                    p.drag = true;
                    let v = p.lay.slider_value(lx);
                    self.set_volume(v);
                }
            }
            Msg::Up(Button::Left, x, y) => {
                let (lx, ly) = at(x, y);
                if std::mem::take(&mut p.drag) {
                    p.set_ctl(p.lay.ctl(lx, ly), None);
                    let SIZE { cx, cy } = p.layer.size;
                    if x < 0 || y < 0 || x >= cx || y >= cy {
                        self.left(); // let go outside
                    }
                    return;
                }
                if let Some(c) = p.ctl_down {
                    p.down = None;
                    let now = p.lay.ctl(lx, ly);
                    p.set_ctl(now, None);
                    if now == Some(c) {
                        self.act(c);
                    }
                    return;
                }
                let up = p.lay.hit(lx, ly);
                let Some((i, on_x)) = up.filter(|_| p.down.take() == up) else { return };
                let h = p.wins[i].0;
                self.stop_peek();
                if on_x {
                    core::close_window(h);
                    let p = self.pop.as_mut().unwrap();
                    p.wins.remove(i);
                    if p.wins.is_empty() {
                        self.hide();
                    } else {
                        p.set_hot(None);
                        p.place(k);
                    }
                } else {
                    self.hide();
                    core::activate(h);
                }
            }
            // Anywhere on the popup, as on the media widget (settings `mediaWheel`).
            Msg::Wheel(d, ..) => _ = self.wheel(d),
            _ => {}
        }
    }

    /// The wheel turned by `d` over the popup, or over its app's icon: the app's volume. False: the
    /// option is off, or its volume row doesn't show.
    fn wheel(&mut self, d: i32) -> bool {
        let Some(v) = self.pop.as_ref().and_then(|p| p.live.vol.as_ref()).map(|v| v.1).filter(|_| zlagdock_core::settings::get().media_wheel) else { return false };
        self.set_volume(v + d as f32 / 120.0 * WHEEL_STEP);
        true
    }

    /// The wheel over app tile `i` of dock `d`, whose previews are open: as over them. False: they
    /// aren't (or `wheel` has nothing to do), and the wheel is the bar's.
    pub fn wheel_on_tile(&mut self, apps: &Apps, d: &Dock, i: usize, delta: i32) -> bool {
        let on = apps.view(&d.mon.key).get(i).is_some_and(|t| self.pop.as_ref().is_some_and(|p| p.of.dock == d.hwnd() && p.of.app == t.app));
        on && self.wheel(delta)
    }

    /// The wheel over app `app` of the folder panel (None: over none): as over its previews, if
    /// they are open.
    pub fn wheel_on_panel(&mut self, app: Option<&str>, delta: i32) {
        if self.pop.as_ref().is_some_and(|p| p.of.spot.is_some() && app == Some(&*p.of.app)) {
            self.wheel(delta);
        }
    }

    /// The apps changed (windows closed, retitled, opened): the open popup follows.
    pub fn sync(&mut self, apps: &Apps) {
        let Some(p) = &mut self.pop else { return };
        let wins = p.of.wins(apps);
        if wins == p.wins {
            return;
        }
        if wins.is_empty() {
            return self.hide();
        }
        if self.peek.as_ref().is_some_and(|k| !wins.iter().any(|w| w.0 == k.hwnd)) {
            self.peek = None;
        }
        let same = wins.iter().map(|w| w.0).eq(p.wins.iter().map(|w| w.0));
        p.wins = wins;
        if same {
            p.cards(); // only titles: the thumbnails stay
        } else {
            let k = p.layer.scale;
            p.set_hot(None);
            p.place(k);
        }
    }

    /// After Slint's timers ran: open / close / peek what they flagged, then draw.
    pub fn frame(&mut self, apps: &Apps, s: &Settings, docks: &[Dock]) {
        if self.flags.open.take()
            && let Some(t) = self.pending.take()
        {
            self.open(t, apps, s, docks);
        }
        if self.flags.close.take() && !self.inside {
            self.hide();
        }
        if self.flags.peek.take() {
            self.peek_at(self.peek_next);
        }
        if self.flags.hold.take() {
            match self.hold.take() {
                Some(Hold::Window(h)) => core::activate(h),
                Some(Hold::Desktop) => core::show_desktop(),
                None => {}
            }
        }
        if let Some((app, live)) = self.worker.as_ref().and_then(|w| w.inbox.take()) {
            if let Some(p) = &mut self.pop
                && *p.of.app == *app
            {
                p.set_live(live.clone());
            }
            self.seen.insert(app, live);
        }
        if let Some(k) = &mut self.peek {
            k.frame();
        }
        if let Some(p) = &mut self.pop {
            p.layer.render();
            if std::mem::take(&mut p.fresh) {
                p.ui.set_shown(true);
            }
        }
    }

    /// The refresh rate to animate at while something fades (None: still).
    pub fn animating(&self) -> Option<u32> {
        let p = self.pop.as_ref()?;
        let fading = p.fresh || p.layer.win.has_active_animations() || self.peek.as_ref().is_some_and(Peek::animating);
        fading.then_some(p.hz)
    }

    fn open(&mut self, of: Target, apps: &Apps, s: &Settings, docks: &[Dock]) {
        // Windows' Start draws above our windows: the popup would open under it.
        if zlagdock_core::shell::apps::start_open() {
            return;
        }
        let Some(d) = docks.iter().find(|d| d.hwnd() == of.dock && !d.hidden) else { return };
        let wins = of.wins(apps);
        let at = match of.spot {
            Some(s) => Some((apps.img(&of.app), s.at)),
            None => {
                let Some((i, t)) = apps.view(&of.key).iter().enumerate().find(|(_, t)| t.app == of.app) else { return };
                d.tile_anchor(i, LIFT).map(|a| (t.img.clone(), a))
            }
        };
        let Some((img, anchor)) = at.filter(|_| !wins.is_empty()) else { return self.hide() };
        self.stop_peek();
        // A new popup each time: the old one goes once this one is drawn.
        let old = self.pop.take();
        let (ui, win) = platform::create(|| PreviewUi::new().unwrap());
        ui.show().unwrap();
        let k = d.mon.scale;
        ui.set_app_icon(crate::platform::resample::square(&img, (16.0 * k).round() as u32));
        ui.set_pad(PAD);
        crate::ui::panel(&ui);
        let fresh = old.is_none();
        ui.set_shown(!fresh); // switching: no fade
        ui.set_accent(crate::widgets::util::accent(s));
        let want = (s.preview_media, s.preview_volume);
        let mut p = Popup {
            of,
            wins,
            lay: layout(&[], 0.0, false, false),
            want,
            live: Live::default(),
            ctl_hot: None,
            ctl_down: None,
            drag: false,
            vol_set: None,
            thumbs: Vec::new(),
            ui,
            layer: Layered::new(win),
            anchor,
            mon: d.mon.rect,
            edge: s.position,
            hz: d.mon.hz,
            hot: None,
            down: None,
            fresh,
        };
        // The rows as last seen (the reading asked on hover may land a moment later).
        p.live = p.wanted(self.seen.get(&*p.of.app).cloned().unwrap_or_default());
        p.place(k);
        p.layer.render();
        p.layer.accept_files(false); // a drag held on a card brings its window up
        p.layer.show(true);
        drop(old);
        self.pop = Some(p);
        self.inside = false;
    }

    /// Peek at window `hwnd`: dim its monitor under the popup and show it full size, where it is.
    // ponytail: Windows' own peek is undocumented, so our own: the window's thumbnail over
    // a dimmed monitor; a new overlay per window (one 4-byte-per-pixel buffer of the monitor).
    fn peek_at(&mut self, hwnd: isize) {
        let Some(p) = &self.pop else { return };
        if self.peek.as_ref().is_some_and(|k| k.hwnd == hwnd) || !p.wins.iter().any(|w| w.0 == hwnd) {
            return;
        }
        let r = window_rect(hwnd);
        let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        unsafe { _ = GetMonitorInfoW(MonitorFromWindow(HWND(hwnd as _), MONITOR_DEFAULTTONEAREST), &mut mi) };
        let m = mi.rcMonitor;
        // Only the first one fades in; moving between cards swaps at once.
        let mut peek = Peek::new(m, p.layer.hwnd, self.peek.is_none());
        let dest = RECT { left: r.left - m.left, top: r.top - m.top, right: r.right - m.left, bottom: r.bottom - m.top };
        (peek.hwnd, peek._thumb) = (hwnd, Thumb::new(peek.layer.hwnd, hwnd, dest, false));
        // The old one goes after the new one is up: no flash between two windows.
        self.peek = Some(peek);
    }
}

impl Popup {
    fn hwnds(&self) -> Vec<isize> {
        self.wins.iter().map(|w| w.0).collect()
    }

    /// `live` without the rows the settings turned off.
    fn wanted(&self, mut live: Live) -> Live {
        if !self.want.0 {
            live.media = None;
        }
        if !self.want.1 {
            live.vol = None;
        }
        live
    }

    /// A reading of the app arrived: the rows follow, the window grows or shrinks if they came or went.
    fn set_live(&mut self, live: Live) {
        let mut live = self.wanted(live);
        // The volume the user is moving stays: this reading may be older than the move.
        if self.drag || self.vol_set.is_some_and(|t| t.elapsed() < VOL_HOLD) {
            if let (Some(new), Some(old)) = (&mut live.vol, &self.live.vol) {
                (new.1, new.2) = (old.1, old.2);
            }
        }
        if live == self.live {
            return;
        }
        let rows = (live.media.is_some(), live.vol.is_some());
        self.live = live;
        if rows != (self.lay.media, self.lay.vol) {
            self.drag = false;
            self.set_ctl(None, None);
            self.lay.media = rows.0;
            self.lay.vol = rows.1;
            self.resize();
        }
        self.show_live();
    }

    /// Where the window goes at that size.
    fn pos(&self, size: SIZE, k: f32) -> POINT {
        let px = |v: f32| (v * k).round() as i32;
        match &self.of.spot {
            Some(s) => beside(s, px(LIFT), size, px(PAD), self.edge, self.mon),
            None => position(self.anchor, size, px(PAD), self.edge, self.mon),
        }
    }

    /// The window to the layout's size (the cards and thumbnails stay where they are in it).
    fn resize(&mut self) {
        let k = self.layer.scale;
        let px = |v: f32| (v * k).round() as i32;
        let size = SIZE { cx: px(self.lay.w), cy: px(self.lay.h()) };
        self.layer.place(self.pos(size, k), size, k);
    }

    /// The rows' geometry and state to the UI.
    fn show_live(&self) {
        let (x, w, media, vol) = self.lay.rows();
        self.ui.set_rows_x(x);
        self.ui.set_rows_w(w);
        self.ui.set_media_y(media.unwrap_or(-1.0));
        self.ui.set_vol_y(vol.unwrap_or(-1.0));
        if let Some(m) = &self.live.media {
            self.ui.set_playing(m.playing);
            self.ui.set_can_prev(m.prev);
            self.ui.set_can_toggle(m.toggle);
            self.ui.set_can_next(m.next);
        }
        if let Some((_, v, muted)) = &self.live.vol {
            self.ui.set_volume(*v);
            self.ui.set_muted(*muted);
        }
    }

    /// The control under the pointer, and the one the button is down on.
    fn set_ctl(&mut self, hot: Option<Ctl>, down: Option<Ctl>) {
        (self.ctl_hot, self.ctl_down) = (hot, down);
        self.ui.set_ctl_hot(hot.map_or(-1, |c| c as i32));
        self.ui.set_ctl_pressed(down.is_some() && down == hot);
    }

    fn set_hot(&mut self, hot: Option<(usize, bool)>) {
        self.hot = hot;
        self.ui.set_hot(hot.map_or(-1, |h| h.0 as i32));
        self.ui.set_on_x(hot.is_some_and(|h| h.1));
    }

    /// The cards' model (positions from the layout, titles from the windows).
    fn cards(&self) {
        let cards: Vec<PreviewCard> = self.wins.iter().enumerate().map(|(i, w)| PreviewCard { x: self.lay.card_x(i), title: w.1.as_str().into() }).collect();
        self.ui.set_cards(ModelRc::new(VecModel::from(cards)));
    }

    /// Window size and position from `wins` (at scale `k`), the cards, the thumbnails into them.
    fn place(&mut self, k: f32) {
        let aspects: Vec<f32> = self
            .wins
            .iter()
            .map(|w| {
                let r = window_rect(w.0);
                (r.right - r.left).max(1) as f32 / (r.bottom - r.top).max(1) as f32
            })
            .collect();
        self.lay = layout(&aspects, (self.mon.right - self.mon.left) as f32 / k, self.live.media.is_some(), self.live.vol.is_some());
        let px = |v: f32| (v * k).round() as i32;
        let size = SIZE { cx: px(self.lay.w), cy: px(self.lay.h()) };
        self.cards();
        self.show_live();
        self.ui.set_card_w(self.lay.cw + 2.0 * SIDE);
        self.ui.set_card_h(self.lay.card_h());
        self.layer.place(self.pos(size, k), size, k);
        self.thumbs.clear();
        let hwnd = self.layer.hwnd;
        self.thumbs = (0..self.wins.len())
            .filter_map(|i| {
                let (x, y) = (self.lay.card_x(i) + SIDE, PAD + EDGE + HEAD);
                Thumb::new(hwnd, self.wins[i].0, RECT { left: px(x), top: px(y), right: px(x + self.lay.cw), bottom: px(y + self.lay.thumbs[i]) }, true)
            })
            .collect();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cards_and_position() {
        let l = layout(&[2.0, 0.5], 1920.0, false, false);
        assert_eq!((l.cw, &l.thumbs[..]), (220.0, &[110.0, 242.0][..])); // the tall one capped at cw * 1.1
        assert_eq!((l.w, l.h()), (42.0 + 2.0 * 232.0 + 2.0, 42.0 + 30.0 + 242.0 + 6.0));
        // Many windows: narrower cards that fit.
        let many = layout(&[1.6; 12], 1280.0, false, false);
        assert!(many.w <= 1280.0 && many.cw < 220.0, "{} {}", many.w, many.cw);
        // Card and close button hits.
        assert_eq!(l.hit(l.card_x(1) + 10.0, 60.0), Some((1, false)));
        assert_eq!(l.hit(l.card_x(0) + 232.0 - 17.0, PAD + EDGE + 15.0), Some((0, true)));
        assert_eq!(l.hit(l.card_x(1) - 1.0, 60.0), None); // the gap
        assert_eq!(l.hit(30.0, 5.0), None); // shadow margin
        let mon = RECT { left: 0, top: 0, right: 1000, bottom: 800 };
        let size = SIZE { cx: 300, cy: 200 };
        let at = |x, y, edge| {
            let p = position(POINT { x, y }, size, 16, edge, mon);
            (p.x, p.y)
        };
        assert_eq!(at(500, 700, Position::Bottom), (350, 516)); // the box (window - pad) stands on the anchor
        assert_eq!(at(500, 60, Position::Top), (350, 44));
        assert_eq!(at(990, 700, Position::Bottom).0, 700);
        assert_eq!(at(60, 400, Position::Left), (44, 300)); // beside a bar at the left edge
        assert_eq!(at(940, 400, Position::Right), (940 - 300 + 16, 300));
    }

    #[test]
    fn beside_a_folder_panel() {
        let mon = RECT { left: 0, top: 0, right: 1920, bottom: 1080 };
        let size = SIZE { cx: 300, cy: 200 };
        let at = |s: &Spot, edge| {
            let p = beside(s, 6, size, 16, edge, mon);
            (p.x, p.y)
        };
        // Over a bottom bar's panel, whatever the app's row; under a top bar's; beside a side bar's.
        let s = Spot { at: POINT { x: 900, y: 900 }, panel: RECT { left: 800, top: 700, right: 1100, bottom: 1000 } };
        assert_eq!(at(&s, Position::Bottom), (750, 700 - 6 - 200 + 16));
        assert_eq!(at(&s, Position::Left), (1100 + 6 - 16, 800));
        assert_eq!(at(&s, Position::Right), (800 - 6 - 300 + 16, 800));
        let t = Spot { at: POINT { x: 900, y: 200 }, panel: RECT { left: 800, top: 60, right: 1100, bottom: 360 } };
        assert_eq!(at(&t, Position::Top), (750, 360 + 6 - 16));
        // No room over it: at its right, or its left by the screen's right edge.
        let tall = Spot { at: POINT { x: 900, y: 500 }, panel: RECT { left: 800, top: 100, right: 1100, bottom: 1000 } };
        assert_eq!(at(&tall, Position::Bottom), (1090, 400));
        let right = Spot { at: POINT { x: 1700, y: 500 }, panel: RECT { left: 1600, top: 100, right: 1900, bottom: 1000 } };
        assert_eq!(at(&right, Position::Bottom), (1600 - 6 - 300 + 16, 400));
    }

    #[test]
    fn rows_under_the_cards() {
        // One 16:10 window: a 232 px card, its 138 px thumbnail (137.5 rounded).
        let l = layout(&[1.6], 1920.0, true, true);
        assert_eq!(l.h(), 42.0 + 30.0 + 138.0 + 6.0 + MEDIA_H + VOL_H);
        let (x, w, media, vol) = l.rows();
        assert_eq!((x, w), (PAD + EDGE, 232.0));
        let (my, vy) = (media.unwrap(), vol.unwrap());
        assert_eq!(vy, my + MEDIA_H);
        // The buttons: 40 wide, 4 apart, centred.
        let x0 = x + (w - 128.0) / 2.0;
        assert_eq!(l.ctl(x0 + 1.0, my + 10.0), Some(Ctl::Prev));
        assert_eq!(l.ctl(x0 + 41.0, my + 10.0), None); // the gap
        assert_eq!(l.ctl(x0 + 64.0, my + 10.0), Some(Ctl::Toggle));
        assert_eq!(l.ctl(x0 + 127.0, my + 10.0), Some(Ctl::Next));
        assert_eq!(l.ctl(x0 - 1.0, my + 10.0), None);
        // The speaker, the slider and its values; the rows are no card.
        assert_eq!(l.ctl(x + 10.0, vy + 10.0), Some(Ctl::Mute));
        let (tx, tw) = l.track();
        assert_eq!(l.ctl(tx + tw / 2.0, vy + 16.0), Some(Ctl::Slider));
        assert_eq!(l.slider_value(tx + 7.0), 0.0);
        assert_eq!(l.slider_value(tx + tw - 7.0), 1.0);
        assert_eq!(l.slider_value(tx - 50.0), 0.0);
        assert_eq!(l.hit(x + 10.0, my + 10.0), None);
        // Only the volume row: it takes the transport row's place.
        let v = layout(&[1.6], 1920.0, false, true);
        assert_eq!((v.rows().2, v.rows().3), (None, Some(my)));
        // Many windows: the rows' span is capped and centred.
        let wide = layout(&[1.6; 4], 1920.0, true, false);
        let (x, w, ..) = wide.rows();
        assert_eq!(w, ROWS_W);
        assert_eq!(x - (PAD + EDGE), (wide.w - 2.0 * (PAD + EDGE) - w) - (x - (PAD + EDGE)));
    }
}
