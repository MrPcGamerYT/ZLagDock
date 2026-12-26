//! Z LAG Dock's own Alt+Tab (`altTab`, off by default): the open windows on the pointer's monitor, the
//! last used first, as live pictures, big icons or a list. Windows' can't be changed, only kept from
//! hearing the keys: keyhook.rs takes them and hands over what they ask ([`Tab`]). With an
//! administrator's window in front no hook gets them: Windows' own comes up, as always.
//!
//! - A quick Alt+Tab goes to the other window at once; held for [`SHOW`], the panel comes up.
//! - Tab, the arrows, the wheel and the pointer move along; letting go of Alt, Enter or a click goes
//!   there; Delete, the X or a middle click closes a window; Escape leaves it all as it was. With
//!   Ctrl+Alt+Tab the panel stays when Alt is let go.
//! - Letters find a window by its title or its app (`altTabSearch`).
//! - Alt and the key over Tab go through the windows of one app (`altTabSame`).
//!
//! The panel never takes the focus. Its boxes glide to where they go ([`View::step`]) here and not in
//! Slint, because Windows draws the live pictures (preview.rs `Thumb`) and has to be told where at
//! each frame. Closed, nothing of it exists but the order the windows were last used in.
//!
//! It's in the middle, at the top or at the bottom (`altTabPlace`); in Islands it pours out of the
//! apps' island as Start does of its own (pour.rs), wherever that is.
use crate::apps::Apps;
use crate::bar::dock::Dock;
use crate::bar::layout::Seg;
use crate::keyhook::{self, Tab};
use crate::platform::{self, Button, Layered, Msg};
use crate::popups::menu;
use crate::popups::pour::{self, Pour};
use crate::popups::preview::{Peek, Thumb, window_rect};
use crate::ui::{SwitchItem, SwitchKey, SwitcherUi};
use crate::widgets::grow::{Origin, RIM};
use zlagdock_core::settings::{Position, Settings};
use zlagdock_core::shell::{apps as core, appsearch::fold};
use slint::{ComponentHandle, Image, Model, ModelRc, VecModel};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HWND, POINT, RECT, SIZE};
use windows::Win32::UI::WindowsAndMessaging::{GA_ROOTOWNER, GetAncestor, GetForegroundWindow};

/// Alt held this long shows the panel.
const SHOW: Duration = Duration::from_millis(90);
/// On a window this long before it shows behind (`altTabBehind: "peek"`).
const LOOK: Duration = Duration::from_millis(250);
/// How long a closed panel's window stays for its fade out.
const OUT: Duration = Duration::from_millis(200);
/// How often it looks whether Alt is still held (`keyhook::tabs_lost`).
const POLL: Duration = Duration::from_millis(150);

// switcher.slint's measures (logical px).
/// Around the panel, for its shadow; what it keeps to the screen's edge or the bar.
const MARGIN: f32 = 24.0;
/// The least room it pours out of its island with.
const ROOM: (f32, f32) = (400.0, 300.0);
const INNER: f32 = 14.0;
const GAP: f32 = 6.0;
/// The search field with the space under it; the name under the icons.
const FIND: f32 = 46.0;
const NAME: f32 = 32.0;
/// The strip along the bottom with what each key does.
const KEYS: f32 = 36.0;
/// A picture in its box: from the left, the top, and what's around it in all.
const PIC: (f32, f32, f32, f32) = (8.0, 34.0, 16.0, 42.0);

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Thumbs,
    Icons,
    List,
}

impl Kind {
    pub fn of(s: &Settings) -> Kind {
        match s.alt_tab_view.as_str() {
            "icons" => Kind::Icons,
            "list" => Kind::List,
            _ => Kind::Thumbs,
        }
    }

    /// Its measure at the setting's size: a picture's height, an icon's side, a line's height.
    pub fn px(self, s: &Settings) -> f32 {
        let of = match self {
            Kind::Thumbs => [120.0, 165.0, 220.0],
            Kind::Icons => [48.0, 64.0, 88.0],
            Kind::List => [36.0, 44.0, 54.0],
        };
        of[match s.alt_tab_size.as_str() {
            "small" => 0,
            "large" => 2,
            _ => 1,
        }]
    }

    /// The icons' side for that measure.
    pub fn icon(self, px: f32) -> f32 {
        match self {
            Kind::Thumbs => 18.0,
            Kind::Icons => px,
            Kind::List => (px * 0.55).round(),
        }
    }
}

/// The biggest icon it draws with these settings (logical px): what the apps' are extracted for.
pub fn icon_size(s: &Settings) -> f32 {
    let k = Kind::of(s);
    k.icon(k.px(s))
}

/// x, y, width, height.
type Box4 = [f32; 4];

/// Where everything goes in the panel (logical px).
#[derive(Debug, PartialEq)]
pub struct Lay {
    pub w: f32,
    pub h: f32,
    pub cells: Vec<Box4>,
    /// The list's picture of the window picked.
    pub big: Option<Box4>,
    /// The measure it ended with (smaller than asked when there are many).
    pub px: f32,
}

/// Rows of boxes `widths` wide, none past `room`: (first, end, width).
fn rows(widths: &[f32], room: f32) -> Vec<(usize, usize, f32)> {
    let mut out: Vec<(usize, usize, f32)> = Vec::new();
    for (i, &w) in widths.iter().enumerate() {
        match out.last_mut() {
            Some(r) if r.2 + GAP + w <= room => (r.1, r.2) = (i + 1, r.2 + GAP + w),
            _ => out.push((i, i + 1, w)),
        }
    }
    out
}

