//! The battery type (options/battery.json): not a widget of its own but the tray's battery
//! icon (widgets/mod.rs `HOSTED`; its options are `traySystem.power.opts`). The icon itself, in the
//! tray or taken out onto the bar, is the tray's drawing (sysicons.rs `battery_icon`, with [`look`]:
//! the percentage on it or beside it, or the time left, and its colours). This draws its hover
//! panel, with what the user picked: charge and state, time left / to full, power, energy saver,
//! uptime, Windows' power mode (clickable) and the programs using the most CPU now, with their
//! icons. Its view is ui/widgets/battery.slint (`BatteryPop`).
//! Readings come from zlagdock_core::sources::battery on one worker thread per icon (answers
//! through an `Inbox`): every `LIVE` while the pointer is on the icon or its panel (with the
//! programs, if shown), at once on `Event::Power` meanwhile. Nothing runs otherwise (the registry
//! never makes it `seen`: the tray draws the icon).
//! The programs show `topRows` at a time, the rest scroll (the wheel, or the scrollbar in its own
//! lane, as the sound mixer's); a panel too tall for one column puts its sections in two
//! (widgets/cols.rs).
use super::cols::{self, At, MAX_H, Room, Sec, block, flow, high, split, tallest};
use super::schema::{self, Schema};
use super::{IconLook, IconText, Inbox, PopView, WIn, Widget, data};
use crate::lang::is_es;
use crate::platform::resample;
use crate::ui::WData;
use zlagdock_core::bus::Event;
use zlagdock_core::settings::{Settings, WidgetInstance};
use zlagdock_core::shell::sysicons::{self, Tint};
use zlagdock_core::sources::battery::{self, App, Battery, PowerMode};
use slint::{Image, Rgba8Pixel, SharedPixelBuffer};
use std::cell::Cell;
use std::collections::HashMap;
use std::sync::LazyLock;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

/// This type's options (Settings reads the same file).
static OPTS: LazyLock<Schema> = LazyLock::new(|| Schema::parse(include_str!("options/battery.json")));

/// This type's options.json (Settings' Tray page fills an icon's options in with it).
pub(crate) fn schema() -> &'static Schema {
    &OPTS
}

/// Read again this often while seen (never, as the tray's icon: kept for a card of its own).
const REFRESH: Duration = Duration::from_secs(30);
/// ...and this often while the pointer is on it or its panel.
const LIVE: Duration = Duration::from_secs(2);
/// The programs need two samples: the second comes this soon after the first.
const PRIME: Duration = Duration::from_millis(1000);
/// The programs are dropped (and their counters closed) this long after the pointer left both the
/// card and the panel, not at once: on its way from one to the other it leaves the first before it
/// enters the second, and closing there started the list over, empty, every time.
const LINGER: Duration = Duration::from_secs(2);
/// How many programs the worker reads (the panel shows `topMax` of them).
const TOP: usize = 12;

/// Panel layout, logical px: one column's width (cols.rs lays the sections out in one or two).
const POP_W: f32 = 252.0;
const HEAD_H: f32 = 46.0;
const BAR_H: f32 = 6.0;
const ROW_H: f32 = 22.0;
const MODE_H: f32 = 52.0;
const TITLE_H: f32 = 20.0;
const APP_H: f32 = 22.0;
const GAP: f32 = 10.0;
/// The programs' scrollbar lane, at the right of their list (sound.rs's).
const LANE: f32 = 10.0;
/// A program's icon, logical px.
const ICON: f32 = 16.0;
/// What the open panel keeps (cols.rs `Room`): the sections' split.
const K_FLOW: usize = 0;

pub fn new(_inst: &WidgetInstance) -> Option<Box<dyn Widget>> {
    let (tx, rx) = channel();
    let w = BatteryW::make(tx, false);
    let i = w.inbox.clone();
    std::thread::spawn(move || worker(rx, i));
    _ = w.tx.send(Cmd::Fetch(false));
    Some(Box::new(w))
}

