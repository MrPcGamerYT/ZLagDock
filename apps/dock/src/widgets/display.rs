//! Display (options/display.json): a sun and the brightness in the card (wheel: brightness,
//! click: Windows' display settings) and a popover with one section per monitor: its name, its
//! brightness, then only what that monitor supports (contrast, speakers, input, refresh rate,
//! colour preset, HDR, power off), each kind switchable in the options.
//! Monitors are read by zlagdock_core::sources::display on one worker thread per widget (DDC is
//! ~50 ms a command, a monitor's first capabilities read takes seconds): at start, when the
//! pointer enters the card, when the docks see WM_DISPLAYCHANGE (`Event::Displays`) and once a
//! change settles. Writes go to the same worker; a burst (slider drag, wheel) merges into the
//! latest value per control, so DDC only gets as many commands as it can take.
use super::cols::{MAX_H, Room, Sec, block, flow, high, split, tallest};
use super::schema::Schema;
use super::{Inbox, PopView, WIn, Widget, data, text_w};
use crate::lang::is_es;
use crate::platform::Button;
use crate::ui::WData;
use zlagdock_core::bus::Event;
use zlagdock_core::settings::{Settings, WidgetInstance};
use zlagdock_core::sources::display::{self, Ctl, Level, Monitor};
use serde_json::Value;
use std::sync::LazyLock;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

/// This type's options (Settings reads the same file).
static OPTS: LazyLock<Schema> = LazyLock::new(|| Schema::parse(include_str!("options/display.json")));

/// This type's options.json (the quick editor checks its edits against it).
pub(crate) fn schema() -> &'static Schema {
    &OPTS
}

pub fn new(_inst: &WidgetInstance) -> Option<Box<dyn Widget>> {
    let (tx, rx) = channel();
    let inbox = Inbox::new();
    let i = inbox.clone();
    std::thread::spawn(move || worker(rx, i));
    _ = tx.send(Cmd::Fetch(false));
    Some(Box::new(DisplayW::make(tx, inbox)))
}

/// Settings' preview: one invented monitor at 80 % with every control the options can show (it has
/// no name: the panel calls it "Display 1"). No worker: no monitor is read or set, nothing receives
/// what it sends, and only `configure` runs.
pub fn demo(_inst: &WidgetInstance) -> Box<dyn Widget> {
    let mon = Monitor {
        primary: true,
        brightness: Some(Level { cur: 80, max: 100 }),
        contrast: Some(Level { cur: 75, max: 100 }),
        volume: Some(Level { cur: 30, max: 100 }),
        muted: Some(false),
        input: Some(0x0F),
        inputs: vec![0x0F, 0x11, 0x12],
        preset: Some(0x05),
        presets: vec![0x01, 0x05, 0x08, 0x0B],
        power_off: true,
        hdr: Some(false),
        rate: 144,
        rates: vec![60, 120, 144],
        ..Default::default()
    };
    Box::new(DisplayW { mons: vec![mon], loaded: true, ..DisplayW::make(channel().0, Inbox::new()) })
}

enum Cmd {
    /// Read every monitor (true: monitors changed, retry DDC on the ones that had none).
    Fetch(bool),
    Set(String, Ctl, u32),
}

/// Sets for the same monitor and control merge (the later value wins); one read, after them.
fn coalesce(cmds: Vec<Cmd>) -> Vec<Cmd> {
    let mut out: Vec<Cmd> = Vec::with_capacity(cmds.len());
    let mut fetch: Option<bool> = None;
    for c in cmds {
        match c {
            Cmd::Fetch(plug) => fetch = Some(fetch.unwrap_or(false) | plug),
            Cmd::Set(id, ctl, v) => {
                let old = out.iter_mut().find_map(|o| match o {
                    Cmd::Set(i, c, old) if *i == id && *c == ctl => Some(old),
                    _ => None,
                });
                match old {
                    Some(old) => *old = v,
                    None => out.push(Cmd::Set(id, ctl, v)),
                }
            }
        }
    }
    out.extend(fetch.map(Cmd::Fetch));
    out
}

fn worker(rx: Receiver<Cmd>, inbox: Inbox<Vec<Monitor>>) {
    // Ends when the widget (the Sender) is dropped.
    while let Ok(first) = rx.recv() {
        let mut batch = vec![first];
        batch.extend(rx.try_iter());
        for c in coalesce(batch) {
            match c {
                Cmd::Fetch(plug) => {
                    if plug {
                        display::forget_failed();
                    }
                    inbox.put(display::monitors());
                }
                Cmd::Set(id, ctl, v) => _ = display::set(&id, ctl, v),
            }
        }
    }
}