/// The panel for windows of these aspects (w / h), at most `max` in size, with the search or not and
/// the strip of keys or not.
pub fn layout(kind: Kind, mut px: f32, aspects: &[f32], max: (f32, f32), find: bool, keys: bool) -> Lay {
    let head = INNER + if find { FIND } else { 0.0 };
    let foot = INNER + if kind == Kind::Icons { NAME } else { 0.0 } + if keys { KEYS } else { 0.0 };
    let (room_w, room_h) = (max.0 - 2.0 * INNER, max.1 - head - foot);
    let least = if find || keys { 320.0f32 } else { 180.0 }.min(room_w);
    let n = aspects.len();
    if n == 0 {
        return Lay { w: least + 2.0 * INNER, h: head + 48.0 + foot, cells: Vec::new(), big: None, px };
    }
    if kind == Kind::List {
        let per = (((room_h + 2.0) / (px + 2.0)).floor() as usize).clamp(1, n);
        let cols = n.div_ceil(per);
        let w = if cols == 1 { room_w * 0.46 } else { (room_w - (cols - 1) as f32 * GAP) / cols as f32 }.min(420.0).floor();
        let cells: Vec<Box4> = (0..n).map(|i| [INNER + (i / per) as f32 * (w + GAP), head + (i % per) as f32 * (px + 2.0), w, px]).collect();
        let mut h = per as f32 * (px + 2.0) - 2.0;
        let mut wide = cols as f32 * (w + GAP) - GAP;
        // One column leaves room for a picture beside it.
        let big = (cols == 1).then(|| {
            let bw = (room_w - w - INNER).min(w * 1.15).floor();
            h = h.max((bw * 0.62).min(room_h)).round();
            wide += INNER + bw;
            [INNER + w + INNER, head, bw, h]
        });
        return Lay { w: wide + 2.0 * INNER, h: head + h + foot, cells, big, px };
    }
    let size = |px: f32, a: f32| match kind {
        Kind::Icons => (px + 26.0, px + 26.0),
        _ => ((a * px).clamp(px * 0.6, px * 2.2).max(92.0).round() + PIC.2, px.round() + PIC.3),
    };
    let (widths, tall, mut lines) = loop {
        let widths: Vec<f32> = aspects.iter().map(|&a| size(px, a).0).collect();
        let tall = size(px, 1.0).1;
        let lines = rows(&widths, room_w);
        // Smaller until they all fit.
        // ponytail: past some 100 windows the last rows run off the panel; scroll them if anyone gets there.
        if lines.len() as f32 * (tall + GAP) - GAP <= room_h || px < 16.0 {
            break (widths, tall, lines);
        }
        px *= 0.93;
    };
    // The same rows as even as they go, not a full one over a lone box.
    let count = lines.len();
    let mut room = room_w;
    while count > 1 && room > 40.0 {
        room -= 12.0;
        let next = rows(&widths, room);
        if next.len() > count {
            break;
        }
        lines = next;
    }
    let wide = lines.iter().map(|r| r.2).fold(least, f32::max);
    let mut cells = Vec::new();
    for (k, &(from, to, w)) in lines.iter().enumerate() {
        let mut x = INNER + (wide - w) / 2.0;
        for &cw in &widths[from..to] {
            cells.push([x.round(), head + k as f32 * (tall + GAP), cw, tall]);
            x += cw + GAP;
        }
    }
    Lay { w: wide + 2.0 * INNER, h: head + count as f32 * (tall + GAP) - GAP + foot, cells, big: None, px }
}

/// The strip of keys for a panel laid out as `lay`: those that fit in it, the least needed left out.
/// `over`: what the key over Tab says ("": it isn't ours). `t`: in the user's language.
pub fn keys(lay: &Lay, over: &str, t: impl Fn(&'static str, &'static str) -> &'static str) -> Vec<SwitchKey> {
    let one_row = lay.cells.iter().all(|c| c[1] == lay.cells[0][1]);
    let arrows = if one_row { "← →" } else if lay.big.is_some() { "↑ ↓" } else { "← ↑ ↓ →" };
    // In the order they read, each with how soon it goes when they don't fit.
    let mut all = vec![
        (0, arrows, t("Move", "Moverse")),
        (0, t("Enter", "Intro"), t("Go to it", "Ir a ella")),
        (1, t("Del", "Supr"), t("Close it", "Cerrarla")),
        (3, over, t("Only this app", "Solo esta app")),
        (2, "Esc", t("Cancel", "Cancelar")),
    ];
    all.retain(|k| !k.1.is_empty());
    let text = crate::widgets::text_w;
    // switcher.slint's: the key's padding, the space to its name and to the next.
    let wide = |all: &[(i32, &str, &str)]| all.iter().map(|k| (text(k.1, 11.0, 600) + 14.0).max(22.0) + 7.0 + text(k.2, 12.0, 400) + 18.0).sum::<f32>() - 18.0;
    while wide(&all) > lay.w - 2.0 * INNER && all.len() > 1 {
        let last = (0..all.len()).max_by_key(|&i| all[i].0).unwrap_or(0);
        all.remove(last);
    }
    all.into_iter().map(|k| SwitchKey { key: k.1.into(), does: k.2.into() }).collect()
}

/// The box an arrow goes to from box `i`: the nearest one that way (None: there's none).
fn toward(cells: &[Box4], i: usize, dx: i32, dy: i32) -> Option<usize> {
    let mid = |c: &Box4| (c[0] + c[2] / 2.0, c[1] + c[3] / 2.0);
    let (x, y) = mid(cells.get(i)?);
    let far = |c: &Box4| {
        let (cx, cy) = mid(c);
        let (along, across) = if dy == 0 { ((cx - x) * dx as f32, (cy - y).abs()) } else { ((cy - y) * dy as f32, (cx - x).abs()) };
        (along > 1.0 && (dy != 0 || across < c[3] / 2.0)).then_some((along.round() as i32, across.round() as i32))
    };
    cells.iter().enumerate().filter_map(|(k, c)| Some((far(c)?, k))).min().map(|m| m.1)
}

/// One open window.
struct Win {
    hwnd: isize,
    app: Rc<str>,
    name: String,
    title: String,
    /// Its title and its app's name, as the search compares them.
    words: String,
    aspect: f32,
}

/// The windows to choose from and the one picked: everything the keys do, with no window of ours.
#[derive(Default)]
struct List {
    /// The last used first.
    all: Vec<Win>,
    /// The first is the one in front now.
    here: bool,
    /// One entry per app (`altTabApps`).
    group: bool,
    /// Only this app's.
    only: Option<Rc<str>>,
    query: String,
    /// Those shown, in `all`.
    shown: Vec<usize>,
    /// The one picked, in `shown`.
    sel: usize,
}

impl List {
    fn picked(&self) -> Option<&Win> {
        self.shown.get(self.sel).map(|&i| &self.all[i])
    }

    /// Which show now; the one picked stays picked while it does.
    fn filter(&mut self) {
        let was = self.picked().map(|w| w.hwnd);
        let q = fold(&self.query);
        let words: Vec<&str> = q.split_whitespace().collect();
        self.shown.clear();
        for (i, w) in self.all.iter().enumerate() {
            let twin = self.group && self.only.is_none() && self.shown.iter().any(|&k| self.all[k].app == w.app);
            if !twin && self.only.as_ref().is_none_or(|a| *a == w.app) && words.iter().all(|x| w.words.contains(x)) {
                self.shown.push(i);
            }
        }
        self.sel = self.shown.iter().position(|&i| Some(self.all[i].hwnd) == was).unwrap_or(self.sel.min(self.shown.len().saturating_sub(1)));
    }

    fn step(&mut self, by: i32) {
        if !self.shown.is_empty() {
            self.sel = (self.sel as i32 + by).rem_euclid(self.shown.len() as i32) as usize;
        }
    }

    /// Only the windows of the app picked, and on to the next.
    fn same(&mut self, by: i32) {
        if self.only.is_none() {
            self.only = self.picked().map(|w| w.app.clone());
            self.filter();
        }
        self.step(by);
    }

    /// The search changed: on to its first find that isn't the window in front already.
    fn find(&mut self) {
        self.filter();
        let front = self.here && self.shown.len() > 1 && self.shown[0] == 0;
        self.sel = front as usize;
    }

    /// The windows as they are now: those closed go, the rest keep their place.
    fn sync(&mut self, now: &[(isize, String)]) {
        let (front, was) = (self.all.first().map(|w| w.hwnd), self.picked().map(|w| w.hwnd));
        self.all.retain_mut(|w| {
            let Some((_, title)) = now.iter().find(|n| n.0 == w.hwnd) else { return false };
            if *title != w.title {
                w.title = title.clone();
                w.words = fold(&format!("{} {}", w.title, w.name));
            }
            true
        });
        self.here &= self.all.first().map(|w| w.hwnd) == front;
        self.shown.clear(); // (their places in `all` moved)
        self.filter();
        if let Some(i) = self.shown.iter().position(|&i| Some(self.all[i].hwnd) == was) {
            self.sel = i;
        }
    }
}

