//! A big update's announcement (ui/settings/show.slint): what's new, acted out by Z LAG Dock itself. The
//! bar, its widgets' panels and the Start menus are the real ones, drawn in memory
//! (`platform::in_memory`) on a make-believe monitor the size of the window, over the user's own
//! wallpaper and with their apps; the widgets show their invented samples. A script ([`CHAPTERS`])
//! moves the pointer and opens things; every frame goes to Slint as a picture of the rows that hold
//! something ([`Stage::compose`]).
//!
//! It lives while its sheet is open: closed, everything it made is dropped. With Windows' animations
//! off there's nothing to act out: the news are a list as always (news.rs).
use super::cfg::Store;
use crate::apps::Apps;
use crate::bar::dock::{Dock, Monitor};
use crate::bar::layout::Seg;
use crate::platform::{Layered, Msg};
use crate::popups::pour::Pour;
use crate::popups::start::{Start, bento};
use crate::popups::{menu, quick, switcher};
use crate::ui::{KitSheets, SettingsUi, Show as Ui};
use crate::widgets::Registry;
use crate::widgets::grow::{Origin, RIM};
use zlagdock_core::presets;
use zlagdock_core::settings::{Position, Settings, StartBlock};
use slint::{ComponentHandle, Image, ModelRc, Rgba8Pixel, SharedPixelBuffer, VecModel, Weak};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::RECT;

/// The window (logical px) the scenes are measured for: a smaller or bigger one scales them.
const ROOM: (f32, f32) = (1040.0, 760.0);