/// Settings' preview (widgets/mod.rs `Sample`): the panel on an invented battery (76 %, on battery
/// with 2 h 10 min left, balanced mode, three programs without icons) and the icon as the tray
/// draws it. No worker: nothing reads the battery, samples the CPU or sets the power mode.
pub fn demo(_inst: &WidgetInstance) -> Box<dyn Widget> {
    let mut w = BatteryW::make(channel().0, true);
    w.b = Battery { present: true, pct: 76, left: Some(7800), rate: -9400, uptime: 11_520, mode: Some(PowerMode::Balanced), ..Default::default() };
    Box::new(w)
}

enum Cmd {
    /// Read the battery; with the programs (`true`) or closing their counters (`false`).
    Fetch(bool),
    Mode(PowerMode),
}

/// What the worker read. `apps`: None when not asked for, or on the first sample.
struct Reading {
    b: Battery,
    apps: Option<(Vec<App>, Icons)>,
}

/// The programs' icons: one `px`-square cell per program, in order, stacked vertically
/// (BatteryPop clips each out of `d.img`), and which programs have one.
struct Icons {
    px: u32,
    has: Vec<bool>,
    atlas: Option<SharedPixelBuffer<Rgba8Pixel>>,
}

/// Ends when the widget (the Sender) is dropped.
fn worker(rx: Receiver<Cmd>, inbox: Inbox<Reading>) {
    // Icons drawn 1:1 (platform/resample.rs) at the system DPI, like the sound widget's.
    let k = (unsafe { windows::Win32::UI::HiDpi::GetDpiForSystem() } as f32 / 96.0).max(1.0);
    let px = (ICON * k).round() as u32;
    // Each exe's icon, resampled to `px` once (None: it has none).
    let mut cache: HashMap<String, Option<Vec<u8>>> = HashMap::new();
    while let Ok(first) = rx.recv() {
        let mut want_apps = None;
        for c in std::iter::once(first).chain(rx.try_iter()) {
            match c {
                Cmd::Fetch(a) => want_apps = Some(want_apps.unwrap_or(false) || a),
                Cmd::Mode(m) => {
                    battery::set_power_mode(m);
                    want_apps.get_or_insert(false);
                }
            }
        }
        let apps = match want_apps {
            Some(true) => battery::top_apps(TOP).map(|v| {
                let i = icons(&v, px, &mut cache);
                (v, i)
            }),
            _ => {
                battery::stop_apps();
                None
            }
        };
        inbox.put(Reading { b: battery::battery(), apps });
    }
    battery::stop_apps();
}

/// The atlas of `list`'s icons. An exe not seen before is read here (`source_icon` sets up the
/// shell's COM on this thread, which has none of its own), then kept.
fn icons(list: &[App], px: u32, cache: &mut HashMap<String, Option<Vec<u8>>>) -> Icons {
    for p in list.iter().filter_map(|a| a.path.as_ref()) {
        if !cache.contains_key(p) {
            let cell = zlagdock_core::shell::apps::source_icon(p).map(|i| {
                let (w, h, rgba) = &*i;
                resample::resize(rgba, *w, *h, px, px).as_bytes().to_vec()
            });
            cache.insert(p.clone(), cell);
        }
    }
    let cells: Vec<Option<&Vec<u8>>> = list.iter().map(|a| a.path.as_ref().and_then(|p| cache.get(p)).and_then(|c| c.as_ref())).collect();
    let has: Vec<bool> = cells.iter().map(Option::is_some).collect();
    let atlas = has.contains(&true).then(|| {
        let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(px, px * list.len() as u32);
        let n = (px * px * 4) as usize;
        let bytes = buf.make_mut_bytes();
        for (i, c) in cells.iter().enumerate() {
            if let Some(c) = c {
                bytes[i * n..][..n].copy_from_slice(c);
            }
        }
        buf
    });
    Icons { px, has, atlas }
}

/// The panel's parts (options' `hover`).
#[derive(Clone, Copy, Default)]
struct Hover {
    status: bool,
    bar: bool,
    time: bool,
    power: bool,
    saver: bool,
    uptime: bool,
    mode: bool,
    /// The programs using the most CPU, how many rows they get, and how many are in view.
    top: bool,
    top_max: usize,
    top_rows: usize,
    link: bool,
}