/// Where it is on the screen: against an edge, this far from it (the bar's there), or in the middle.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Side {
    Centre,
    Top(f32),
    Bottom(f32),
}

impl Side {
    /// `bar`: where the bar is, when it's in sight.
    fn of(s: &Settings, at: &menu::At, bar: Option<RECT>) -> Side {
        let clear = |edge, px: fn(RECT, RECT) -> i32| bar.filter(|_| at.edge == edge).map_or(0.0, |b| px(b, at.mon) as f32 / at.scale);
        match s.alt_tab_place.as_str() {
            "top" => Side::Top(clear(Position::Top, |b, m| b.bottom - m.top)),
            "bottom" => Side::Bottom(clear(Position::Bottom, |b, m| m.bottom - b.top)),
            _ => Side::Centre,
        }
    }
}

struct Open {
    list: List,
    kind: Kind,
    px: f32,
    find: bool,
    keys: bool,
    at: menu::At,
    side: Side,
    /// The island it pours out of (Islands).
    from: Option<(Seg, Origin)>,
    behind: String,
    since: Instant,
    /// None until it shows ([`SHOW`]).
    view: Option<View>,
}

// Field order: the thumbnails are unregistered while their windows still exist.
struct View {
    thumbs: HashMap<isize, Thumb>,
    /// The list's picture, and the window shown behind: which, and how much of it (0-1).
    big: Option<(isize, Thumb)>,
    look: Option<(isize, Thumb, RECT, f32)>,
    ui: SwitcherUi,
    layer: Layered,
    behind: Peek,
    model: Rc<VecModel<SwitchItem>>,
    /// The strip of keys, when it shows: what's on the one over Tab, and whether in Spanish.
    keys: Option<(String, bool)>,
    /// The windows of `model`'s rows, their boxes' targets and where they are now (with how much
    /// they show).
    hwnds: Vec<isize>,
    lay: Lay,
    boxes: Vec<[f32; 5]>,
    /// The panel in the window, and the mark on the window picked with its speed.
    panel: Box4,
    side: Side,
    /// The middle of the screen in the window, and the panel's top when it came up in it.
    mid: f32,
    top: f32,
    /// Poured out of this island of the bar.
    pour: Option<(Seg, Pour)>,
    hot: Box4,
    speed: Box4,
    /// How much of it all shows, and is to.
    alpha: f32,
    shown: bool,
    moving: bool,
    last: Instant,
    /// When the window picked was.
    picked: (isize, Instant),
    /// Where the pointer was when it opened: it picks nothing until it moves.
    pointer: Option<(i32, i32)>,
    hover: Option<(usize, bool)>,
    down: Option<(usize, bool)>,
    hz: u32,
}

#[derive(Default)]
pub struct Switcher {
    /// The windows as they were last in front, the last first.
    used: Vec<isize>,
    open: Option<Open>,
    dying: Option<(View, Instant)>,
}

/// The window a dialog in front belongs to.
fn owner(h: isize) -> isize {
    unsafe { GetAncestor(HWND(h as _), GA_ROOTOWNER) }.0 as isize
}

impl Switcher {
    /// Window `h` is in front now.
    pub fn note(&mut self, h: isize) {
        let h = owner(h);
        self.used.retain(|&u| u != h);
        self.used.insert(0, h);
        self.used.truncate(200);
    }

    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    fn start(&mut self, apps: &Apps, s: &Settings, at: &menu::At, bar: Option<RECT>, from: Option<(Seg, Origin)>) {
        let front = owner(unsafe { GetForegroundWindow() }.0 as isize);
        let mut list = List { group: s.alt_tab_apps, ..Default::default() };
        for (app, w) in apps.windows() {
            if (w.minimized && !s.alt_tab_minimized) || (s.alt_tab_here && w.mon != (at.mon.left, at.mon.top)) {
                continue;
            }
            let r = window_rect(w.hwnd);
            let name = apps.label(app);
            let words = fold(&format!("{} {name}", w.title));
            list.all.push(Win { hwnd: w.hwnd, app: app.clone(), name, title: w.title.clone(), words, aspect: (r.right - r.left).max(1) as f32 / (r.bottom - r.top).max(1) as f32 });
        }
        // The one in front first, then as they were used, then as Windows has them.
        list.all.sort_by_key(|w| if w.hwnd == front { 0 } else { self.used.iter().position(|&u| u == w.hwnd).map_or(usize::MAX, |i| i + 1) });
        list.here = list.all.first().is_some_and(|w| w.hwnd == front);
        list.filter();
        if list.all.is_empty() {
            return keyhook::tabs_closed();
        }
        let kind = Kind::of(s);
        let from = from.filter(|(_, o)| !crate::ui::flat(s) && pour::room(o, at).is_some_and(|r| r.0 >= ROOM.0 && r.1 >= ROOM.1));
        self.open = Some(Open { list, kind, px: kind.px(s), find: s.alt_tab_search, keys: s.alt_tab_keys, at: at.clone(), side: Side::of(s, at, bar), from, behind: s.alt_tab_behind.clone(), since: Instant::now(), view: None });
    }

    /// What a key asks. `bar`: where the bar is, in sight; `from`: its island with the apps, to come
    /// out of.
    pub fn key(&mut self, ask: Tab, apps: &mut Apps, s: &Settings, at: &menu::At, bar: Option<RECT>, from: Option<(Seg, Origin)>) {
        if self.open.is_none() {
            if !matches!(ask, Tab::Step(_) | Tab::Same(_)) {
                return; // it closed meanwhile
            }
            self.start(apps, s, at, bar, from);
            // With the desktop in front the first one is already another window.
            if self.open.as_ref().is_some_and(|o| !o.list.here) && ask == Tab::Step(1) {
                return;
            }
        }
        let Some(o) = &mut self.open else { return };
        match ask {
            Tab::Step(by) => o.list.step(by),
            Tab::Same(by) => o.list.same(by),
            Tab::Arrow(dx, dy) => match o.view.as_ref().and_then(|v| toward(&v.lay.cells, o.list.sel, dx, dy)) {
                Some(i) => o.list.sel = i,
                None => o.list.step(dx + dy),
            },
            Tab::Type(c) => {
                o.list.query.push(c.to_ascii_lowercase());
                o.list.find();
            }
            Tab::Erase => {
                o.list.query.pop();
                o.list.find();
            }
            Tab::Shut => return self.shut(),
            Tab::Pick => return self.pick(),
            Tab::Cancel => return self.close(),
        }
        o.show(apps);
    }

    fn pick(&mut self) {
        if let Some(w) = self.open.as_ref().and_then(|o| o.list.picked()) {
            core::activate(w.hwnd);
        }
        self.close();
    }

    /// Ask the window picked to close: it leaves the list when it does ([`Switcher::sync`]).
    fn shut(&mut self) {
        if let Some(w) = self.open.as_ref().and_then(|o| o.list.picked()) {
            core::close_window(w.hwnd);
        }
    }