/// Options (options/display.json): card ones at the top level, popover ones in
/// `hover`. A missing key or a wrong type keeps its default.
#[derive(Clone, Debug, PartialEq)]
struct Opts {
    show_value: bool,
    /// A pill behind the card while the pointer is over it.
    highlight: bool,
    wheel: bool,
    /// Fraction of the range per notch.
    step: f32,
    /// The wheel on the card moves every monitor (false: the first one, the primary).
    wheel_all: bool,
    /// A click on the card opens Windows' display settings.
    click: bool,
    hover: Hover,
}

#[derive(Clone, Debug, PartialEq)]
struct Hover {
    contrast: bool,
    volume: bool,
    input: bool,
    refresh: bool,
    preset: bool,
    hdr: bool,
    power: bool,
    /// The wheel over a monitor's section moves its brightness.
    wheel: bool,
}

fn parse(opts: &Value) -> Opts {
    let o = OPTS.read(opts);
    let h = o.obj("hover");
    Opts {
        show_value: o.flag("showValue"),
        highlight: o.flag("highlight"),
        wheel: o.flag("wheel"),
        // An int 1..20 (%).
        step: o.num("wheelStep") / 100.0,
        wheel_all: o.flag("wheelAll"),
        click: o.str("click") != "none",
        hover: Hover {
            contrast: h.flag("contrast"),
            volume: h.flag("volume"),
            input: h.flag("input"),
            refresh: h.flag("refresh"),
            preset: h.flag("preset"),
            hdr: h.flag("hdr"),
            power: h.flag("power"),
            wheel: h.flag("wheel"),
        },
    }
}

// Popover geometry (px, content box), Windows 11's flyout: one monitor at a time; with several,
// tabs on top (a segmented control like the pickers below, the power button at its end). A 20 px
// header (screen glyph, name, power), then the sliders, one `ROW` each as Quick settings' (a 32 px
// cell with the icon, the speaker's a mute button; the track; the number in a `NUM_W` column), a
// rule, and blocks 14 px apart: a segmented control is a 16 px caption and a rounded container with
// 24 px pills (up to 5 a row); HDR is a 22 px row with the switch at the end.
const POP_W: f32 = 260.0;
const HEAD: f32 = 20.0;
const GAP: f32 = 14.0;
const PILL_H: f32 = 24.0;
const PILL_PAD: f32 = 3.0;
const PILLS: usize = 5;
const SW_ROW: f32 = 22.0;
/// A slider's row, the track's start in it and the number's column at its end, `NUM_END` in from
/// it (as far as the icon's glyph is from the start).
const ROW: f32 = 32.0;
const TRACK_X: f32 = 38.0;
const NUM_W: f32 = 28.0;
const NUM_END: f32 = 8.0;
/// The slider thumb's width / 2: its centre travels this far in from each end of the track.
const THUMB: f32 = 7.0;

/// What a click / drag on an item does (to its monitor).
#[derive(Clone, Copy, PartialEq, Debug)]
enum Act {
    None,
    Drag(Ctl),
    Toggle(Ctl),
    Pick(Ctl, u32),
    /// Show monitor n (the tabs, when there are several).
    Tab(usize),
    Power,
}

/// What the view draws for an item (DisplayPop's kinds).
#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Head = 1,
    Slider = 2,
    Caption = 3,
    Chip = 4,
    Switch = 5,
    /// A rule as wide as the panel (between the sliders and the rest).
    Rule = 6,
    Note = 7,
    Power = 8,
    IconBtn = 9,
    /// The rounded container behind a segmented control's pills.
    Seg = 10,
    /// A slider's icon, label (si: icon * 1024 + text index) and value.
    Label = 11,
}

#[derive(Clone, Debug, PartialEq)]
struct Item {
    kind: Kind,
    mon: usize,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    /// Slider 0..1.
    value: f32,
    /// Chip: the current one; switch: on; slider: muted.
    flag: bool,
    /// Text index in `Lay::s` (label: icon (0 sun, 1 contrast, 2 speaker) * 1024 + it).
    si: usize,
    act: Act,
}

#[derive(Default, Debug)]
struct Lay {
    items: Vec<Item>,
    s: Vec<String>,
    w: f32,
    h: f32,
}

impl Lay {
    fn text(&mut self, t: String) -> usize {
        self.s.push(t);
        self.s.len() - 1
    }
    #[allow(clippy::too_many_arguments)]
    fn add(&mut self, kind: Kind, mon: usize, x: f32, y: f32, w: f32, h: f32, si: usize, act: Act) -> &mut Item {
        self.items.push(Item { kind, mon, x, y, w, h, value: 0.0, flag: false, si, act });
        self.items.last_mut().unwrap()
    }
}