#[derive(Clone, Copy, Default)]
struct Opts {
    /// The icon's colours: the panel's battery and level bar take them too.
    tint: Tint,
    hover: Hover,
}

/// The icon's colours (options `colors`: auto, level, mono; `warn`, `crit`). Amber set under red
/// counts as red's level (else the "level" colours went green down to amber's level, red only
/// under it, and never amber).
fn tint(o: &schema::Opts) -> Tint {
    let crit = o.num("crit").clamp(0.0, 100.0);
    Tint { mode: o.pick("colors").min(2) as u8, warn: o.num("warn").clamp(0.0, 100.0).max(crit) as u8, crit: crit as u8 }
}

/// The battery icon's look (tray.rs draws it, in the tray and taken out): options `text` (none,
/// inside, beside, time) and its colours.
pub(super) fn look(opts: &serde_json::Value) -> IconLook {
    let o = OPTS.read(opts);
    IconLook { text: [IconText::None, IconText::Inside, IconText::Beside, IconText::Time][o.pick("text").min(3)], tint: tint(&o), wheel: None }
}

fn parse(opts: &serde_json::Value) -> Opts {
    let o = OPTS.read(opts);
    let h = o.obj("hover");
    Opts {
        tint: tint(&o),
        hover: Hover {
            status: h.flag("status"),
            bar: h.flag("bar"),
            time: h.flag("time"),
            power: h.flag("power"),
            saver: h.flag("saver"),
            uptime: h.flag("uptime"),
            mode: h.flag("mode"),
            top: h.flag("top"),
            top_max: (h.num("topMax") as usize).clamp(1, TOP),
            top_rows: h.num("topRows") as usize,
            link: h.flag("link"),
        },
    }
}

struct BatteryW {
    o: Opts,
    es: bool,
    b: Battery,
    /// The programs using the most CPU (None: not read yet / not asked for). A sample stays until
    /// the next one is in: the panel never empties between them.
    apps: Option<Vec<App>>,
    /// Which of them have an icon, the icons' atlas (`Icons`) and its cell size, physical px.
    has: Vec<bool>,
    icons: Image,
    icon_px: u32,
    tx: Sender<Cmd>,
    inbox: Inbox<Reading>,
    /// A dock shows a card of it (as the tray's icon, never: the tray draws it).
    seen: bool,
    /// The pointer is on the card (or the tray icon), or on the panel.
    hovered: bool,
    in_pop: bool,
    /// When to drop the programs, the pointer gone from both (`LINGER`).
    drop_at: Option<Instant>,
    /// When to read again.
    next: Instant,
    /// The programs' scroll (px from their top) and where their viewport is (`pop`'s layout, for
    /// the wheel and the scrollbar, which come through `&mut self`).
    scroll: Cell<f32>,
    view: Cell<Option<View>>,
    /// Settings' preview ([`demo`]): its card the tray's icon.
    demo: bool,
    card: WData,
}

/// The programs' viewport in the panel (content px) and how far it scrolls.
#[derive(Clone, Copy)]
struct View {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    max: f32,
}

/// "3 h 20 min", "45 min".
fn dur(s: u32) -> String {
    let (h, m) = (s / 3600, s % 3600 / 60);
    if h > 0 { format!("{h} h {m} min") } else { format!("{m} min") }
}

/// "2 d 4 h", "3 h 12 min", "8 min".
fn uptime(s: u64) -> String {
    let (d, h, m) = (s / 86400, s % 86400 / 3600, s % 3600 / 60);
    if d > 0 { format!("{d} d {h} h") } else if h > 0 { format!("{h} h {m} min") } else { format!("{m} min") }
}

/// 12.4 W ("12,4 W" in Spanish).
fn watts(mw: i32, es: bool) -> String {
    let s = format!("{:.1} W", mw.unsigned_abs() as f32 / 1000.0);
    if es { s.replace('.', ",") } else { s }
}