    pub fn close(&mut self) {
        let Some(o) = self.open.take() else { return };
        keyhook::tabs_closed();
        if let Some(mut v) = o.view {
            v.layer.click_through();
            v.behind.layer.click_through();
            v.behind.hide();
            (v.shown, v.moving) = (false, true);
            if let Some((_, p)) = &mut v.pour {
                p.g.head(0.0);
            }
            self.dying = Some((v, Instant::now()));
        }
    }

    fn pouring(&self) -> Option<&(Seg, Pour)> {
        self.open.as_ref().and_then(|o| o.view.as_ref()).or(self.dying.as_ref().map(|d| &d.0))?.pour.as_ref()
    }

    /// How far out of which of dock `dock`'s islands it is.
    pub fn poured(&self, dock: HWND) -> Option<(Seg, f32)> {
        self.pouring().filter(|p| p.1.dock == dock).map(|p| (p.0, p.1.g.t().max(0.0)))
    }

    /// It's on its way out, or back.
    pub fn growing(&self) -> bool {
        self.pouring().is_some_and(|p| p.1.g.moving())
    }

    fn views(&mut self) -> impl Iterator<Item = &mut View> {
        self.open.as_mut().and_then(|o| o.view.as_mut()).into_iter().chain(self.dying.as_mut().map(|d| &mut d.0))
    }

    /// The poured one a frame further (the docks' step comes next, with [`Switcher::poured`]).
    pub fn grow(&mut self, now: Instant) {
        for v in self.views() {
            if let Some((_, p)) = &mut v.pour {
                v.moving |= p.g.moving();
                p.g.step(now);
            }
        }
    }

    /// After dock `d`'s step: where its island is now.
    pub fn follow(&mut self, d: &Dock) {
        for v in self.views() {
            if let Some((seg, p)) = v.pour.as_mut().filter(|p| p.1.dock == d.hwnd())
                && let Some(i) = d.island(*seg)
            {
                let was = p.neck;
                p.follow(i.rect, v.layer.pos, v.layer.scale);
                v.moving |= was != p.neck;
            }
        }
    }

    pub fn owns(&self, h: HWND) -> bool {
        self.open.as_ref().and_then(|o| o.view.as_ref()).is_some_and(|v| v.layer.hwnd == h || v.behind.layer.hwnd == h)
    }

    /// The pointer on the panel, or on the screen behind it (a press there closes it).
    pub fn msg(&mut self, h: HWND, m: Msg) {
        let Some(o) = &mut self.open else { return };
        let Some(v) = &mut o.view else { return };
        let k = v.layer.scale;
        let hit = |v: &View, x: i32, y: i32| v.hit(o.kind, x as f32 / k, y as f32 / k);
        match m {
            Msg::Down(..) if h == v.behind.layer.hwnd => return self.close(),
            Msg::Move(x, y) if h == v.layer.hwnd => {
                if *v.pointer.get_or_insert((x, y)) == (x, y) {
                    return;
                }
                let on = hit(v, x, y);
                if on != v.hover {
                    v.hover = on;
                    if let Some((i, _)) = on {
                        o.list.sel = i;
                    }
                    v.state(&o.list);
                }
            }
            Msg::Leave => {
                v.hover = None;
                v.state(&o.list);
            }
            Msg::Down(_, x, y) => v.down = hit(v, x, y),
            Msg::Up(b, x, y) => {
                let on = hit(v, x, y).filter(|&on| v.down.take() == Some(on));
                let Some((i, on_x)) = on else { return };
                o.list.sel = i;
                match b {
                    Button::Left if !on_x => self.pick(),
                    Button::Left | Button::Middle => self.shut(),
                    Button::Right => {}
                }
            }
            Msg::Wheel(d, ..) => {
                o.list.step(-d.signum());
                v.state(&o.list);
            }
            _ => {}
        }
    }

    /// The windows or their icons changed.
    pub fn sync(&mut self, apps: &mut Apps, s: &Settings) {
        let Some(o) = &mut self.open else { return };
        let now: Vec<(isize, String)> = apps.windows().iter().filter(|(_, w)| s.alt_tab_minimized || !w.minimized).map(|(_, w)| (w.hwnd, w.title.clone())).collect();
        o.list.sync(&now);
        if o.list.all.is_empty() {
            return self.close();
        }
        o.show(apps);
    }

    pub fn frame(&mut self, apps: &mut Apps, s: &Settings) {
        if let Some((v, since)) = &mut self.dying {
            v.frame();
            if v.pour.as_ref().map_or(since.elapsed() >= OUT, |p| p.1.g.gone()) {
                self.dying = None;
            }
        }
        let Some(o) = &mut self.open else { return };
        if keyhook::tabs_lost() {
            return self.close();
        }
        if o.view.is_none() && o.since.elapsed() >= SHOW {
            let back = self.dying.take(); // back out from where it was
            o.view = Some(View::new(o, apps, s, back.map(|d| d.0)));
        }
        let Some(v) = &mut o.view else { return };
        if o.behind == "peek" {
            v.look_at(o.at.mon);
        }
        v.frame();
    }

    /// The refresh rate to animate at while something moves (None: still).
    pub fn animating(&self) -> Option<u32> {
        let v = self.dying.as_ref().map(|d| &d.0).or_else(|| self.open.as_ref()?.view.as_ref())?;
        (v.moving || v.behind.animating()).then_some(v.hz)
    }

    pub fn next_wake(&self) -> Option<Instant> {
        let out = self.dying.as_ref().map(|d| d.1 + OUT);
        let next = self.open.as_ref().map(|o| if o.view.is_none() { o.since + SHOW } else { Instant::now() + POLL });
        out.into_iter().chain(next).min()
    }
}

impl Open {
    /// The list changed: the panel follows, if it's up.
    fn show(&mut self, apps: &mut Apps) {
        let lay = self.lay();
        if let Some(v) = &mut self.view {
            v.lay = lay;
            v.fill(&self.list, self.kind, apps);
        }
    }

    /// The biggest the panel gets on this screen.
    fn max(&self) -> (f32, f32) {
        let (m, k) = (self.at.mon, self.at.scale);
        let (w, h) = ((m.right - m.left) as f32 / k, (m.bottom - m.top) as f32 / k);
        let room = match (&self.from, self.side) {
            (Some((_, o)), _) => pour::room(o, &self.at).unwrap_or(ROOM),
            (None, Side::Centre) => (w, h),
            (None, Side::Top(by) | Side::Bottom(by)) => (w, h - by - 2.0 * MARGIN),
        };
        ((w * 0.82).min(room.0), (h * 0.8).min(room.1))
    }

    fn lay(&self) -> Lay {
        let aspects: Vec<f32> = self.list.shown.iter().map(|&i| self.list.all[i].aspect).collect();
        layout(self.kind, self.px, &aspects, self.max(), self.find, self.keys)
    }
}