/// The popover's items for these monitors and options, at least `min_w` wide. The controls under
/// the header are blocks (a slider, a picker, HDR) that flow into two columns when stacked they'd
/// make the panel too tall (cols.rs `flow`); the header then spans both.
fn layout(mons: &[Monitor], o: &Hover, es: bool, tab: usize, min_w: f32) -> Lay {
    let tr = |en: &'static str, sp: &'static str| if es { sp } else { crate::lang::en(en) };
    let mut l = Lay::default();
    let mut y = 0.0;
    let name = |i: usize, m: &Monitor| match (m.name.is_empty(), m.internal) {
        (false, _) => m.name.clone(),
        (true, true) => tr("Built-in display", "Pantalla integrada").to_owned(),
        (true, false) => format!("{} {}", tr("Display", "Pantalla"), i + 1),
    };
    // Several monitors: tabs on top (with the power button at their end), one monitor at a time.
    let tab = tab.min(mons.len().saturating_sub(1));
    let multi = mons.len() > 1;
    // Beside each other in a wide block of Start: the sliders and the rest.
    let rest = |m: &Monitor| o.input && !m.inputs.is_empty() || o.refresh && m.rates.len() > 1 || o.preset && !m.presets.is_empty() || o.hdr && m.hdr.is_some();
    let (pw, two) = split(POP_W, mons.get(tab).is_some_and(|m| (m.brightness.is_some() || o.contrast && m.contrast.is_some() || o.volume && m.volume.is_some()) && rest(m)));
    for (i, m) in mons.iter().enumerate().filter(|(i, _)| *i == tab) {
        let power = o.power && m.power_off;
        let (head0, top) = (l.items.len(), y);
        if multi {
            let w = pw - if power { 28.0 } else { 0.0 };
            let rows = mons.len().div_ceil(PILLS);
            let per = mons.len().min(PILLS);
            let h = rows as f32 * PILL_H + 2.0 * PILL_PAD;
            l.add(Kind::Seg, i, 0.0, y, w, h, 0, Act::None);
            let cw = (w - 2.0 * PILL_PAD) / per as f32;
            for (k, mk) in mons.iter().enumerate() {
                let si = l.text(name(k, mk));
                let (cx, cy) = (PILL_PAD + (k % PILLS) as f32 * cw, y + PILL_PAD + (k / PILLS) as f32 * PILL_H);
                l.add(Kind::Chip, k, cx, cy, cw, PILL_H, si, Act::Tab(k)).flag = k == tab;
            }
            if power {
                l.add(Kind::Power, i, pw - HEAD, y + (h - HEAD) / 2.0, HEAD, HEAD, 0, Act::Power);
            }
            y += h + GAP;
        } else {
            let si = l.text(name(i, m));
            l.add(Kind::Head, i, 0.0, y, pw - if power { 28.0 } else { 0.0 }, HEAD, si, Act::None);
            if power {
                l.add(Kind::Power, i, pw - HEAD, y, HEAD, HEAD, 0, Act::Power);
            }
            y += HEAD + GAP;
        }
        let (body0, body_y) = (l.items.len(), y);
        let start = l.items.len();
        // Each block's first item and top, to move it where cols.rs puts it.
        let mut blocks: Vec<(usize, f32)> = Vec::new();
        // The sliders: one block, 2 px between rows (the label stays as the row's name; the view
        // shows the icon).
        let slider = |l: &mut Lay, y: &mut f32, lv: Level, ctl: Ctl, icon: usize, label: &str, muted: bool, mute: bool| {
            let si = l.text(label.to_owned());
            let it = l.add(Kind::Label, i, 0.0, *y, pw, ROW, icon * 1024 + si, Act::None);
            (it.value, it.flag) = (lv.ratio(), muted);
            if mute {
                l.add(Kind::IconBtn, i, 0.0, *y, ROW, ROW, 0, Act::Toggle(Ctl::Mute));
            }
            let it = l.add(Kind::Slider, i, TRACK_X, *y, pw - TRACK_X - NUM_W - 8.0 - NUM_END, ROW, 0, Act::Drag(ctl));
            (it.value, it.flag) = (lv.ratio(), muted);
            *y += ROW + 2.0;
        };
        let levels = [
            m.brightness.map(|b| (b, Ctl::Brightness, 0, tr("Brightness", "Brillo"), false, false)),
            m.contrast.filter(|_| o.contrast).map(|c| (c, Ctl::Contrast, 1, tr("Contrast", "Contraste"), false, false)),
            m.volume.filter(|_| o.volume).map(|v| (v, Ctl::Volume, 2, tr("Volume", "Volumen"), m.muted == Some(true), m.muted.is_some())),
        ];
        let sliders = levels.iter().any(Option::is_some);
        if sliders {
            blocks.push((l.items.len(), y));
            for (lv, ctl, icon, label, muted, mute) in levels.into_iter().flatten() {
                slider(&mut l, &mut y, lv, ctl, icon, label, muted, mute);
            }
            y += GAP - 2.0;
        }
        // The first block after the sliders starts with a rule (Windows' between sections).
        let mut ruled = !sliders;
        let mut rule = |l: &mut Lay, y: &mut f32| {
            if !ruled {
                l.add(Kind::Rule, i, 0.0, *y, pw, 1.0, 0, Act::None);
                *y += 1.0 + GAP;
                ruled = true;
            }
        };
        let segs = |l: &mut Lay, y: &mut f32, cap: &str, note: Option<&str>, ctl: Ctl, vals: Vec<(String, u32, bool)>| {
            let si = l.text(cap.to_owned());
            l.add(Kind::Caption, i, 0.0, *y, pw, 16.0, si, Act::None);
            let top = *y + 22.0;
            let rows = vals.len().div_ceil(PILLS);
            let per = vals.len().min(PILLS);
            let h = rows as f32 * PILL_H + 2.0 * PILL_PAD;
            l.add(Kind::Seg, i, 0.0, top, pw, h, 0, Act::None);
            let cw = (pw - 2.0 * PILL_PAD) / per as f32;
            for (k, (label, v, on)) in vals.into_iter().enumerate() {
                let si = l.text(label);
                let (cx, cy) = (PILL_PAD + (k % PILLS) as f32 * cw, top + PILL_PAD + (k / PILLS) as f32 * PILL_H);
                l.add(Kind::Chip, i, cx, cy, cw, PILL_H, si, Act::Pick(ctl, v)).flag = on;
            }
            *y = top + h;
            if let Some(n) = note {
                let si = l.text(n.to_owned());
                l.add(Kind::Note, i, 0.0, *y + 4.0, pw, 14.0, si, Act::None);
                *y += 18.0;
            }
            *y += GAP;
        };
        if o.input && !m.inputs.is_empty() {
            blocks.push((l.items.len(), y));
            rule(&mut l, &mut y);
            let vals = m.inputs.iter().map(|&v| (display::input_name(v), v as u32, m.input == Some(v))).collect();
            segs(&mut l, &mut y, tr("Input", "Entrada"), None, Ctl::Input, vals);
        }
        if o.refresh && m.rates.len() > 1 {
            blocks.push((l.items.len(), y));
            rule(&mut l, &mut y);
            let vals = m.rates.iter().map(|&r| (r.to_string(), r, r == m.rate)).collect();
            segs(&mut l, &mut y, tr("Refresh rate (Hz)", "Frecuencia (Hz)"), None, Ctl::Rate, vals);
        }
        if o.preset && !m.presets.is_empty() {
            blocks.push((l.items.len(), y));
            rule(&mut l, &mut y);
            let (native, user) = (tr("Native", "Nativo"), tr("User", "Usuario"));
            let vals = m.presets.iter().map(|&v| (display::preset_name(v, native, user), v as u32, m.preset == Some(v))).collect();
            segs(&mut l, &mut y, tr("Color", "Color"), None, Ctl::Preset, vals);
        }
        if let Some(on) = m.hdr.filter(|_| o.hdr) {
            blocks.push((l.items.len(), y));
            rule(&mut l, &mut y);
            let si = l.text("HDR".into());
            l.add(Kind::Caption, i, 0.0, y, pw, SW_ROW, si, Act::None);
            // Drawn 40 × 20 (Windows' toggle switch) at the row's end; the whole row is the click target.
            l.add(Kind::Switch, i, 0.0, y, pw, SW_ROW, 0, Act::Toggle(Ctl::Hdr)).flag = on;
            y += SW_ROW + GAP;
        }
        if l.items.len() == start {
            blocks.push((l.items.len(), y));
            let si = l.text(tr("Can't be adjusted from here", "No se puede ajustar desde aquí").into());
            l.add(Kind::Note, i, 0.0, y, pw, 18.0, si, Act::None);
            y += 18.0 + GAP;
        }
        // Every block ends with its gap. Too tall with the header: the blocks in two columns.
        blocks.push((l.items.len(), y));
        let secs: Vec<Sec> = blocks.windows(2).map(|b| Sec::new(true, pw, b[1].1 - GAP - b[0].1, GAP)).collect();
        let head_h = body_y - top;
        let f = flow(&secs, tallest(MAX_H - head_h), two);
        for (k, b) in blocks.windows(2).enumerate() {
            let (dx, dy) = (f.at[k].x, body_y + f.at[k].y - b[0].1);
            for it in &mut l.items[b[0].0..b[1].0] {
                it.x += dx;
                it.y += dy;
            }
        }
        l.w = f.w.max(pw).max(min_w);
        // The header spans the columns: the name, the tabs and their pills as wide, power at the end.
        if l.w > pw {
            let hw = l.w - if power { 28.0 } else { 0.0 };
            let cw = (hw - 2.0 * PILL_PAD) / mons.len().clamp(1, PILLS) as f32;
            let mut k = 0;
            for it in &mut l.items[head0..body0] {
                match it.kind {
                    Kind::Head | Kind::Seg => it.w = hw,
                    Kind::Chip => {
                        (it.x, it.w) = (PILL_PAD + (k % PILLS) as f32 * cw, cw);
                        k += 1;
                    }
                    Kind::Power => it.x = l.w - HEAD,
                    _ => {}
                }
            }
        }
        y = body_y + f.h;
    }
    l.h = y.max(0.0);
    l
}