/// The panel's colour, the icon's (sysicons.rs `level`): 0 plain, 1 green, 2 amber, 3 red.
fn colour(b: &Battery, o: &Opts) -> u8 {
    sysicons::level(b.pct, b.plugged, b.saver, o.tint)
}

/// The line under the percentage.
fn status(b: &Battery, es: bool) -> String {
    match (b.charging, b.plugged, b.to_full, b.left) {
        (true, _, Some(s), _) => format!("{} · {}", if es { "Cargando" } else { crate::lang::en("Charging") }, if es { format!("llena en {}", dur(s)) } else { format!("full in {}", dur(s)) }),
        (true, ..) => (if es { "Cargando" } else { crate::lang::en("Charging") }).into(),
        (false, true, ..) if b.pct >= 99 => (if es { "Cargada" } else { crate::lang::en("Fully charged") }).into(),
        (false, true, ..) => (if es { "Enchufada, sin cargar" } else { crate::lang::en("Plugged in, not charging") }).into(),
        (false, false, _, Some(s)) => if es { format!("Quedan {}", dur(s)) } else { format!("{} left", dur(s)) },
        _ => (if es { "Con batería" } else { crate::lang::en("On battery") }).into(),
    }
}

fn mode_names(es: bool) -> [&'static str; 3] {
    if es { ["Eficiencia", "Equilibrado", "Rendimiento"] } else { ["Efficiency", "Balanced", "Performance"] }
}

impl BatteryW {
    fn make(tx: Sender<Cmd>, demo: bool) -> BatteryW {
        BatteryW {
            o: Opts::default(),
            es: false,
            b: Battery::default(),
            apps: None,
            has: Vec::new(),
            icons: Image::default(),
            icon_px: 0,
            tx,
            inbox: Inbox::new(),
            seen: !demo,
            hovered: false,
            in_pop: false,
            drop_at: None,
            next: Instant::now() + REFRESH,
            scroll: Cell::new(0.0),
            view: Cell::new(None),
            demo,
            card: data(0.0, &[], &[]),
        }
    }

    /// The pointer is on the card / icon or the panel: read live, with the programs.
    fn active(&self) -> bool {
        self.hovered || self.in_pop
    }

    fn want_apps(&self) -> bool {
        self.active() && self.o.hover.top
    }

    fn fetch(&mut self) {
        // While lingering the counters stay open too (closing them is `drop_apps`').
        let keep = self.o.hover.top && self.drop_at.is_some();
        _ = self.tx.send(Cmd::Fetch(self.want_apps() || keep));
        self.next = Instant::now() + if self.active() { LIVE } else { REFRESH };
    }

    /// The pointer came onto the card or the panel (its flag already set; `was`: active before):
    /// read now, unless it was already on the other.
    fn entered(&mut self, was: bool) {
        self.drop_at = None;
        if !was {
            self.scroll.set(0.0); // a panel opens at the top of its list
            self.fetch();
        }
    }

    /// Scroll the programs by `dy` px (within their range). True: they moved.
    fn scroll_by(&mut self, dy: f32) -> bool {
        let max = self.view.get().map_or(0.0, |v| v.max);
        let old = self.scroll.get();
        let new = (old + dy).clamp(0.0, max);
        self.scroll.set(new);
        new != old
    }

    /// The pointer left the card or the panel: on neither now, the programs go after `LINGER`.
    fn left(&mut self) {
        if !self.active() {
            self.drop_at = Some(Instant::now() + LINGER);
        }
    }

    /// Forget the programs and close their counters: the next hover starts from placeholders.
    fn drop_apps(&mut self) {
        self.apps = None;
        self.has.clear();
        self.icons = Image::default();
        _ = self.tx.send(Cmd::Fetch(false));
    }

    /// A power mode picked in the panel, shown at once (the worker sets it and reads back).
    fn set_mode(&mut self, m: PowerMode) -> bool {
        if self.b.mode.is_none() || self.b.mode == Some(m) {
            return false;
        }
        self.b.mode = Some(m);
        _ = self.tx.send(Cmd::Mode(m));
        true
    }