/// A box in the window (logical px, `o`: the panel's corner) as a rect of physical px.
fn rect(o: (f32, f32), b: Box4, k: f32) -> RECT {
    let px = |v: f32| (v * k).round() as i32;
    let (x, y) = (o.0 + b[0], o.1 + b[1]);
    RECT { left: px(x), top: px(y), right: px(x + b[2]), bottom: px(y + b[3]) }
}

impl View {
    /// `old`: the one still going away.
    fn new(o: &Open, apps: &mut Apps, s: &Settings, mut old: Option<View>) -> View {
        let (k, m) = (o.at.scale, o.at.mon);
        let lay = o.lay();
        let (ui, win) = platform::create(|| SwitcherUi::new().unwrap());
        ui.show().unwrap();
        crate::ui::panel(&ui);
        let t = crate::lang::tr(crate::lang::is_es(&s.lang));
        ui.set_hint(t("Type to find a window", "Escribe para buscar una ventana").into());
        ui.set_none(t("No window has that name", "Ninguna ventana se llama así").into());
        ui.set_kind(o.kind as i32);
        ui.set_find(o.find);
        let model = Rc::new(VecModel::default());
        ui.set_items(ModelRc::from(model.clone()));
        let mut layer = Layered::new(win);
        let px = |v: f32| (v * k).round() as i32;
        // Room for the biggest panel: it grows as windows come and go and as the search finds fewer
        // (their pictures get bigger).
        let (wide, tall) = o.max();
        let size = SIZE { cx: px(wide + 2.0 * MARGIN), cy: px(tall + 2.0 * MARGIN) };
        let y = match o.side {
            Side::Centre => (m.top + m.bottom - size.cy) / 2,
            Side::Top(by) => m.top + px(by),
            Side::Bottom(by) => m.bottom - px(by) - size.cy,
        };
        let (mut pos, mut size, mut pour) = (POINT { x: (m.left + m.right - size.cx) / 2, y }, size, None);
        if let Some((seg, from)) = &o.from {
            let mut p;
            (pos, size, p) = Pour::new(from, &o.at, (wide, tall), "center", 0);
            if let Some((_, b)) = old.as_mut().and_then(|v| v.pour.take()).filter(|b| b.0 == *seg && b.1.dock == p.dock) {
                p.g = b.g;
                p.g.head(1.0);
            }
            ui.set_poured(true);
            layer.cast = Some(p.closed());
            pour = Some((*seg, p));
        }
        layer.place(pos, size, k);
        layer.show(true);
        if let Some((_, p)) = &pour {
            layer.show_under(p.dock); // the bar's icons go over the neck
        }
        let behind = Peek::new(m, layer.hwnd, true);
        behind.layer.solid(); // a press there closes it
        behind.ui.set_clear(o.behind == "none");
        let mut v = View {
            side: o.side,
            mid: ((m.left + m.right) / 2 - pos.x) as f32 / k,
            top: MARGIN + (tall - lay.h) / 2.0,
            alpha: pour.is_some() as i32 as f32,
            pour,
            thumbs: HashMap::new(),
            big: None,
            look: None,
            ui,
            layer,
            behind,
            model,
            keys: o.keys.then(|| (if s.alt_tab_same { keyhook::over_tab() } else { String::new() }, crate::lang::is_es(&s.lang))),
            hwnds: Vec::new(),
            lay,
            boxes: Vec::new(),
            panel: [0.0; 4],
            hot: [0.0; 4],
            speed: [0.0; 4],
            shown: true,
            moving: true,
            last: Instant::now(),
            picked: (0, Instant::now()),
            pointer: None,
            hover: None,
            down: None,
            hz: o.at.hz,
        };
        v.fill(&o.list, o.kind, apps);
        v.panel = v.home();
        drop(old);
        if v.pour.is_some() {
            v.boxes.iter_mut().for_each(|b| b[4] = 1.0);
            return v;
        }
        // It comes up a little smaller, from its edge.
        let panel = v.panel;
        let (cx, cy) = (v.lay.w / 2.0, match v.side { Side::Centre => v.lay.h / 2.0, Side::Top(_) => 0.0, Side::Bottom(_) => v.lay.h });
        let small = |b: Box4, (cx, cy): (f32, f32)| [cx + (b[0] - cx) * 0.93, cy + (b[1] - cy) * 0.93, b[2] * 0.93, b[3] * 0.93];
        for b in &mut v.boxes {
            let s = small([b[0], b[1], b[2], b[3]], (cx, cy));
            *b = [s[0], s[1], s[2], s[3], 1.0];
        }
        v.hot = small(v.hot, (cx, cy));
        v.panel = small(panel, (panel[0] + cx, panel[1] + cy));
        v
    }

    /// The boxes of the windows shown: one that was there goes on from where it is.
    fn fill(&mut self, list: &List, kind: Kind, apps: &mut Apps) {
        let old: HashMap<isize, [f32; 5]> = self.hwnds.drain(..).zip(self.boxes.drain(..)).collect();
        let k = self.layer.scale;
        let icon = kind.icon(self.lay.px);
        let mut items = Vec::new();
        for (&i, c) in list.shown.iter().zip(&self.lay.cells) {
            let w = &list.all[i];
            let more = list.all.iter().filter(|o| o.app == w.app).count();
            let title = if list.group && list.only.is_none() && more > 1 { format!("{} ({more})", w.name) } else { w.title.clone() };
            self.hwnds.push(w.hwnd);
            self.boxes.push(old.get(&w.hwnd).copied().unwrap_or([c[0], c[1], c[2], c[3], 0.0]));
            items.push(SwitchItem { title: title.into(), app: w.name.as_str().into(), icon: apps.icon_at(&w.app, (icon * k).round() as u32), ..Default::default() });
            if kind == Kind::Thumbs && !self.thumbs.contains_key(&w.hwnd) {
                if let Some(t) = Thumb::new(self.layer.hwnd, w.hwnd, RECT::default(), true) {
                    self.thumbs.insert(w.hwnd, t);
                }
            }
        }
        let hwnds = &self.hwnds;
        self.thumbs.retain(|h, _| hwnds.contains(h));
        self.model.set_vec(items);
        if let Some((over, es)) = &self.keys {
            self.ui.set_keys(ModelRc::new(VecModel::from(keys(&self.lay, over, crate::lang::tr(*es)))));
        }
        self.ui.set_icon_px(icon);
        self.ui.set_query(list.query.as_str().into());
        self.hover = None;
        let had = !old.is_empty();
        self.state(list);
        if !had && let Some(c) = self.lay.cells.get(list.sel) {
            self.hot = *c;
        }
    }

    /// The window picked and the one under the pointer.
    fn state(&mut self, list: &List) {
        let h = list.picked().map_or(0, |w| w.hwnd);
        if self.picked.0 != h {
            self.picked = (h, Instant::now());
        }
        self.ui.set_hot(if h == 0 { -1 } else { list.sel as i32 });
        self.ui.set_hover(self.hover.map_or(-1, |o| o.0 as i32));
        self.ui.set_on_x(self.hover.is_some_and(|o| o.1));
        match self.lay.big {
            Some(_) if h != 0 => {
                if self.big.as_ref().is_none_or(|b| b.0 != h) {
                    // The new one is up before the old one goes.
                    let new = Thumb::new(self.layer.hwnd, h, RECT::default(), true).map(|t| (h, t));
                    self.moving = true;
                    self.big = new;
                }
            }
            _ => self.big = None,
        }
        self.moving = true;
    }