/// Slider value for a pointer at `x` on a track spanning x0..x1 (the thumb's centre travels THUMB px in).
fn slider_value(x: f32, x0: f32, x1: f32) -> f32 {
    ((x - x0 - THUMB) / (x1 - x0 - 2.0 * THUMB).max(1.0)).clamp(0.0, 1.0)
}

/// One wheel notch (`d` > 0: up) on a level: `step` of its range, at least one raw unit.
fn wheel_raw(l: &Level, step: f32, d: i32) -> u32 {
    let delta = ((step * l.max as f32).round() as i64).max(1) * d.signum() as i64;
    (l.cur as i64 + delta).clamp(0, l.max as i64) as u32
}

struct DisplayW {
    o: Opts,
    es: bool,
    /// Sun glyph, font and number-column sizes (from `icon_size`); the popover's number column.
    sz: f32,
    fs: f32,
    numw: f32,
    pnum: f32,
    tx: Sender<Cmd>,
    inbox: Inbox<Vec<Monitor>>,
    mons: Vec<Monitor>,
    loaded: bool,
    /// Just changed something here: reads from before it must not move the controls back.
    busy: Instant,
    /// Read again then (a change settled, or a read was dropped while busy).
    again: Option<Instant>,
    /// Last read asked for on hover.
    fetched: Instant,
    hovered: bool,
    /// The pointer is on the card.
    hov: bool,
    /// Hovered clickable item + 1 (0: none).
    hov_pop: u32,
    /// The slider item being dragged.
    drag: Option<usize>,
    lay: Lay,
    /// The monitor shown in the popover (tabs, with several).
    tab: usize,
    view: Option<WData>,
}