    /// The panel's rows (label, value), in order.
    fn rows(&self) -> Vec<(String, String)> {
        let (b, h, es) = (&self.b, &self.o.hover, self.es);
        let mut v = Vec::new();
        if h.time {
            match (b.charging, b.to_full, b.plugged, b.left) {
                (true, Some(s), ..) => v.push(((if es { "Hasta cargar" } else { crate::lang::en("Until full") }).into(), dur(s))),
                (false, _, false, Some(s)) => v.push(((if es { "Tiempo restante" } else { crate::lang::en("Time left") }).into(), dur(s))),
                (false, _, false, None) => v.push(((if es { "Tiempo restante" } else { crate::lang::en("Time left") }).into(), (if es { "Calculando…" } else { crate::lang::en("Estimating…") }).into())),
                _ => {}
            }
        }
        if h.power && b.rate != 0 {
            let label = if b.rate > 0 { if es { "Cargando a" } else { crate::lang::en("Charging at") } } else if es { "Consumo" } else { crate::lang::en("Drawing") };
            v.push((label.into(), watts(b.rate, es)));
        }
        if h.saver {
            let on = match (b.saver, es) {
                (true, true) => "Activado",
                (true, false) => "On",
                (false, true) => "Desactivado",
                (false, false) => "Off",
            };
            v.push(((if es { "Ahorro de energía" } else { crate::lang::en("Energy saver") }).into(), on.into()));
        }
        if h.uptime {
            v.push(((if es { "Tiempo encendido" } else { crate::lang::en("Up for") }).into(), uptime(b.uptime)));
        }
        v
    }
}

impl Widget for BatteryW {
    fn configure(&mut self, inst: &WidgetInstance, s: &Settings) {
        self.o = parse(&inst.opts);
        self.es = is_es(&s.lang);
        if self.demo {
            // Its programs, named in the settings' language.
            let es = self.es;
            let app = |name: &str, cpu| App { name: name.into(), path: None, cpu };
            self.apps = Some(vec![app(if es { "Navegador" } else { crate::lang::en("Browser") }, 12.4), app(if es { "Música" } else { crate::lang::en("Music") }, 3.1), app(if es { "Correo" } else { crate::lang::en("Mail") }, 0.6)]);
            // As the tray's (`made`, `label_of`): the icon in its colours, its text on it or beside it.
            let b = &self.b;
            let now = sysicons::BatteryNow { pct: b.pct, plugged: b.plugged, charging: b.charging, saver: b.saver, left: b.left };
            let l = look(&inst.opts);
            let icon = sysicons::battery_icon(now.pct, now.plugged, now.saver, l.text == IconText::Inside, l.tint);
            self.card = crate::tray::sample_card(s, "power", icon, crate::tray::power_label(l.text, &now));
        } else if inst.place != zlagdock_core::settings::Place::Tray && self.card.w == 0.0 {
            // Taken out on the bar: a plain battery glyph holds its bubble's place until its
            // reading lands (the tray draws none at all without a battery).
            let l = look(&inst.opts);
            let icon = sysicons::battery_icon(100, true, false, l.text == IconText::Inside, l.tint);
            self.card = crate::tray::sample_card(s, "power", icon, (String::new(), false, (0.0, 0.0)));
        }
    }

    /// No card of its own: the tray draws the icon (Settings' preview: its picture, [`demo`]).
    fn view(&self) -> WData {
        self.card.clone()
    }

    fn on_event(&mut self, ev: &Event) -> bool {
        if matches!(ev, Event::Power) && (self.seen || self.active()) {
            self.fetch();
        }
        false
    }

    fn next_wake(&self) -> Option<Instant> {
        let timed = (self.seen || self.active()).then_some(self.next);
        [self.inbox.due(), timed, self.drop_at].into_iter().flatten().min()
    }