    /// (the window, on its close button) under a point of the window (logical px).
    fn hit(&self, kind: Kind, x: f32, y: f32) -> Option<(usize, bool)> {
        let (x, y) = (x - self.panel[0], y - self.panel[1]);
        let i = self.lay.cells.iter().position(|c| x >= c[0] && x < c[0] + c[2] && y >= c[1] && y < c[1] + c[3])?;
        let c = self.lay.cells[i];
        // switcher.slint's X: 24 px, 5 from the right; at a picture's top, centred on a line.
        let top = c[1] + if kind == Kind::List { (c[3] - 24.0) / 2.0 } else { 5.0 };
        Some((i, kind != Kind::Icons && x >= c[0] + c[2] - 29.0 && x < c[0] + c[2] - 5.0 && y >= top && y < top + 24.0))
    }

    /// The window picked a while ago shows where it is, over the dimmed screen.
    fn look_at(&mut self, mon: RECT) {
        let (h, since) = self.picked;
        if self.look.as_ref().is_some_and(|l| l.0 == h) || since.elapsed() < LOOK {
            return;
        }
        let r = window_rect(h);
        let r = RECT { left: r.left - mon.left, top: r.top - mon.top, right: r.right - mon.left, bottom: r.bottom - mon.top };
        self.look = Thumb::new(self.behind.layer.hwnd, h, r, false).map(|t| {
            t.place(r, false, 0.0);
            (h, t, r, 0.0)
        });
        self.moving |= self.look.is_some();
    }

    /// Where the panel is to be, as big as it is now.
    fn home(&self) -> Box4 {
        let (w, h) = (self.lay.w, self.lay.h);
        if let Some((_, p)) = &self.pour {
            return [p.along(w, self.mid), if p.up { p.panel[3] - RIM - h } else { p.panel[1] + RIM }, w, h];
        }
        let low = self.layer.size.cy as f32 / self.layer.scale - MARGIN - h;
        let y = match self.side {
            // Its top stays where it came up, while what's under it has room.
            Side::Centre => self.top.min(low),
            Side::Top(_) => MARGIN,
            Side::Bottom(_) => low,
        };
        [self.mid - w / 2.0, y, w, h]
    }

    /// Everything a frame closer to where it goes.
    fn step(&mut self, dt: f32) {
        let panel = self.home();
        let near = 1.0 - (-dt * 20.0).exp();
        let mut left = 0.0f32;
        let mut go = |v: &mut f32, to: f32, unit: f32| {
            *v += (to - *v) * near;
            if (to - *v).abs() < 0.2 * unit {
                *v = to;
            }
            left = left.max((to - *v).abs());
        };
        let full = self.shown as i32 as f32;
        // (Poured out it doesn't fade: it goes back in.)
        go(&mut self.alpha, if self.pour.is_some() { 1.0 } else { full }, 0.05);
        for (v, to) in self.panel.iter_mut().zip(panel) {
            go(v, to, 1.0);
        }
        for (b, c) in self.boxes.iter_mut().zip(&self.lay.cells) {
            for (v, &to) in b.iter_mut().zip(c) {
                go(v, to, 1.0);
            }
            go(&mut b[4], 1.0, 0.05);
        }
        if let Some(l) = &mut self.look {
            go(&mut l.3, full, 0.05);
        }
        // The mark springs from box to box.
        if let Some(c) = usize::try_from(self.ui.get_hot()).ok().and_then(|i| self.lay.cells.get(i)) {
            for ((v, s), &to) in self.hot.iter_mut().zip(&mut self.speed).zip(c) {
                let n = (dt / 0.004).ceil().max(1.0);
                for _ in 0..n as i32 {
                    *s += ((to - *v) * 620.0 - *s * 36.0) * dt / n;
                    *v += *s * dt / n;
                }
                if (to - *v).abs() < 0.2 && s.abs() < 6.0 {
                    (*v, *s) = (to, 0.0);
                }
                left = left.max((to - *v).abs() + s.abs());
            }
        }
        self.moving = left > 0.0;
    }

    /// Where everything is now, to Slint and to Windows' pictures.
    fn put(&mut self) {
        let k = self.layer.scale;
        let ui = &self.ui;
        let [px, py, pw, ph] = self.panel;
        // Poured: as far as it is; its pictures go with the rest, cut where it ends.
        let (mut show, mut at, mut cut) = (self.alpha, py, None);
        if let Some((_, p)) = &mut self.pour {
            (p.panel[0], p.panel[2]) = (px - RIM, px + pw + RIM);
            let c = p.cast(ph, f32::INFINITY, k);
            (show, at, cut) = (c.reveal, py + c.rise.round() / k, Some(c.cut));
            self.layer.cast = Some(c);
        }
        ui.set_alpha(self.alpha);
        ui.set_px(px);
        ui.set_py(py);
        ui.set_pw(pw);
        ui.set_ph(ph);
        let [hx, hy, hw, hh] = self.hot;
        ui.set_hx(hx);
        ui.set_hy(hy);
        ui.set_hw(hw);
        ui.set_hh(hh);
        let big = self.lay.big.unwrap_or_default();
        ui.set_bx(big[0]);
        ui.set_by(big[1]);
        ui.set_bw(big[2]);
        ui.set_bh(big[3]);
        for (i, b) in self.boxes.iter().enumerate() {
            let Some(mut it) = self.model.row_data(i) else { continue };
            let now = (b[0], b[1], b[2], b[3], b[4]);
            if (it.x, it.y, it.w, it.h, it.alpha) != now {
                (it.x, it.y, it.w, it.h, it.alpha) = now;
                self.model.set_row_data(i, it);
            }
            if let Some(t) = self.thumbs.get(&self.hwnds[i]) {
                let pic = [b[0] + PIC.0, b[1] + PIC.1, (b[2] - PIC.2).max(1.0), (b[3] - PIC.3).max(1.0)];
                t.cut(rect((px, at), pic, k), true, show * b[4], cut);
            }
        }
        if let Some((_, t)) = &self.big {
            t.cut(rect((px, at), big, k), true, show, cut);
        }
        if let Some((_, t, r, a)) = &self.look {
            t.place(*r, false, *a);
        }
    }

    fn frame(&mut self) {
        let now = Instant::now();
        if std::mem::take(&mut self.moving) {
            // First frame after a still moment: one refresh, not the whole wait.
            let dt = (now - self.last).as_secs_f32();
            self.step(if dt > 0.1 { 1.0 / self.hz.max(30) as f32 } else { dt });
            self.put();
        }
        self.last = now;
        self.behind.frame();
        self.layer.render();
    }
}