impl Widget for DisplayW {
    fn configure(&mut self, inst: &WidgetInstance, s: &Settings) {
        self.o = parse(&inst.opts);
        self.es = is_es(&s.lang);
        self.sz = super::glyph_px(super::scale(s));
        self.fs = super::text_px(super::scale(s));
        self.numw = text_w("0000", self.fs, 600); // min-width: 4ch, like sound
        self.pnum = text_w("100", 12.0, 600);
        self.relayout();
        self.build();
    }

    fn view(&self) -> WData {
        self.view.clone().unwrap_or_else(|| data(0.0, &[], &[]))
    }

    fn on_event(&mut self, ev: &Event) -> bool {
        if let Event::Displays = ev {
            _ = self.tx.send(Cmd::Fetch(true));
        }
        false
    }

    fn next_wake(&self) -> Option<Instant> {
        [self.inbox.due(), self.again].into_iter().flatten().min()
    }

    fn on_wake(&mut self) -> bool {
        let now = Instant::now();
        if self.again.is_some_and(|t| t <= now) {
            self.again = None;
            _ = self.tx.send(Cmd::Fetch(false));
        }
        let Some(mons) = self.inbox.take() else { return false };
        if now < self.busy {
            // Read before our change landed: read again once it has settled.
            self.again = Some(self.busy);
            return false;
        }
        self.mons = mons;
        self.loaded = true;
        self.drag = None;
        self.relayout();
        self.build();
        true
    }

    fn input(&mut self, ev: WIn) -> bool {
        match ev {
            WIn::Move(..) => {
                if !self.hovered {
                    self.hovered = true;
                    if self.fetched.elapsed() > Duration::from_secs(2) {
                        self.fetched = Instant::now();
                        _ = self.tx.send(Cmd::Fetch(false));
                    }
                }
                self.set_hov(true)
            }
            WIn::Leave => {
                self.hovered = false;
                self.set_hov(false)
            }
            WIn::Up(Button::Left, ..) => {
                if self.o.click {
                    zlagdock_core::shell::apps::launch("ms-settings:display".into());
                }
                false
            }
            WIn::Wheel(d, ..) if d != 0 && self.o.wheel => {
                let all: Vec<usize> = (0..self.mons.len()).filter(|&m| self.mons[m].brightness.is_some()).collect();
                let targets = if self.o.wheel_all { all } else { all.into_iter().take(1).collect() };
                self.wheel(&targets, self.o.step, d)
            }
            _ => false,
        }
    }