    fn on_wake(&mut self) -> bool {
        let mut changed = false;
        if self.drop_at.is_some_and(|t| Instant::now() >= t) {
            self.drop_at = None;
            if !self.active() {
                self.drop_apps();
            }
        }
        if let Some(r) = self.inbox.take() {
            let primed = self.want_apps() && r.apps.is_none();
            // A sample replaces the last one only once it's in (nothing empty between them), and
            // only while shown (not one read before the pointer left).
            if let Some((apps, icons)) = r.apps.filter(|_| self.want_apps()) {
                self.apps = Some(apps);
                self.has = icons.has;
                self.icon_px = icons.px;
                self.icons = icons.atlas.map(Image::from_rgba8).unwrap_or_default();
            }
            changed = r.b != self.b || self.active();
            self.b = r.b;
            if primed {
                // The first sample of the programs: the second one soon, not in `LIVE`.
                self.next = self.next.min(Instant::now() + PRIME);
            }
        }
        if (self.seen || self.active()) && Instant::now() >= self.next {
            self.fetch();
        }
        changed
    }

    fn input(&mut self, ev: WIn) -> bool {
        match ev {
            WIn::Move(..) if !self.hovered => {
                let was = self.active();
                self.hovered = true;
                self.entered(was);
                false
            }
            WIn::Leave => {
                self.hovered = false;
                self.left();
                false
            }
            // Clicks are the tray icon's (tray.rs `system_click`).
            _ => false,
        }
    }

    fn pop(&self, room: &Room) -> Option<PopView> {
        let (b, h, es) = (&self.b, &self.o.hover, self.es);
        if !b.present {
            return None;
        }
        let rows = self.rows();
        // Every program row is laid out from the start, filled or not: the panel keeps its size
        // while the samples come and go. `topRows` in view, the rest scroll.
        let slots = h.top_max;
        let vis = slots.min(h.top_rows.max(1));
        let (pw, two) = split(POP_W, h.top && (h.status || h.bar || !rows.is_empty()));
        let max_scroll = (slots - vis) as f32 * APP_H;
        let scroll = self.scroll.get().clamp(0.0, max_scroll);
        self.scroll.set(scroll);
        let apps: &[App] = self.apps.as_deref().unwrap_or(&[]);
        let apps = &apps[..apps.len().min(slots)];
        // The link to Windows' settings is the footer (widgets::FOOT_H): out of the columns, last,
        // as wide as the whole panel. The sections above it flow into two columns sooner by its
        // height, so the whole panel stays within MAX_H (what `room.flow` does, minus the footer).
        let foot = if h.link { GAP + super::FOOT_H } else { 0.0 };
        let secs = [
            Sec::new(h.status, pw, HEAD_H, GAP),
            Sec::new(h.bar, pw, BAR_H, GAP),
            Sec::new(!rows.is_empty(), pw, rows.len() as f32 * ROW_H, GAP),
            Sec::new(h.mode && b.mode.is_some(), pw, MODE_H, GAP),
            Sec::new(h.top, pw, TITLE_H + vis as f32 * APP_H, GAP),
        ];
        let f = flow(&secs, tallest(MAX_H - foot), two || block().is_none() && room.keep(K_FLOW, 0) > 0);
        room.keep(K_FLOW, f.split as usize);
        let w = if f.h > 0.0 { f.w } else { pw };
        let link_at = match (h.link, f.h > 0.0) {
            (false, _) => At::NONE,
            (true, true) => At { x: 0.0, y: cols::foot(f.h + GAP), w, top: false },
            (true, false) => At { x: 0.0, y: cols::foot(0.0), w, top: true },
        };
        let height = if link_at.y >= 0.0 { link_at.y + super::FOOT_H } else { f.h };
        if height <= 0.0 {
            return None;
        }
        let [status_at, bar_at, rows_at, mode_at, apps_at] = [0, 1, 2, 3, 4].map(|i| f.at[i]);
        self.view.set((apps_at.y >= 0.0).then(|| View { x: apps_at.x, y: apps_at.y + TITLE_H, w: apps_at.w, h: vis as f32 * APP_H, max: max_scroll }));
        let mode = b.mode.and_then(|m| PowerMode::ALL.iter().position(|&x| x == m)).unwrap_or(1);
        let names = mode_names(es);
        let pct = format!("{} %", b.pct);
        let st = status(b, es);
        let mut s: Vec<String> = vec![
            pct,
            st,
            (if es { "Modo de energía" } else { crate::lang::en("Power mode") }).into(),
            names[0].into(),
            names[1].into(),
            names[2].into(),
            (if es { "Programas que más CPU usan" } else { crate::lang::en("Programs using the most CPU") }).into(),
            (if es { "Nada destacable ahora mismo" } else { crate::lang::en("Nothing much right now") }).into(),
            (if es { "Configuración de batería" } else { crate::lang::en("Battery settings") }).into(),
        ];
        for (l, v) in &rows {
            s.push(l.clone());
            s.push(v.clone());
        }
        let top = apps.first().map_or(1.0, |a| a.cpu.max(10.0));
        for a in apps {
            s.push(a.name.clone());
            s.push(if a.cpu < 1.0 { "<1 %".into() } else { format!("{} %", a.cpu.round()) });
        }
        let mut n = vec![
            status_at.y,
            bar_at.y,
            b.pct as f32 / 100.0,
            colour(b, &self.o) as f32,
            b.plugged as u8 as f32,
            rows_at.y,
            rows.len() as f32,
            mode_at.y,
            mode as f32,
            apps_at.y,
            apps.len() as f32,
            link_at.y,
            slots as f32,
            self.apps.is_none() as u8 as f32,
            self.icon_px as f32,
            status_at.x,
            status_at.w,
            bar_at.x,
            bar_at.w,
            rows_at.x,
            rows_at.w,
            mode_at.x,
            mode_at.w,
            apps_at.x,
            apps_at.w,
            link_at.x,
            link_at.w,
            vis as f32,
            scroll,
            max_scroll,
            LANE,
        ];
        for (i, a) in apps.iter().enumerate() {
            n.push((a.cpu / top).clamp(0.04, 1.0));
            n.push(self.has.get(i).copied().unwrap_or(false) as u8 as f32);
        }
        let refs: Vec<&str> = s.iter().map(String::as_str).collect();
        let mut d = data(w, &refs, &n);
        d.img = self.icons.clone();
        Some(PopView { d, w, h: high(height) })
    }