/// The boxes, their icons and the picture beside a list, for Settings' preview of `kind`.
pub fn sample(kind: Kind, px: f32, windows: &[(&str, &str, f32, Image)], max: (f32, f32), find: bool, keys: bool) -> (Lay, Vec<SwitchItem>) {
    let lay = layout(kind, px, &windows.iter().map(|w| w.2).collect::<Vec<_>>(), max, find, keys);
    let items = windows.iter().zip(&lay.cells).map(|(w, c)| SwitchItem { x: c[0], y: c[1], w: c[2], h: c[3], alpha: 1.0, title: w.0.into(), app: w.1.into(), icon: w.3.clone() }).collect();
    (lay, items)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(wins: &[(isize, &str, &str)]) -> List {
        let win = |&(hwnd, app, title): &(isize, &str, &str)| Win { hwnd, app: app.into(), name: app.into(), title: title.into(), words: fold(&format!("{title} {app}")), aspect: 1.6 };
        let mut l = List { all: wins.iter().map(win).collect(), here: true, ..Default::default() };
        l.filter();
        l
    }

    fn picked(l: &List) -> isize {
        l.picked().map_or(0, |w| w.hwnd)
    }

    #[test]
    fn keys_pick_a_window() {
        let mut l = list(&[(1, "Edge", "Viaje a Lisboa"), (2, "Code", "main.rs"), (3, "Edge", "Música"), (4, "Edge", "Correo")]);
        l.step(1);
        assert_eq!(picked(&l), 2);
        l.step(-2);
        assert_eq!(picked(&l), 4, "round the end");
        // Only the app's; then the search, accents aside, by title or by app.
        l.sel = 0;
        l.same(1);
        assert_eq!((picked(&l), l.shown.len()), (3, 3));
        l.only = None;
        l.query = "musica".into();
        l.find();
        assert_eq!(picked(&l), 3);
        l.query = "edge".into();
        l.find();
        assert_eq!(picked(&l), 3, "not the one in front already");
        l.query = "nothing".into();
        l.find();
        assert_eq!((picked(&l), l.shown.len()), (0, 0));
        l.step(1);
        l.query.clear();
        l.find();
        assert_eq!(picked(&l), 2);
        // One closes: the one picked stays; the one picked closes: the next takes its place.
        let left = |ids: &[isize]| ids.iter().map(|&i| (i, "x".to_string())).collect::<Vec<_>>();
        l.sync(&left(&[1, 2, 4]));
        assert_eq!((picked(&l), l.shown.len()), (2, 3));
        l.sync(&left(&[1, 4]));
        assert_eq!(picked(&l), 4);
        l.sync(&left(&[4]));
        assert_eq!((picked(&l), l.here), (4, false));
        // One entry per app, each app's last used.
        let mut l = list(&[(1, "Edge", "a"), (2, "Code", "b"), (3, "Edge", "c")]);
        l.group = true;
        l.filter();
        assert_eq!(l.shown, [0, 1]);
        l.same(1);
        assert_eq!(picked(&l), 3, "the key over Tab opens the app's");
    }

    #[test]
    fn everything_fits_and_arrows_follow_the_rows() {
        crate::settings_app::headless::in_memory(); // the keys' texts are measured
        for kind in [Kind::Thumbs, Kind::Icons, Kind::List] {
            for px in [36.0, 64.0, 165.0, 220.0] {
                for n in 0..60usize {
                    for max in [(1574.0, 864.0), (1050.0, 600.0)] {
                        let aspects: Vec<f32> = (0..n).map(|i| [1.78, 0.5, 1.3, 4.0][i % 4]).collect();
                        let l = layout(kind, px, &aspects, max, true, true);
                        assert!(l.cells.iter().all(|c| c[1] + c[3] <= l.h - KEYS - INNER + 1.0), "{kind:?} {px} {n}: over the keys");
                        assert!(keys(&l, "º", |_, es| es).len() >= 2, "{kind:?} {px} {n}: how to move and to go, at least");
                        assert!(l.w <= max.0 + 0.5 && l.h <= max.1 + 0.5, "{kind:?} {px} {n}: {} x {}", l.w, l.h);
                        assert_eq!(l.cells.len(), n);
                        for (i, a) in l.cells.iter().enumerate() {
                            assert!(a[0] >= INNER - 1.0 && a[0] + a[2] <= l.w - INNER + 1.0 && a[1] + a[3] <= l.h - INNER + 1.0, "{kind:?} {px} {n}: {a:?} in {} x {}", l.w, l.h);
                            assert!(l.cells[..i].iter().all(|b| a[0] + 0.6 >= b[0] + b[2] || b[0] + 0.6 >= a[0] + a[2] || a[1] >= b[1] + b[3] || b[1] >= a[1] + a[3]), "over another");
                        }
                    }
                }
            }
        }
        // Eight pictures: two rows of four, not seven over one.
        let l = layout(Kind::Thumbs, 165.0, &[1.6; 8], (1574.0, 864.0), false, false);
        assert_eq!((toward(&l.cells, 1, 1, 0), toward(&l.cells, 1, 0, 1), toward(&l.cells, 5, 0, -1)), (Some(2), Some(5), Some(1)));
        assert_eq!((toward(&l.cells, 3, 1, 0), toward(&l.cells, 1, 0, -1)), (None, None));
    }

    #[test]
    fn it_goes_where_it_is_asked_to() {
        let mon = RECT { left: 1920, top: 0, right: 1920 + 1920, bottom: 1080 };
        let at = |edge| menu::At { dock: "main".into(), mon, scale: 1.5, hz: 60, up: edge == Position::Bottom, edge };
        let bar = Some(RECT { left: 2400, top: 990, right: 3400, bottom: 1068 });
        let on = |place: &str, edge, bar| Side::of(&Settings { alt_tab_place: place.into(), ..Default::default() }, &at(edge), bar);
        assert_eq!(on("center", Position::Bottom, bar), Side::Centre);
        assert_eq!(on("bottom", Position::Bottom, bar), Side::Bottom(60.0), "clear of the bar");
        assert_eq!((on("bottom", Position::Bottom, None), on("bottom", Position::Left, bar), on("top", Position::Bottom, bar)), (Side::Bottom(0.0), Side::Bottom(0.0), Side::Top(0.0)));
        // Poured out of an island at any end, as wide as it gets: joined and on the screen.
        for (l, r) in [(1930, 1980), (2600, 3100), (3700, 3830)] {
            let o = Origin { dock: HWND::default(), rect: RECT { left: l, top: 1000, right: r, bottom: 1060 }, radius: 18.0, bg: Default::default() };
            let (pos, size, p) = Pour::new(&o, &at(Position::Bottom), (1000.0, 500.0), "center", 0);
            let mid = (2880 - pos.x) as f32 / 1.5;
            for w in [320.0, 600.0, 1000.0] {
                let x = p.along(w, mid);
                let (a, b) = (pos.x as f32 + (x - RIM) * 1.5, pos.x as f32 + (x + w + RIM) * 1.5);
                assert!(a >= 1920.0 && b <= 3840.0 && a < r as f32 && b > l as f32 && b <= (pos.x + size.cx) as f32, "{l} {w}: {a} {b}");
            }
        }
    }

    /// The real thing over windows of its own, for a second, as PNGs in the folder `ZLAGDOCK_SHOTS`:
    /// Windows' live pictures only exist on screen. The pictures hold the panel alone.
    #[test]
    #[ignore = "opens windows; pictures to look at"]
    fn switcher_live() {
        use windows::Win32::Graphics::Gdi::*;
        use windows::Win32::UI::WindowsAndMessaging::*;
        use windows::core::{HSTRING, w};
        let out = std::path::PathBuf::from(std::env::var_os("ZLAGDOCK_SHOTS").expect("ZLAGDOCK_SHOTS: where the pictures go"));
        unsafe { _ = windows::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        platform::init();
        let mut apps = Apps::new(96);
        let app = format!("{}\\explorer.exe", std::env::var("WINDIR").unwrap());
        let sizes = [(1200, 700), (900, 700), (500, 800), (1100, 600), (800, 500), (1300, 720)];
        let titles = ["Viaje a Lisboa", "Informe semanal", "Lista de la compra", "Fotos de la playa", "Música para el viaje", "Descargas"];
        let hwnds: Vec<HWND> = sizes.iter().zip(titles).enumerate().map(|(i, (&(w, h), t))| unsafe {
            CreateWindowExW(WS_EX_NOACTIVATE, w!("STATIC"), &HSTRING::from(t), WS_OVERLAPPEDWINDOW | WS_VISIBLE, 60 + 40 * i as i32, 60 + 30 * i as i32, w, h, None, None, None, None).unwrap()
        }).collect();
        let mon = unsafe { RECT { left: 0, top: 0, right: GetSystemMetrics(SM_CXSCREEN), bottom: GetSystemMetrics(SM_CYSCREEN) } };
        // (Poured out of an island at the bottom; of one at the top, at its left.)
        let below = RECT { left: mon.right / 2 - 250, top: mon.bottom - 60, right: mon.right / 2 + 250, bottom: mon.bottom - 12 };
        let above = RECT { left: 300, top: 12, right: 700, bottom: 60 };
        for (view, from) in [("thumbs", None), ("icons", None), ("list", None), ("thumbs", Some(below)), ("list", Some(above))] {
            let s = Settings { lang: "es".into(), alt_tab_view: view.into(), ..Default::default() };
            let mut l = List { here: true, ..Default::default() };
            for (h, t) in hwnds.iter().zip(titles) {
                let r = window_rect(h.0 as isize);
                l.all.push(Win { hwnd: h.0 as isize, app: app.as_str().into(), name: "Explorador".into(), title: t.into(), words: fold(t), aspect: (r.right - r.left) as f32 / (r.bottom - r.top) as f32 });
            }
            l.filter();
            let kind = Kind::of(&s);
            let at = menu::At { dock: "main".into(), mon, scale: 1.0, hz: 60, up: true, edge: if from.is_some_and(|r| r.top < 100) { Position::Top } else { Position::Bottom } };
            let from = from.map(|rect| (Seg::Main, Origin { dock: HWND::default(), rect, radius: 20.0, bg: slint::Color::from_rgb_u8(0x20, 0x21, 0x27) }));
            let view = if from.is_some() { format!("{view}-poured") } else { view.to_string() };
            let mut o = Open { list: l, kind, px: kind.px(&s), find: true, keys: true, at, side: Side::Centre, from, behind: "dim".into(), since: Instant::now(), view: None };
            for _ in 0..2 {
                // The second time with its icons, asked for by the first.
                o.view = Some(View::new(&o, &mut apps, &s, None));
                std::thread::sleep(Duration::from_millis(150));
                apps.take_icons();
            }
            for (step, name) in ["open", "next", "find", "all"].iter().enumerate() {
                match step {
                    1 => o.list.step(1),
                    2 => {
                        o.list.query = "vi".into();
                        o.list.find();
                    }
                    3 => {
                        // Many more than when it came up.
                        o.list.query.clear();
                        for i in 0..18 {
                            let (h, t) = (hwnds[i % hwnds.len()], titles[i % titles.len()]);
                            o.list.all.push(Win { hwnd: h.0 as isize, app: app.as_str().into(), name: "Explorador".into(), title: t.into(), words: fold(t), aspect: 1.6 });
                        }
                        o.list.filter();
                    }
                    _ => {}
                }
                o.show(&mut apps);
                let mut shot = |n: &str, frames: i32| {
                    let v = o.view.as_mut().unwrap();
                    let mut times = Vec::new();
                    for f in 0..frames {
                        if f > 5 && !v.moving {
                            break;
                        }
                        slint::platform::update_timers_and_animations();
                        if let Some((_, p)) = &mut v.pour {
                            v.moving |= p.g.moving();
                            p.g.step(Instant::now());
                        }
                        let t = Instant::now();
                        v.frame();
                        times.push(t.elapsed().as_secs_f32() * 1000.0);
                        unsafe { _ = windows::Win32::Graphics::Dwm::DwmFlush() };
                    }
                    if std::env::var_os("ZLAGDOCK_TIME").is_some() {
                        times.sort_by(f32::total_cmp);
                        println!("{view} {name}{n} {}x{}: {} frames, median {:.2} ms, worst {:.2} ms", v.layer.size.cx, v.layer.size.cy, times.len(), times[times.len() / 2], times[times.len() - 1]);
                    }
                    let mut a = v.panel;
                    if v.pour.is_some() {
                        a = [0.0, 0.0, v.layer.size.cx as f32, v.layer.size.cy as f32];
                    }
                    let [px, py, w, h] = a.map(|x| x.round() as i32);
                    unsafe {
                        let (screen, mem) = (GetDC(None), CreateCompatibleDC(None));
                        let bmp = CreateCompatibleBitmap(screen, w, h);
                        SelectObject(mem, bmp.into());
                        BitBlt(mem, 0, 0, w, h, Some(screen), v.layer.pos.x + px, v.layer.pos.y + py, SRCCOPY).unwrap();
                        let mut info = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
                        let mut px = vec![0u8; (w * h * 4) as usize];
                        GetDIBits(mem, bmp, 0, h as u32, Some(px.as_mut_ptr() as _), &mut info, DIB_RGB_COLORS);
                        let rgb: Vec<u8> = px.chunks(4).flat_map(|c| [c[2], c[1], c[0]]).collect();
                        let mut e = png::Encoder::new(std::fs::File::create(out.join(format!("tab-{view}-{name}{n}.png"))).unwrap(), w as u32, h as u32);
                        e.set_color(png::ColorType::Rgb);
                        e.write_header().unwrap().write_image_data(&rgb).unwrap();
                        _ = (DeleteObject(bmp.into()), DeleteDC(mem), ReleaseDC(None, screen));
                    }
                };
                if view.starts_with("thumbs") {
                    shot("-1", 4);
                }
                if step == 0 && view.ends_with("poured") {
                    (2..6).for_each(|i| shot(&format!("-{i}"), 4));
                }
                shot("", 200);
                let v = o.view.as_ref().unwrap();
                assert!(!v.moving, "it settles");
                let [x, y, w, h] = v.panel;
                assert!(v.pour.is_some() || x >= MARGIN - 1.0 && y >= MARGIN - 1.0 && x + w + MARGIN <= v.layer.size.cx as f32 + 1.0 && y + h + MARGIN <= v.layer.size.cy as f32 + 1.0, "{name}: cut");
            }
        }
        hwnds.iter().for_each(|&h| unsafe { _ = DestroyWindow(h) });
    }
}