    fn pop(&self, _room: &Room) -> Option<PopView> {
        if !self.loaded || self.lay.items.is_empty() {
            return None;
        }
        // (In a block of Start it's laid out to fill it.)
        let filled = block().map(|_| self.laid());
        let lay = filled.as_ref().unwrap_or(&self.lay);
        let s: Vec<&str> = lay.s.iter().map(String::as_str).collect();
        let mut n = vec![lay.items.len() as f32, self.hov_pop as f32, self.pnum];
        for it in &lay.items {
            n.extend([it.kind as u8 as f32, it.x, it.y, it.w, it.h, it.value, it.flag as u8 as f32, it.si as f32]);
        }
        Some(PopView { d: data(0.0, &s, &n), w: lay.w, h: high(lay.h) })
    }

    fn pop_grab(&self, x: f32, y: f32) -> bool {
        self.hit(x, y).is_none()
    }

    fn pop_input(&mut self, ev: WIn) -> bool {
        if block().is_some() {
            self.lay = self.laid();
        }
        match ev {
            WIn::Move(x, y) => {
                if let Some(i) = self.drag {
                    return self.act(i, x);
                }
                let h = self.hit(x, y).filter(|&i| !matches!(self.lay.items[i].act, Act::Drag(_))).map_or(0, |i| i as u32 + 1);
                std::mem::replace(&mut self.hov_pop, h) != h
            }
            WIn::Leave => {
                self.drag = None;
                std::mem::replace(&mut self.hov_pop, 0) != 0
            }
            WIn::Down(Button::Left, x, y) => match self.hit(x, y) {
                Some(i) if matches!(self.lay.items[i].act, Act::Drag(_)) => {
                    self.drag = Some(i);
                    self.act(i, x)
                }
                _ => false,
            },
            WIn::Up(Button::Left, x, y) => {
                if self.drag.take().is_some() {
                    return false;
                }
                match self.hit(x, y) {
                    Some(i) if !matches!(self.lay.items[i].act, Act::Drag(_)) => self.act(i, x),
                    _ => false,
                }
            }
            WIn::Wheel(d, ..) if d != 0 && self.o.hover.wheel => {
                // The monitor whose section is under the pointer.
                self.wheel(&[self.tab.min(self.mons.len().saturating_sub(1))], self.o.step, d)
            }
            _ => false,
        }
    }
}

impl DisplayW {
    fn make(tx: Sender<Cmd>, inbox: Inbox<Vec<Monitor>>) -> DisplayW {
        let now = Instant::now();
        DisplayW {
            o: parse(&Value::Null),
            es: false,
            sz: 12.0,
            fs: 12.0,
            numw: 0.0,
            pnum: 0.0,
            tx,
            inbox,
            mons: Vec::new(),
            loaded: false,
            busy: now,
            again: None,
            fetched: now,
            hovered: false,
            hov: false,
            hov_pop: 0,
            drag: None,
            lay: Lay::default(),
            tab: 0,
            view: None,
        }
    }

    fn relayout(&mut self) {
        self.lay = self.laid();
    }

    fn laid(&self) -> Lay {
        // As wide and tall as the largest monitor's tab, so the panel (and the tabs) stay put when
        // switching.
        let (w, h) = (0..self.mons.len()).map(|t| layout(&self.mons, &self.o.hover, self.es, t, 0.0)).fold((0.0f32, 0.0f32), |(w, h), l| (w.max(l.w), h.max(l.h)));
        let l = layout(&self.mons, &self.o.hover, self.es, self.tab, w);
        Lay { h: l.h.max(h), ..l }
    }

    /// Re-measure and rebuild the card's view: `.display button` padding 8, gap 6.
    fn build(&mut self) {
        let lv = self.mons.iter().find_map(|m| m.brightness);
        let text = lv.map_or("—".to_owned(), |l| format!("{}%", (l.ratio() * 100.0).round()));
        let mut x = 8.0 + self.sz;
        let mut vx = -1.0;
        if self.o.show_value {
            x += 6.0;
            vx = x;
            x += self.numw;
        }
        let n = [self.sz, self.fs, (self.hov && self.o.highlight) as u8 as f32, vx, lv.map_or(-1.0, |l| l.ratio())];
        self.view = Some(data(x + 8.0, &[&text], &n));
    }

    fn set_hov(&mut self, on: bool) -> bool {
        let c = on != self.hov;
        if c {
            self.hov = on;
            self.build();
        }
        c
    }

    fn hit(&self, x: f32, y: f32) -> Option<usize> {
        self.lay.items.iter().rposition(|it| {
            let pad = if it.kind == Kind::Slider { 2.0 } else { 0.0 };
            it.act != Act::None && (it.x - pad..it.x + it.w + pad).contains(&x) && (it.y..it.y + it.h).contains(&y)
        })
    }

    fn send(&self, m: usize, ctl: Ctl, v: u32) {
        _ = self.tx.send(Cmd::Set(self.mons[m].id.clone(), ctl, v));
    }

    /// After a change: older reads are ignored for a while, the view follows at once.
    fn changed(&mut self) -> bool {
        self.busy = Instant::now() + Duration::from_millis(600);
        self.relayout();
        self.build();
        true
    }