    fn pop_input(&mut self, ev: WIn) -> bool {
        match ev {
            WIn::Move(..) if !self.in_pop => {
                let was = self.active();
                self.in_pop = true;
                self.entered(was);
                false
            }
            WIn::Leave => {
                self.in_pop = false;
                self.left();
                false
            }
            // The wheel on the programs' list scrolls it, a row a notch.
            WIn::Wheel(d, x, y) if d != 0 && self.view.get().is_some_and(|v| v.max > 0.0 && x >= v.x && x < v.x + v.w && y >= v.y && y < v.y + v.h) => {
                self.scroll_by(-(d as f32) / 120.0 * APP_H)
            }
            _ => false,
        }
    }

    fn pop_action(&mut self, id: &str, v: f32) -> bool {
        match id {
            // The scrollbar's lane: `v` the pointer's place on it, 0..1.
            "scroll" => {
                let max = self.view.get().map_or(0.0, |v| v.max);
                self.scroll_by(v.clamp(0.0, 1.0) * max - self.scroll.get())
            }
            "mode" => PowerMode::ALL.get(v.max(0.0) as usize).is_some_and(|&m| self.set_mode(m)),
            "settings" => {
                zlagdock_core::shell::apps::launch("ms-settings:batterysaver".into());
                false
            }
            _ => false,
        }
    }