#[derive(Clone, Copy, PartialEq)]
enum At {
    /// A widget of this kind, Start's button, the first or the last app.
    Widget(&'static str),
    Start,
    First,
    Last,
    /// From where it is, by this much (logical px).
    By(f32, f32),
}

#[derive(Clone, Copy, PartialEq)]
enum Act {
    /// The bar in this template, this much bigger: the one there goes off the screen, this one comes.
    Look(&'static str, f32),
    /// The pointer goes there in this many ms.
    Point(At, u64),
    Hide,
    /// A press where it is, and what it does: a widget's panel, a Start menu, or closing what's open.
    Panel(&'static str),
    Menu(&'static str),
    Close,
    /// The blocks in another of their arrangements.
    Blocks(usize),
    /// Write in Start's search.
    Write,
    Line(i32),
    Tabs(bool),
    Tab(i32),
}
use Act::*;

/// The chapters: how long each lasts and what happens when (ms from its start). The last one stays.
const CHAPTERS: [(u64, &[(u64, Act)]); 6] = [
    (4700, &[(1700, Look("island", 1.0))]),
    (
        13000,
        &[
            (0, Look("island", 1.0)),
            (300, Point(At::Widget("system"), 900)),
            (1300, Panel("system")),
            (1900, Point(At::By(70.0, -170.0), 900)),
            (4300, Point(At::Widget("media"), 800)),
            (5200, Panel("media")),
            (5800, Point(At::By(60.0, -150.0), 900)),
            (8000, Point(At::Widget("clock"), 900)),
            (9000, Panel("clock")),
            (9600, Point(At::By(-40.0, -190.0), 900)),
            (11900, Close),
            (12300, Hide),
        ],
    ),
    (
        19400,
        &[
            (0, Look("island", 0.76)),
            (500, Point(At::Start, 900)),
            (1500, Menu("board")),
            (2300, Point(At::By(120.0, -230.0), 1100)),
            (4700, Point(At::Start, 800)),
            (5600, Close),
            (6300, Line(1)),
            (6500, Menu("search")),
            (7600, Write),
            (10200, Close),
            (10900, Line(2)),
            (11200, Menu("bento")),
            (12000, Point(At::By(-160.0, -260.0), 1300)),
            (13700, Blocks(4)),
            (15300, Blocks(5)),
            (16900, Blocks(3)),
            (17500, Point(At::Start, 900)),
            (18700, Close),
            (18900, Hide),
        ],
    ),
    (
        8200,
        &[(0, Look("island", 1.0)), (600, Tabs(true)), (1400, Tab(1)), (2100, Tab(2)), (2900, Tab(3)), (3700, Tab(4)), (4500, Tab(5)), (5400, Tab(2)), (7600, Tabs(false))],
    ),
    (
        13600,
        &[
            (0, Look("island-glass", 1.0)),
            (3000, Look("mac-dock", 1.0)),
            (3700, Point(At::First, 500)),
            (4300, Point(At::Last, 1500)),
            (5900, Hide),
            (6200, Look("liquid", 1.1)),
            (8800, Look("music", 1.1)),
            (11300, Look("island", 1.1)),
        ],
    ),
    (1000, &[(0, Look("island", 1.1)), (0, Hide)]),
];

/// The bar comes in and goes off (s).
const POP: f32 = 0.9;
const OFF: f32 = 0.26;
/// Between one island and the next.
const STEP: f32 = 0.055;

/// How far off its place an island is, `t` s into coming (1 off the screen, 0 there): a spring that
/// goes a little past.
fn spring(t: f32) -> f32 {
    if t <= 0.0 {
        return 1.0;
    }
    let (w, z) = (13.0f32, 0.58f32);
    let d = w * (1.0 - z * z).sqrt();
    (-z * w * t).exp() * ((d * t).cos() + z * w / d * (d * t).sin())
}

/// Room at the top for the window's own buttons, over a bar up there (logical px).
const HEAD: f32 = 46.0;

/// Start's blocks in their arrangement `i`, the most used apps where the user's files would be.
fn blocks(i: usize) -> Vec<StartBlock> {
    let mut all = bento::style(i, true);
    all.iter_mut().filter(|b| b.kind == "files").for_each(|b| b.kind = "used".into());
    all
}

/// The template `id` over the user's own settings: what they'd have with it, less a few things so
/// it can be seen whole in a window.
fn dressed(user: &Settings, id: &str) -> Settings {
    let mut s = presets::theme(id).map_or_else(|| user.clone(), |th| presets::apply_theme(user, th, None, &|k| quick::defaults(k).unwrap_or_default()));
    // Nothing of theirs but their apps: no files, no search of their disk.
    (s.search_index, s.start_files, s.per_monitor, s.hover_label) = (false, false, false, false);
    s.start_blocks = blocks(0);
    if id == "island" {
        s.widgets.retain(|w| !["ai", "peripherals"].contains(&w.kind.as_str()));
        for w in &mut s.widgets {
            match w.kind.as_str() {
                "system" => w.opts["show"] = serde_json::json!(["cpu", "ram", "gpu"]),
                "clock" => w.opts["dateStyle"] = "short".into(),
                _ => {}
            }
        }
    }
    s
}

struct Glide {
    from: (f32, f32),
    to: (f32, f32),
    since: Instant,
    ms: u64,
}

impl Glide {
    fn now(&self, now: Instant) -> (f32, f32) {
        let t = (now.saturating_duration_since(self.since).as_secs_f32() * 1000.0 / self.ms.max(1) as f32).min(1.0);
        let e = if t < 0.5 { 4.0 * t * t * t } else { 1.0 - (2.0 - 2.0 * t).powi(3) / 2.0 };
        // A hand moves along a slight curve.
        let bow = (e * (1.0 - e)) * 0.18;
        let (dx, dy) = (self.to.0 - self.from.0, self.to.1 - self.from.1);
        (self.from.0 + dx * e + dy * bow, self.from.1 + dy * e - dx * bow)
    }
}

/// The make-believe monitor: a bar, what opens from it, the pointer.
struct Stage {
    user: Settings,
    s: Settings,
    dock: Dock,
    reg: Registry,
    start: Start,
    apps: Apps,
    size: (i32, i32),
    /// The window's px per logical one, and that times how the scenes scale with its size.
    k: (f32, f32),
    look: (&'static str, f32),
    next: Option<(&'static str, f32)>,
    /// The bar comes in since then, or goes off.
    pop: (Instant, bool),
    wall: SharedPixelBuffer<Rgba8Pixel>,
    buf: SharedPixelBuffer<Rgba8Pixel>,
    /// Alt + Tab out of the apps' island (in the window's logical px), and where that starts.
    tabs: Option<(Seg, Pour, (f32, f32))>,
    glide: Glide,
    write: Vec<char>,
    wrote: Instant,
    last: Instant,
}

/// Where the apps and Start's lists come from: this PC's (the tests: invented ones).
type Source = Rc<dyn Fn(i32) -> (Apps, Start)>;

impl Stage {
    fn new(user: Settings, source: &Source, size: (i32, i32), k: f32, wall: SharedPixelBuffer<Rgba8Pixel>, now: Instant) -> Stage {
        crate::platform::in_memory();
        let zoom = k * (size.0 as f32 / k / ROOM.0).min(size.1 as f32 / k / ROOM.1);
        let look = ("island", 1.0);
        let s = dressed(&user, look.0);
        let (mut apps, start) = source((64.0 * zoom) as i32);
        apps.set_settings(&s);
        let (dock, reg) = bar(&s, &mut apps, size, zoom * look.1, &wall);
        let mid = (size.0 as f32 * 0.5, size.1 as f32 * 0.62);
        // Off the screen until the script brings it.
        Stage { user, s, dock, reg, start, apps, size, k: (k, zoom), look: ("", 0.0), next: None, pop: (now - Duration::from_secs(9), true), wall, buf: SharedPixelBuffer::new(0, 0), tabs: None, glide: Glide { from: mid, to: mid, since: now, ms: 1 }, write: Vec::new(), wrote: now, last: now }
    }

    fn close(&mut self) {
        self.reg.close();
        self.start.close();
        self.tabs = None;
        self.write.clear();
    }

    fn act(&mut self, a: Act, now: Instant, ui: &Ui) {
        let press = || ui.set_presses(ui.get_presses() + 1);
        match a {
            Look(id, zoom) => {
                if self.next.unwrap_or(self.look) != (id, zoom) {
                    self.close();
                    self.next = Some((id, zoom));
                    if !self.pop.1 {
                        self.pop = (now, true);
                    }
                }
            }
            Point(at, ms) => {
                let from = self.glide.now(now);
                if let Some(to) = self.place(at, from) {
                    // It comes from the middle of the window.
                    self.glide = Glide { from, to, since: now, ms };
                    ui.set_pointer(true);
                }
            }
            Hide => ui.set_pointer(false),
            Panel(kind) => {
                press();
                self.reg.close();
                if let Some((slot, a)) = self.reg.slot_of_kind(kind).and_then(|i| Some((i, self.dock.widget_anchor(i)?))) {
                    self.reg.toggle(slot, a);
                }
            }
            Menu(menu) => {
                press();
                self.s.start_menu = menu.into();
                let d = &self.dock;
                let at = menu::At { dock: d.mon.key.clone(), mon: d.mon.rect, scale: d.mon.scale, hz: d.mon.hz, up: self.s.position == Position::Bottom, edge: d.edge() };
                self.start.show(&mut self.apps, d.tray_ctx().bar, d.start_origin(), d.start_x(), &at, &self.s);
            }
            Close => {
                press();
                self.close();
            }
            Blocks(i) => self.start.restyle(blocks(i), &mut self.apps),
            Write => {
                self.write = self.start.a_name().to_lowercase().chars().take(4).collect();
                self.write.reverse();
                self.wrote = now;
            }
            Line(i) => ui.set_line(i),
            Tabs(on) => {
                ui.set_tabs(on);
                if !on {
                    self.tabs.iter_mut().for_each(|t| t.1.g.head(0.0));
                } else if let Some((seg, o)) = self.dock.apps_island() {
                    let (d, k) = (&self.dock, self.k.0);
                    let at = menu::At { dock: d.mon.key.clone(), mon: d.mon.rect, scale: k, hz: d.mon.hz, up: self.s.position == Position::Bottom, edge: d.edge() };
                    let o = Origin { radius: o.radius * d.mon.scale / k, ..o };
                    let (pos, _, p) = Pour::new(&o, &at, (ui.get_tabs_w(), ui.get_tabs_h()), "center", 0);
                    ui.set_hot(0);
                    self.tabs = Some((seg, p, (pos.x as f32 / k, pos.y as f32 / k)));
                }
            }
            Tab(i) => ui.set_hot(i),
        }
    }

    /// Where `at` is, window px.
    fn place(&self, at: At, from: (f32, f32)) -> Option<(f32, f32)> {
        let mid = |r: RECT| ((r.left + r.right) as f32 / 2.0, (r.top + r.bottom) as f32 / 2.0);
        let bar = mid(self.dock.tray_ctx().bar).1;
        let z = self.k.1;
        Some(match at {
            At::Widget(kind) => mid(self.dock.widget_anchor(self.reg.slot_of_kind(kind)?)?.card),
            At::Start => (self.dock.start_x() as f32 + 9.0 * z, bar),
            At::First => (self.dock.tile_anchor(0, 0.0)?.x as f32, bar),
            At::Last => (self.dock.tile_anchor(self.apps.view("main").len().checked_sub(1)?, 0.0)?.x as f32, bar),
            At::By(dx, dy) => (from.0 + dx * z, from.1 + dy * z),
        })
    }

    /// A frame, given to `ui`. False: nothing moves.
    fn frame(&mut self, now: Instant, ui: &Ui) {
        let dt = now.saturating_duration_since(self.last).as_secs_f32().clamp(0.001, 0.05);
        self.last = now;
        let since = now.saturating_duration_since(self.pop.0).as_secs_f32();
        if self.pop.1
            && since >= OFF
            && let Some(look) = self.next.take()
        {
            self.s = dressed(&self.user, look.0);
            crate::ui::set_panel_look(&self.s);
            self.apps.set_settings(&self.s);
            (self.dock, self.reg) = bar(&self.s, &mut self.apps, self.size, self.k.1 * look.1, &self.wall);
            self.look = look;
            self.pop = (now, false);
            let name = presets::theme(look.0).map_or("", |t| if crate::lang::is_es(&self.s.lang) { t.words.1 } else { crate::lang::en(t.words.0) });
            ui.set_look(name.into());
        }
        if self.apps.take_icons() {
            self.dock.set_tiles(&self.apps);
            self.start.icons(&mut self.apps);
        }
        if !self.write.is_empty() && now.saturating_duration_since(self.wrote) >= Duration::from_millis(170) {
            self.wrote = now;
            if let Some(c) = self.write.pop() {
                self.start.msg(Msg::Char(c as u32), &mut self.apps);
            }
        }
        // The pointer on the bar, as a real one: names, the magnifier, what lights up.
        let (x, y) = self.glide.now(now);
        ui.set_cx(x / self.k.0);
        ui.set_cy(y / self.k.0);
        let l = self.dock.layer.pos;
        let there = ui.get_pointer() && !self.pop.1;
        _ = self.dock.on_msg(if there { Msg::Move(x as i32 - l.x, y as i32 - l.y) } else { Msg::Leave });

        // What the bar's own loop does in a frame (app.rs).
        self.reg.wake_due(now, false);
        if let Some(l) = self.reg.take_layout() {
            self.dock.set_widgets(l);
        }
        self.reg.grow(now);
        self.start.grow(now);
        self.tabs.iter_mut().for_each(|t| t.1.g.step(now));
        self.dock.set_start_open(self.start.is_open());
        self.dock.part(self.reg.grown(self.dock.hwnd()));
        self.dock.pour(self.start.poured(self.dock.hwnd()), self.tabs.iter().map(|t| (t.0, t.1.g.t().max(0.0))).collect());
        self.dock.step(dt, None);
        self.reg.follow(&self.dock);
        self.start.follow(&self.dock);
        slint::platform::update_timers_and_animations();
        self.reg.frame();
        self.start.panels(&mut self.reg, &self.s, &mut self.apps);
        self.start.frame(&mut self.apps);
        self.dock.render();
        self.tab(ui);
        self.compose(now, ui);
    }

    /// Alt + Tab as far out of its island as it is, for `ui` to draw.
    fn tab(&mut self, ui: &Ui) {
        if self.tabs.as_ref().is_some_and(|t| t.1.g.gone()) {
            self.tabs = None;
        }
        let Some((_, p, (x, y))) = &mut self.tabs else { return ui.set_poured(Default::default()) };
        let h = ui.get_tabs_h();
        ui.set_poured(p.shape(h, f32::INFINITY, self.k.0));
        (ui.set_pour_x(*x), ui.set_pour_y(*y));
        (ui.set_tabs_x(p.panel[0] + RIM), ui.set_tabs_y(if p.up { p.panel[3] - RIM - h } else { p.panel[1] + RIM }));
    }

    /// The rows with something on them, as `ui`'s picture over the wallpaper.
    fn compose(&mut self, now: Instant, ui: &Ui) {
        let (w, h) = self.size;
        let layers: Vec<&Layered> = self.start.layers().chain(self.reg.layers()).collect();
        let all = || layers.iter().copied().chain([&self.dock.layer]);
        let (top, bottom) = all().fold((h, 0), |(a, b), l| (a.min(l.pos.y), b.max(l.pos.y + l.size.cy)));
        let (top, bottom) = (top.clamp(0, h), bottom.clamp(0, h));
        // Slint's copy goes first: kept, writing on the buffer would copy it whole.
        ui.set_picture(Image::default());
        let rows = (bottom - top).max(0) as u32;
        if (self.buf.width(), self.buf.height()) != (w as u32, rows) {
            self.buf = SharedPixelBuffer::new(w as u32, rows);
        }
        let px = self.buf.make_mut_slice();
        px.fill(Rgba8Pixel::default());
        // Layer `l`'s columns `x0`..`x1` (window px), moved `dy`.
        let mut put = |l: &Layered, x0: i32, x1: i32, dy: i32| {
            let from = l.picture();
            let (x0, x1) = (x0.max(l.pos.x).max(0), x1.min(l.pos.x + l.size.cx).min(w));
            if from.is_empty() || x1 <= x0 {
                return;
            }
            for j in 0..l.size.cy {
                let y = l.pos.y + j + dy;
                if y < top || y >= bottom {
                    continue;
                }
                let at = (j * l.size.cx + x0 - l.pos.x) as usize;
                let to = ((y - top) * w + x0) as usize;
                let n = (x1 - x0) as usize;
                for (p, c) in px[to..to + n].iter_mut().zip(&from[at..at + n]) {
                    c.over(p);
                }
            }
        };
        for l in &layers {
            put(l, 0, w, 0);
        }
        // Each island comes from past the edge, the middle ones first.
        let off = self.dock.layer.size.cy as f32 * 0.6;
        let way = if self.dock.edge() == Position::Top { -1.0 } else { 1.0 };
        let since = now.saturating_duration_since(self.pop.0).as_secs_f32();
        let cols = self.dock.islands();
        let ends = |i: usize| (if i == 0 { 0 } else { (cols[i - 1].1 + cols[i].0) / 2 }, if i + 1 == cols.len() { w } else { (cols[i].1 + cols[i + 1].0) / 2 });
        for i in 0..cols.len() {
            let late = (i as f32 - (cols.len() - 1) as f32 / 2.0).abs() * STEP;
            let away = match self.pop.1 {
                false if since > POP + 1.0 => 0.0,
                false => spring(since - late),
                true => (since / OFF).min(1.0).powi(2),
            };
            // Past the edge there's nothing of it, whatever its window's empty part measures.
            if away < 1.0 {
                put(&self.dock.layer, ends(i).0, ends(i).1, (away * off * way) as i32);
            }
        }
        ui.set_top(top as f32 / self.k.0);
        ui.set_high(rows as f32 / self.k.0);
        ui.set_picture(Image::from_rgba8_premultiplied(self.buf.clone()));
    }
}

/// The bar in settings `s` on a `size` monitor at `scale`, with the widgets' samples.
fn bar(s: &Settings, apps: &mut Apps, size: (i32, i32), mut scale: f32, wall: &SharedPixelBuffer<Rgba8Pixel>) -> (Dock, Registry) {
    // Many apps: smaller until it all fits.
    for _ in 0..8 {
        let made = bar_at(s, apps, size, scale, wall);
        if !made.0.tight() {
            return made;
        }
        scale *= 0.92;
    }
    bar_at(s, apps, size, scale, wall)
}

fn bar_at(s: &Settings, apps: &mut Apps, size: (i32, i32), scale: f32, wall: &SharedPixelBuffer<Rgba8Pixel>) -> (Dock, Registry) {
    let top = if s.position == Position::Top { (HEAD * size.1 as f32 / ROOM.1) as i32 } else { 0 };
    let mon = Monitor { rect: RECT { left: 0, top, right: size.0, bottom: size.1 }, key: "main".into(), device: String::new(), scale, hz: 60 };
    if apps.view("main").is_empty() {
        apps.set_docks(std::slice::from_ref(&mon));
    }
    let mut r = Registry::samples();
    r.sync(s);
    let mut d = Dock::headless(mon, s);
    r.apply(&d.ui);
    d.set_tiles(apps);
    if let Some(l) = r.take_layout() {
        d.set_widgets(l);
    }
    // The tests have no wallpaper of their own to bake the glass from.
    #[cfg(test)]
    d.glass_over(wall);
    _ = wall;
    (d, r)
}

struct On {
    size: (i32, i32),
    chapter: usize,
    /// When it started, and the next of its acts.
    since: Instant,
    next: usize,
    stage: Option<Stage>,
    wall: Option<Receiver<SharedPixelBuffer<Rgba8Pixel>>>,
    drawn: Instant,
}

#[derive(Clone)]
pub struct Show {
    ui: Weak<SettingsUi>,
    store: Store,
    source: Source,
    on: Rc<RefCell<Option<On>>>,
    /// A chapter asked for.
    go: Rc<std::cell::Cell<Option<usize>>>,
}

impl Show {
    /// `away`: it was left for "islands" or "news".
    pub fn new(ui: &SettingsUi, store: &Store, away: impl Fn(&str) + 'static) -> Show {
        Show::with(ui, store, Rc::new(|px| (Apps::new(px), Start::default())), away)
    }

    fn with(ui: &SettingsUi, store: &Store, source: Source, away: impl Fn(&str) + 'static) -> Show {
        let me = Show { ui: ui.as_weak(), store: store.clone(), source, on: Default::default(), go: Default::default() };
        let g = ui.global::<Ui>();
        // "0.5": the big number, not the build's.
        g.set_version(env!("ZLAGDOCK_VERSION").split('.').take(2).collect::<Vec<_>>().join(".").into());
        let go = me.go.clone();
        g.on_go(move |i| go.set(usize::try_from(i).ok()));
        let weak = ui.as_weak();
        g.on_leave(move |to| {
            if let Some(ui) = weak.upgrade() {
                ui.global::<KitSheets>().set_open("".into());
            }
            away(&to);
        });
        me
    }

    /// Windows' animations are on: without them it can't be.
    pub fn can() -> bool {
        cfg!(test) || crate::bar::arrange::animations()
    }

    pub fn open(&self, now: Instant) {
        let Some(ui) = self.ui.upgrade() else { return };
        let s = self.store.current();
        let g = ui.global::<Ui>();
        let t = crate::lang::tr(crate::lang::is_es(&s.lang));
        let (lay, items) = super::alttab::made_up(switcher::Kind::Thumbs, 6, 118.0, (860.0, 470.0), true, true, t);
        g.set_keys(ModelRc::new(VecModel::from(switcher::keys(&lay, "", t))));
        g.set_items(ModelRc::new(VecModel::from(items)));
        g.set_tabs_w(lay.w);
        g.set_tabs_h(lay.h);
        g.set_wall(Image::default());
        *self.on.borrow_mut() = Some(On { size: (0, 0), chapter: 0, since: now, next: 0, stage: None, wall: None, drawn: now });
        self.go.set(Some(0));
        ui.global::<KitSheets>().set_open("show".into());
    }

    /// Once per turn of the loop. True: it moves, draw again at once.
    pub fn frame(&self, now: Instant) -> bool {
        let Some(ui) = self.ui.upgrade() else { return false };
        let mut on = self.on.borrow_mut();
        if ui.global::<KitSheets>().get_open() != "show" {
            if on.take().is_some() {
                // Its pictures go too, and the panels' look is the settings' again.
                let g = ui.global::<Ui>();
                (g.set_picture(Image::default()), g.set_wall(Image::default()), g.set_items(Default::default()));
                crate::ui::set_panel_look(&self.store.current());
            }
            return false;
        }
        let Some(o) = on.as_mut() else { return false };
        let g = ui.global::<Ui>();
        let size = ui.window().size();
        let (size, k) = ((size.width as i32, size.height as i32), ui.window().scale_factor());
        if size.0 < 100 || size.1 < 100 {
            return false; // minimized
        }
        if size != o.size {
            (o.size, o.stage) = (size, None);
            let (to, wall) = channel();
            o.wall = Some(wall);
            std::thread::spawn(move || {
                _ = to.send(crate::bar::glass::wallpaper(RECT { left: 0, top: 0, right: size.0, bottom: size.1 }));
                _ = slint::invoke_from_event_loop(|| {}); // wakes the loop
            });
        }
        if let Some(wall) = o.wall.as_ref().and_then(|w| w.try_recv().ok()) {
            o.wall = None;
            g.set_wall(Image::from_rgba8_premultiplied(wall.clone()));
            o.stage = Some(Stage::new(self.store.current(), &self.source, size, k, wall, now));
            // The words started already: the script does too, from here.
            self.go.set(self.go.get().or(Some(o.chapter)));
        }
        let Some(st) = &mut o.stage else { return false };
        // More frames than this can't be told apart, and each costs.
        if now.saturating_duration_since(o.drawn) < Duration::from_millis(7) {
            return true;
        }
        o.drawn = now;
        let ms = now.saturating_duration_since(o.since).as_millis() as u64;
        let last = CHAPTERS.len() - 1;
        if self.go.get().is_none() && ms >= CHAPTERS[o.chapter].0 && o.chapter < last {
            self.go.set(Some(o.chapter + 1));
        }
        if let Some(i) = self.go.take() {
            (o.chapter, o.since, o.next) = (i.min(last), now, 0);
            st.close();
            g.set_chapter(o.chapter as i32);
            g.set_line(0);
            (g.set_tabs(false), g.set_pointer(false));
        }
        let ms = now.saturating_duration_since(o.since).as_millis() as u64;
        let (long, acts) = CHAPTERS[o.chapter];
        while let Some((_, a)) = acts.get(o.next).filter(|a| a.0 <= ms) {
            o.next += 1;
            st.act(*a, now, &g);
        }
        g.set_along((ms as f32 / long as f32).min(1.0));
        st.frame(now, &g);
        // The end stays as it is: nothing runs while it waits.
        o.chapter < last || ms < 2600
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use slint::platform::{Platform, WindowAdapter, WindowEvent};
    use slint::Rgb8Pixel;
    use std::cell::Cell;
    use std::io::Write as _;

    /// A clock that goes as the film does, not as this PC draws it.
    struct Film(Rc<Cell<Duration>>);
    impl Platform for Film {
        fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
            Ok(crate::platform::new_window())
        }
        fn duration_since_start(&self) -> Duration {
            self.0.get()
        }
    }

    /// The announcement as a video, `ZLAGDOCK_FILM` (an .mp4: needs ffmpeg), with invented apps:
    /// `ZLAGDOCK_FILM=<file> cargo test -p zlagdock-dock the_show_as_a_film --
    /// --ignored`. `ZLAGDOCK_FROM`: and `ZLAGDOCK_TO`: only those chapters; `ZLAGDOCK_SCALE`: the screen's.
    #[test]
    #[ignore = "a video to look at"]
    fn the_show_as_a_film() {
        let var = |k: &str| std::env::var(k).ok().and_then(|v| v.parse::<f32>().ok());
        let (from, to, k) = (var("ZLAGDOCK_FROM").unwrap_or(0.0) as i32, var("ZLAGDOCK_TO").unwrap_or(9.0) as i32, var("ZLAGDOCK_SCALE").unwrap_or(1.0));
        let clock = Rc::new(Cell::new(Duration::ZERO));
        slint::platform::set_platform(Box::new(Film(clock.clone()))).unwrap();
        const APPS: [&str; 30] = [
            "Navegador", "Correo", "Calendario", "Notas", "Música", "Fotos", "Terminal", "Editor de código", "Mensajes", "Hojas de cálculo", "Mapas", "Agenda", "Archivador", "Bloc de dibujo", "Calculadora", "Cámara", "Contactos", "Diccionario", "Finanzas",
            "Juegos", "Lector de PDF", "Libros", "Navaja suiza", "Podcasts", "Presentaciones", "Reloj", "Tareas", "Traductor", "Videollamadas", "Zonas horarias",
        ];
        let dir = std::env::temp_dir().join(format!("Z LAG Dock-test-show-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let list: Vec<(String, String)> = APPS.iter().enumerate().map(|(i, n)| (n.to_string(), dir.join(format!("{i}.ico")).to_string_lossy().into_owned())).collect();
        list.iter().enumerate().for_each(|(i, a)| crate::popups::start::tests::plate(std::path::Path::new(&a.1), i));
        let apps = list.clone();
        let source: Source = Rc::new(move |px| {
            let mut a = Apps::invented(px, &apps[..7]);
            apps.iter().for_each(|x| _ = a.icon(&x.1));
            for _ in 0..40 {
                std::thread::sleep(Duration::from_millis(50));
                a.take_icons();
            }
            (a, crate::popups::start::tests::invented(&apps))
        });

        let s = Settings { lang: std::env::var("ZLAGDOCK_LANG").unwrap_or("es".into()), ..zlagdock_core::settings::parse(None) };
        let (ui, win) = crate::platform::create(|| SettingsUi::new().unwrap());
        quick::kit::apply(&ui, &s);
        let (w, h) = ((ROOM.0 * k) as u32, (ROOM.1 * k) as u32);
        win.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: k });
        win.set_size(slint::PhysicalSize::new(w, h));
        ui.show().unwrap();
        let store = Store::new(&ui, &s);
        let show = Show::with(&ui, &store, source, |_| {});
        let t0 = Instant::now();
        show.open(t0);
        show.frame(t0);
        while show.on.borrow().as_ref().unwrap().stage.is_none() {
            std::thread::sleep(Duration::from_millis(20));
            show.frame(t0);
        }
        show.go.set(Some(from as usize));
        let size = format!("{w}x{h}");
        let mut ff = std::process::Command::new("ffmpeg")
            .args(["-y", "-loglevel", "error", "-f", "rawvideo", "-pix_fmt", "rgb24", "-s", &size, "-r", "60", "-i", "-", "-c:v", "libx264", "-preset", "veryfast", "-crf", "17", "-pix_fmt", "yuv420p", &std::env::var("ZLAGDOCK_FILM").expect("ZLAGDOCK_FILM: the video")])
            .stdin(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let mut out = ff.stdin.take().unwrap();
        let mut px = vec![Rgb8Pixel::default(); (w * h) as usize];
        let mut each: Vec<(Duration, f32)> = Vec::new();
        for i in 1u64.. {
            let t = Duration::from_micros(i * 1_000_000 / 60);
            clock.set(t);
            let took = Instant::now();
            let on = show.frame(t0 + t);
            slint::platform::update_timers_and_animations();
            win.draw_if_needed(|r| _ = r.render(&mut px, w as usize));
            each.push((took.elapsed(), t.as_secs_f32()));
            let bytes: Vec<u8> = px.iter().flat_map(|c| [c.r, c.g, c.b]).collect();
            out.write_all(&bytes).unwrap();
            if !on || show.on.borrow().as_ref().unwrap().chapter as i32 > to {
                break;
            }
        }
        drop(out);
        assert!(ff.wait().unwrap().success());
        each.sort_by(|a, b| b.0.cmp(&a.0));
        let at = |p: usize| each[each.len() * p / 100].0;
        println!("{} frames, half under {:?}, 95 % under {:?}, {} over 16 ms; the worst (and at what second): {:?}", each.len(), at(50), at(5), each.iter().filter(|e| e.0.as_millis() > 16).count(), &each[..8]);
        _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_script_holds() {
        for (i, (long, acts)) in CHAPTERS.iter().enumerate() {
            assert!(acts.windows(2).all(|a| a[0].0 <= a[1].0), "chapter {i} in order");
            assert!(acts.iter().all(|a| a.0 < *long), "chapter {i} ends after its acts");
            // Every chapter puts its own bar on: one can go straight to it.
            assert!(acts.iter().any(|a| matches!(a.1, Look(..))), "chapter {i}");
            for a in acts.iter() {
                if let Look(id, _) = a.1 {
                    assert!(presets::theme(id).is_some(), "{id}");
                }
            }
        }
        // The widgets it points at are on the bar at that point.
        let s = dressed(&zlagdock_core::settings::parse(None), "island");
        for a in CHAPTERS[1].1 {
            if let Point(At::Widget(k), _) | Panel(k) = a.1 {
                assert!(s.widgets.iter().any(|w| w.kind == k), "{k}");
            }
        }
        assert_eq!(spring(-1.0), 1.0);
        assert!(spring(POP + 1.0).abs() < 0.01);
    }
}