    /// Set a level (brightness, contrast, volume) of monitor `m` to `f(level)` (raw).
    fn level(&mut self, m: usize, ctl: Ctl, f: impl Fn(&Level) -> u32) -> bool {
        let Some(mon) = self.mons.get_mut(m) else { return false };
        let slot = match ctl {
            Ctl::Brightness => &mut mon.brightness,
            Ctl::Contrast => &mut mon.contrast,
            Ctl::Volume => &mut mon.volume,
            _ => return false,
        };
        let Some(l) = slot.as_mut() else { return false };
        let raw = f(&*l).min(l.max);
        if raw == l.cur {
            return false;
        }
        l.cur = raw;
        // Moving the speakers' volume unmutes them, like the volume keys do.
        let unmute = ctl == Ctl::Volume && mon.muted == Some(true);
        if unmute {
            mon.muted = Some(false);
        }
        self.send(m, ctl, raw);
        if unmute {
            self.send(m, Ctl::Mute, 0);
        }
        self.changed()
    }

    fn wheel(&mut self, mons: &[usize], step: f32, d: i32) -> bool {
        let mut c = false;
        for &m in mons {
            c |= self.level(m, Ctl::Brightness, |l| wheel_raw(l, step, d));
        }
        c
    }

    /// Item `i` clicked (or dragged, at `x`).
    fn act(&mut self, i: usize, x: f32) -> bool {
        let Some(it) = self.lay.items.get(i).cloned() else { return false };
        if let Act::Tab(k) = it.act {
            if k == self.tab {
                return false;
            }
            self.tab = k;
            self.relayout();
            self.build();
            return true;
        }
        let m = it.mon;
        let Some(mon) = self.mons.get_mut(m) else { return false };
        match it.act {
            Act::None => return false,
            Act::Drag(ctl) => {
                let v = slider_value(x, it.x, it.x + it.w);
                return self.level(m, ctl, |l| l.raw(v));
            }
            Act::Toggle(Ctl::Mute) => {
                let on = !mon.muted.unwrap_or(false);
                mon.muted = Some(on);
                self.send(m, Ctl::Mute, on as u32);
            }
            Act::Toggle(_) => {
                let on = !mon.hdr.unwrap_or(false);
                mon.hdr = Some(on);
                self.send(m, Ctl::Hdr, on as u32);
                self.again = Some(Instant::now() + Duration::from_millis(1500));
            }
            Act::Pick(ctl, v) => {
                match ctl {
                    Ctl::Input if mon.input != Some(v as u8) => mon.input = Some(v as u8),
                    Ctl::Preset if mon.preset != Some(v as u8) => mon.preset = Some(v as u8),
                    Ctl::Rate if mon.rate != v => mon.rate = v,
                    _ => return false, // already the current one
                }
                self.send(m, ctl, v);
                // A new input may take the monitor away; a new rate re-reads on WM_DISPLAYCHANGE too.
                self.again = Some(Instant::now() + Duration::from_millis(1500));
            }
            Act::Tab(_) => return false,
            Act::Power => {
                self.send(m, Ctl::PowerOff, 4);
                return false;
            }
        }
        self.changed()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn opts() {
        let d = parse(&Value::Null);
        assert!(d.click && d.show_value && !d.highlight && d.wheel && d.wheel_all && d.hover.contrast && d.hover.hdr && !d.hover.preset && !d.hover.power);
        assert_eq!(d.step, 0.05);
        assert_eq!(parse(&json!({ "hover": 3, "showValue": "x" })), d);
        let o = parse(&json!({ "showValue": false, "wheelStep": 99, "wheelAll": false, "click": "none", "hover": { "preset": true, "input": 0 } }));
        assert!(!o.click && !o.show_value && !o.wheel_all && o.hover.preset && o.hover.input);
        assert_eq!(o.step, 0.2);
        // Unknown click, step under the range / fractional.
        let o = parse(&json!({ "click": "x", "wheelStep": -3 }));
        assert!(o.click);
        assert_eq!(o.step, 0.01);
        assert_eq!(parse(&json!({ "wheelStep": 7.6 })).step, 0.08);
    }

    #[test]
    fn schema_defaults() {
        let o = OPTS.read(&json!({}));
        assert!(o.flag("showValue") && o.flag("wheel") && o.flag("wheelAll"));
        assert_eq!((o.str("click"), o.pick("click"), o.num("wheelStep")), ("settings", 0, 5.0));
        let h = o.obj("hover");
        assert!(h.flag("contrast") && h.flag("volume") && h.flag("input") && h.flag("refresh") && h.flag("hdr") && h.flag("wheel"));
        assert!(!h.flag("preset") && !h.flag("power"));
    }

    #[test]
    fn logic() {
        let out = coalesce(vec![
            Cmd::Set("a".into(), Ctl::Brightness, 10),
            Cmd::Fetch(false),
            Cmd::Set("a".into(), Ctl::Brightness, 30),
            Cmd::Set("b".into(), Ctl::Brightness, 5),
            Cmd::Fetch(true),
        ]);
        assert_eq!(out.len(), 3);
        assert!(matches!(&out[0], Cmd::Set(id, Ctl::Brightness, 30) if id == "a"));
        assert!(matches!(&out[2], Cmd::Fetch(true)));
        let l = Level { cur: 50, max: 100 };
        assert_eq!((wheel_raw(&l, 0.05, 120), wheel_raw(&l, 0.05, -120)), (55, 45));
        assert_eq!(wheel_raw(&Level { cur: 9, max: 10 }, 0.02, 120), 10); // at least one unit, clamped
        assert_eq!(wheel_raw(&Level { cur: 0, max: 10 }, 0.02, -120), 0);

        // An external monitor with everything, then a bare one: rule, name, note.
        let full = Monitor {
            name: "DELL U2720Q".into(),
            brightness: Some(Level { cur: 70, max: 100 }),
            contrast: Some(Level { cur: 75, max: 100 }),
            volume: Some(Level { cur: 20, max: 100 }),
            muted: Some(false),
            input: Some(0x0F),
            inputs: vec![0x0F, 0x11, 0x12, 0x1B],
            hdr: Some(true),
            rate: 60,
            rates: vec![50, 60],
            power_off: true,
            ..Default::default()
        };
        let bare = Monitor { internal: false, ..Default::default() };
        let h = parse(&json!({ "hover": { "power": true } })).hover;
        let l = layout(&[full.clone(), bare.clone()], &h, true, 0, 0.0);
        let kinds: Vec<Kind> = l.items.iter().map(|i| i.kind).collect();
        use Kind::*;
        // Two monitors: the tabs (a container, a chip each, the power button), then the first one's controls.
        assert_eq!(kinds[..11], [Seg, Chip, Chip, Power, Label, Slider, Label, Slider, Label, IconBtn, Slider]);
        // Tabs 2 chips + 4 inputs (two rows) + 2 rates.
        assert_eq!(l.items.iter().filter(|i| i.kind == Chip).count(), 8);
        assert!(l.s.contains(&"Pantalla 2".to_owned()) && l.s.contains(&"USB-C".to_owned()) && l.s.contains(&"60".to_owned()));
        // Heights: tabs 30 + 14, 3 slider rows (32, 2 apart) + 14, the rule 1 + 14, input 66,
        // rates 66, HDR 36, minus the last gap.
        assert_eq!(l.h, 30.0 + 14.0 + (3.0 * 34.0 - 2.0 + 14.0) + 15.0 + 66.0 + 66.0 + 36.0 - 14.0);
        assert_eq!(l.items.iter().filter(|i| i.kind == Rule).count(), 1);
        let s = l.items.iter().find(|i| i.kind == Slider).unwrap();
        assert_eq!((s.x, s.w, s.h), (TRACK_X, POP_W - TRACK_X - NUM_W - 8.0 - NUM_END, ROW));
        let sw = l.items.iter().find(|i| i.kind == Switch).unwrap();
        assert!(sw.flag && sw.act == Act::Toggle(Ctl::Hdr));
        assert!(l.items.iter().any(|i| i.kind == Chip && i.flag && i.act == Act::Pick(Ctl::Input, 0x0F)));
        // The bare one's tab: only the tabs and a note.
        let l = layout(&[full.clone(), bare], &h, true, 1, 0.0);
        assert_eq!(l.items.iter().map(|i| i.kind).collect::<Vec<_>>(), [Seg, Chip, Chip, Note]);
        assert_eq!(l.h, 30.0 + 14.0 + 18.0);
        // One monitor: its header, no tabs.
        assert_eq!(layout(&[full.clone()], &h, true, 0, 0.0).items[0].kind, Head);
        assert!(layout(&[], &h, false, 0, 0.0).items.is_empty());
        // Every picker (colour presets too, two rows of them): one-row sliders keep it in one
        // column under 440 px, the power button at the header's end.
        let more = Monitor { presets: vec![1, 2, 4, 5, 6, 8, 11], preset: Some(5), ..full };
        let l = layout(&[more], &parse(&json!({ "hover": { "power": true, "preset": true } })).hover, true, 0, 0.0);
        assert_eq!(l.w, POP_W);
        assert!(l.h < 440.0);
        let head = l.items.iter().find(|i| i.kind == Head).unwrap();
        assert_eq!(head.w, POP_W - 28.0);
        assert_eq!(l.items.iter().find(|i| i.kind == Power).unwrap().x, POP_W - HEAD);

        assert!((slider_value(30.0 + 7.0 + 50.0, 30.0, 30.0 + 114.0) - 0.5).abs() < 1e-6);
    }
}