    fn seen(&mut self, on: bool) {
        let was = self.seen;
        self.seen = on;
        if on && !was {
            self.fetch(); // shown again: read now, not in REFRESH
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bat(pct: u8, plugged: bool, charging: bool) -> Battery {
        Battery { present: true, pct, plugged, charging, ..Default::default() }
    }

    #[test]
    fn looks() {
        // The panel's colours are the icon's (sysicons.rs `level`, with the user's thresholds).
        let o = parse(&serde_json::json!({ "colors": "level", "warn": 30, "crit": 15 }));
        assert_eq!(colour(&bat(80, false, false), &o), 1);
        assert_eq!(colour(&bat(25, false, false), &o), 2);
        assert_eq!(colour(&bat(10, false, false), &o), 3);
        assert_eq!(colour(&bat(10, true, true), &o), 1);
        // Amber set under red: red from its own level (25 % red, not green), green above it.
        let o = parse(&serde_json::json!({ "colors": "level", "warn": 10, "crit": 30 }));
        assert_eq!((colour(&bat(25, false, false), &o), colour(&bat(35, false, false), &o)), (3, 1));
        let st = parse(&serde_json::json!({ "crit": 15 }));
        assert_eq!(colour(&bat(80, false, false), &st), 0);
        assert_eq!(colour(&Battery { saver: true, ..bat(80, false, false) }, &st), 2);
        assert_eq!(colour(&Battery { saver: true, ..bat(10, false, false) }, &st), 3);
        assert_eq!(colour(&bat(10, false, false), &parse(&serde_json::json!({ "colors": "mono" }))), 0);
        // What goes with the icon.
        let l = |t: &str| look(&serde_json::json!({ "text": t })).text;
        assert_eq!((l("inside"), l("beside"), l("time"), l("pct")), (IconText::Inside, IconText::Beside, IconText::Time, IconText::None));
    }

    #[test]
    fn texts() {
        assert_eq!(dur(12_000), "3 h 20 min");
        assert_eq!(uptime(2 * 86400 + 4 * 3600 + 59), "2 d 4 h");
        assert_eq!(watts(-12_400, true), "12,4 W");
        assert_eq!(status(&Battery { to_full: Some(3900), ..bat(60, true, true) }, false), "Charging · full in 1 h 5 min");
        assert_eq!(status(&bat(100, true, false), true), "Cargada");
        assert_eq!(status(&Battery { left: Some(600), ..bat(40, false, false) }, true), "Quedan 10 min");
    }

    #[test]
    fn schema_defaults() {
        let o = parse(&serde_json::Value::Null);
        // As the tray's battery always looked: nothing with it, status colours.
        assert_eq!((o.tint, look(&serde_json::Value::Null).text), (Tint::default(), IconText::None));
        // The programs are off unless asked for (they sample the CPU while the panel is open).
        assert!(o.hover.status && !o.hover.top && o.hover.mode && !o.hover.saver);
        assert_eq!((o.hover.top_max, o.hover.top_rows), (5, 5));
    }

    #[test]
    fn panel_columns() {
        // Everything on, 8 programs (5 in view): one column; all 8 in view and it's too tall: two
        // columns of sections.
        let mut w = BatteryW {
            o: parse(&serde_json::json!({ "hover": { "saver": true, "top": true, "topMax": 8 } })),
            es: false,
            b: Battery { mode: Some(PowerMode::ALL[1]), rate: -9000, left: Some(3600), ..bat(60, false, false) },
            apps: None,
            has: Vec::new(),
            icons: Image::default(),
            icon_px: 0,
            tx: channel().0,
            inbox: Inbox::new(),
            seen: false,
            hovered: false,
            in_pop: false,
            drop_at: None,
            next: Instant::now(),
            scroll: Cell::new(0.0),
            view: Cell::new(None),
            demo: false,
            card: data(0.0, &[], &[]),
        };
        let p = w.pop(&Room::default()).unwrap();
        // 46 + 6 + 4 rows + 52 + (20 + 5 programs in view), 10 apart, then the footer (30) 10
        // below; one column, the other 3 programs scroll.
        assert_eq!((p.w, p.h), (252.0, 46.0 + 6.0 + 88.0 + 52.0 + 130.0 + 40.0 + 10.0 + 30.0));
        assert_eq!(w.view.get().map(|v| (v.h, v.max)), Some((110.0, 66.0)));
        assert!(w.scroll_by(1000.0) && w.scroll.get() == 66.0 && !w.scroll_by(10.0));
        w.o.hover.top_rows = 8;
        let p = w.pop(&Room::default()).unwrap();
        // Status, bar, rows, mode on the left (222), the programs (196) on the right; the footer
        // under both, as wide as the panel.
        assert_eq!((p.w, p.h), (524.0, 222.0 + 10.0 + 30.0));
    }

}
