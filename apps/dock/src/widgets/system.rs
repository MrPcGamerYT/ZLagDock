//! The system widget (options/system.json): CPU (also per logical processor), GPU,
//! temperatures, memory, disk (the space: one item per fixed drive), network and battery as rings,
//! bars, text or sparklines; hover shows a grid of tiles with every number.
//! The card (opts) and the hover popover (opts.hover) are configured separately: each has its own
//! metric list and order, units, precision, thresholds and colors.
//! Samples come from core's shared sampler (`system_watch`, one every 2 s while anyone watches)
//! as `Event::System { to: "native/<id>" }`: no timer, no thread, no polling here. The sampler
//! always reads every group (gpu, temp, net, disk) while anyone watches, so the union of what the
//! card and the hover need is covered by the one subscription. The widget subscribes while `seen`
//! and unsubscribes when the docks hide (and in `Drop`); the sampler stops when nobody is left.
//! Everything (positions, texts, spark paths) is computed once per sample in `build`; the view
//! only draws, so nothing runs between samples.
use super::cols::block;
use super::schema::{Opts, Schema};
use super::util::hex_rgb;
use super::{PopView, WIn, Widget, data, text_w};
use crate::platform::Button;
use crate::ui::WData;
use zlagdock_core::bus::Event;
use zlagdock_core::settings::{Settings, WidgetInstance};
use zlagdock_core::sources::system::{Drive, Sample, SystemStats, system_unwatch, system_watch};
use serde_json::Value;
use std::collections::VecDeque;
use std::fmt::Write;
use std::sync::LazyLock;

/// This type's options (Settings reads the same file).
static OPTS: LazyLock<Schema> = LazyLock::new(|| Schema::parse(include_str!("options/system.json")));

/// This type's options.json (the quick editor checks its edits against it).
pub(crate) fn schema() -> &'static Schema {
    &OPTS
}

pub fn new(inst: &WidgetInstance) -> Option<Box<dyn Widget>> {
    let mut w = System::default();
    w.to = format!("native/{}", inst.id);
    Some(Box::new(w))
}

/// Settings' preview: two minutes of invented samples, folded in as the sampler's are (`take`) and
/// ending at CPU 12 %, RAM 48 %. It never subscribes to the sampler (only `configure` runs) and
/// reads nothing of this PC.
pub fn demo(_inst: &WidgetInstance) -> Box<dyn Widget> {
    let mut w = System::default();
    w.demo = true;
    let gib = 1024u64.pow(3);
    let drive = |root: &str, used: u64, total: u64| Drive { root: root.into(), used: used * gib, total: total * gib };
    for q in 0..SLOTS {
        // Each number wobbles at its own pace around where it ends (t = 0: the newest sample).
        let t = q as f64 - (SLOTS - 1) as f64;
        let wob = |v: f64, amp: f64, f: f64| v * (1.0 + amp * (t * f).sin());
        let cpu = wob(12.0, 0.6, 0.45);
        let stats = SystemStats {
            cpu,
            ram_used: (wob(0.48 * 16.0, 0.03, 0.1) * gib as f64) as u64,
            ram_total: 16 * gib,
            battery: Some(76.0),
            charging: true,
            uptime: 12_300 + 2 * q as u64,
            gpu: Some(wob(18.0, 0.5, 0.3)),
            gpu_mem_used: Some((2.4 * gib as f64) as u64),
            gpu_mem_total: Some(8 * gib),
            gpu_temp: Some(wob(52.0, 0.04, 0.2)),
            cpu_temp: Some(wob(48.0, 0.05, 0.25)),
            net_down: Some(wob(1.2 * 1024.0 * 1024.0, 0.7, 0.6)),
            net_up: Some(wob(180.0 * 1024.0, 0.5, 0.5)),
            disk: Some(wob(4.0, 0.8, 0.7)),
            disk_used: Some(230 * gib),
            disk_total: Some(476 * gib),
            drives: vec![drive("C:", 230, 476), drive("D:", 610, 931)],
            cores: [1.6, 0.5, 1.2, 0.3, 2.1, 0.7, 0.9, 0.4].map(|f: f64| (cpu * f).min(100.0)).to_vec(),
            ..Default::default()
        };
        w.take(&Sample { seq: q as u64, stats });
    }
    Box::new(w)
}

/// Everything the widget can show, in the default order.
const METRICS: [&str; 11] = ["cpu", "cores", "cpuTemp", "ram", "gpu", "gpuTemp", "gpuMem", "disk", "diskSpace", "net", "battery"];
/// Hover bottom lines.
const FOOTER: [&str; 5] = ["gpuName", "uptime", "ram", "disk", "net"];
/// The v1 hover list (`cards`), before card and hover were separated.
const CARDS: [&str; 9] = ["cpu", "gpu", "ram", "gpuMem", "disk", "net", "battery", "gpuName", "uptime"];
/// The last two, only for "cores".
const FORMATS: [&str; 6] = ["rings", "bars", "text", "graph", "columns", "dots"];
const SLOTS: usize = 60;
const NET_MIN: f64 = 256.0 * 1024.0;
const NI: usize = METRICS.len();
/// From a ring, the processors' columns or a graph to the text beside it (one line).
const SIDE: f32 = 5.0;
const CORES: usize = 1;
const SPACE: usize = 8;
const NET: usize = 9;
/// History slots after the metrics: network upload and download + upload; then one per drive
/// (`drive_hist`).
const H_UP: usize = NI;
const H_TOTAL: usize = NI + 1;
const H_DRIVES: usize = NI + 2;

#[derive(Clone, Copy, PartialEq, Default, Debug)]
enum Format {
    #[default]
    Rings,
    Bars,
    Text,
    Graph,
    /// Something small per logical processor ([`cells`]: the "cores" metric only).
    Cores,
}
impl Format {
    fn of(i: usize) -> Format {
        [Format::Rings, Format::Bars, Format::Text, Format::Graph][i.min(3)]
    }
    fn stacks(self) -> bool {
        matches!(self, Format::Bars | Format::Text)
    }
}

/// Colour codes the view maps to colours (mod.slint passes the accent): 0 accent, 1 amber, 2 red,
/// 3 green, 4 none, 8 + (rgb >> 1) a custom colour.
const ACCENT: f32 = 0.0;
const AMBER: f32 = 1.0;
const RED: f32 = 2.0;
const GREEN: f32 = 3.0;
const NONE: f32 = 4.0;
fn enc(rgb: u32) -> f32 {
    8.0 + (rgb >> 1) as f32
}
fn code(rgb: u32, def: u32, dc: f32) -> f32 {
    if rgb == def { dc } else { enc(rgb) }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Use,
    Temp,
    Bat,
    Net,
}
fn kind_of(k: usize) -> Kind {
    match METRICS[k] {
        "cpuTemp" | "gpuTemp" => Kind::Temp,
        "battery" => Kind::Bat,
        "net" => Kind::Net,
        _ => Kind::Use,
    }
}

/// Warning thresholds and colors.
#[derive(Clone, Debug)]
struct Look {
    accent_only: bool,
    warn_use: f64,
    crit_use: f64,
    warn_temp: f64,
    crit_temp: f64,
    warn_bat: f64,
    crit_bat: f64,
    ok: Option<f32>,
    warn: f32,
    crit: f32,
}
impl Default for Look {
    fn default() -> Look {
        Look { accent_only: false, warn_use: 60.0, crit_use: 85.0, warn_temp: 70.0, crit_temp: 85.0, warn_bat: 30.0, crit_bat: 15.0, ok: None, warn: AMBER, crit: RED }
    }
}
impl Look {
    fn parse(o: &Opts) -> Look {
        Look {
            accent_only: o.pick("colors") == 1,
            warn_use: o.num64("warnUse"),
            crit_use: o.num64("critUse"),
            warn_temp: o.num64("warnTemp"),
            crit_temp: o.num64("critTemp"),
            warn_bat: o.num64("warnBat"),
            crit_bat: o.num64("critBat"),
            ok: hex_rgb(o.str("okColor")).map(enc),
            warn: hex_rgb(o.str("warnColor")).map_or(AMBER, |c| code(c, 0xf5b301, AMBER)),
            crit: hex_rgb(o.str("critColor")).map_or(RED, |c| code(c, 0xff5a5f, RED)),
        }
    }
    fn color(&self, kind: Kind, v: f64) -> f32 {
        let ok = if self.accent_only || matches!(kind, Kind::Use | Kind::Net) { self.ok.unwrap_or(ACCENT) } else { self.ok.unwrap_or(GREEN) };
        if self.accent_only || kind == Kind::Net {
            return ok;
        }
        match kind {
            Kind::Use if v >= self.crit_use => self.crit,
            Kind::Use if v >= self.warn_use => self.warn,
            Kind::Temp if v >= self.crit_temp => self.crit,
            Kind::Temp if v >= self.warn_temp => self.warn,
            Kind::Bat if v <= self.crit_bat => self.crit,
            Kind::Bat if v <= self.warn_bat => self.warn,
            _ => ok,
        }
    }
}

/// How numbers are written.
#[derive(Clone, Copy, Debug)]
struct Fmt {
    units: bool,
    fahrenheit: bool,
    bits: bool,
    prec: usize,
}
impl Default for Fmt {
    fn default() -> Fmt {
        Fmt { units: true, fahrenheit: false, bits: false, prec: 0 }
    }
}
impl Fmt {
    /// The card has no `precision` (it reads 0).
    fn parse(o: &Opts) -> Fmt {
        Fmt { units: o.flag("units"), fahrenheit: o.pick("tempUnit") == 1, bits: o.pick("netUnit") == 1, prec: o.num64("precision") as usize }
    }
    fn num(&self, v: f64) -> String {
        format!("{:.*}", self.prec, v)
    }
    fn pct(&self, v: f64) -> String {
        format!("{}{}", self.num(v), if self.units { "%" } else { "" })
    }
    fn conv(&self, c: f64) -> f64 {
        if self.fahrenheit { c * 9.0 / 5.0 + 32.0 } else { c }
    }
    fn temp(&self, c: f64) -> String {
        format!("{}{}", self.num(self.conv(c)), if !self.units { "" } else if self.fahrenheit { "°F" } else { "°" })
    }
    fn rate(&self, b: f64) -> String {
        let (n, u) = rate_parts(b, self.bits);
        if self.units { format!("{n} {u}") } else { n }
    }
}

/// Card options (top level of `opts`).
#[derive(Clone, Debug)]
struct Card {
    show: Vec<usize>, // indexes into METRICS, in display order
    format: Format,
    styles: [Option<Format>; NI],
    /// How "cores" is drawn: index into [`FORMATS`].
    cores: usize,
    labels: bool,
    fmt: Fmt,
    net_dir: usize, // 0 down, 1 up, 2 total
    /// Bars and text one beside another, not in columns of three.
    inline: bool,
    spacing: f32,
    history: usize,
    look: Look,
}
impl Default for Card {
    fn default() -> Card {
        Card::parse(&Value::Null)
    }
}

/// Hover options (`opts.hover`).
#[derive(Clone, Debug)]
struct Hover {
    metrics: Vec<usize>,
    footer: Vec<usize>, // indexes into FOOTER
    style: usize,       // 0 bar, 1 graph, 2 number
    columns: usize,     // 0 = auto
    labels: bool,
    fmt: Fmt,
    history: usize,
    det_temp: bool,
    det_used: bool,
    det_disk: usize, // 0 pct, 1 free, 2 off
    det_net_up: bool,
    det_charging: bool,
    look: Look,
}
impl Default for Hover {
    fn default() -> Hover {
        Hover::parse(&Value::Null)
    }
}

fn history(o: &Opts) -> usize {
    o.num64("history") as usize
}

/// Names → indexes into `all`, without duplicates and unknown names, in the given order (the
/// schema only knows "a list of strings").
fn known(names: &[&str], all: &[&str]) -> Vec<usize> {
    let mut out: Vec<usize> = Vec::new();
    for i in names.iter().filter_map(|s| all.iter().position(|x| x == s)) {
        if !out.contains(&i) {
            out.push(i);
        }
    }
    out
}

impl Card {
    /// `fresh`: saved before card and hover were separated (no `hover` object yet).
    fn parse(opts: &Value) -> Card {
        let o = OPTS.read(opts);
        let fresh = !opts.get("hover").is_some_and(Value::is_object);
        let first = ["cpu", "ram", "battery"];
        // The first version had one switch per metric (and no `show`).
        let legacy = opts.get("show").is_none() && first.iter().any(|k| opts.get(*k).is_some());
        let mut show = if legacy {
            let l: Vec<&str> = first.iter().copied().filter(|k| opts.get(*k).and_then(Value::as_bool).unwrap_or(true)).collect();
            known(&l, &METRICS)
        } else {
            known(&o.strings("show"), &METRICS)
        };
        // It used to be shown in METRICS order whatever the list said.
        if fresh {
            show.sort_unstable();
        }
        let mut styles = [None; NI];
        let mut cores = o.pick("format");
        if let Some(st) = o.value("styles").as_object() {
            for (i, m) in METRICS.iter().enumerate() {
                let own = st.get(*m).and_then(Value::as_str).and_then(|s| FORMATS.iter().position(|f| *f == s));
                if i == CORES {
                    cores = own.unwrap_or(cores);
                } else {
                    styles[i] = own.filter(|f| *f < 4).map(Format::of);
                }
            }
        }
        Card {
            show,
            format: Format::of(o.pick("format")),
            styles,
            cores,
            labels: o.flag("labels"),
            fmt: Fmt::parse(&o),
            net_dir: o.pick("netDir"),
            inline: o.pick("layout") == 1,
            spacing: [0.5, 1.0, 1.6][o.pick("spacing")],
            history: history(&o),
            look: Look::parse(&o),
        }
    }
    fn fmt_of(&self, k: usize) -> Format {
        match (k, self.cores) {
            // The busiest one's.
            (CORES, 2 | 3) => Format::of(self.cores),
            (CORES, _) => Format::Cores,
            _ => self.styles[k].unwrap_or(self.format),
        }
    }
}

impl Hover {
    /// `fresh` (no `hover` object): `h` is all defaults, except what the v1 keys say.
    fn parse(opts: &Value) -> Hover {
        let o = OPTS.read(opts);
        let h = o.obj("hover");
        let fresh = !opts.get("hover").is_some_and(Value::is_object);
        let (mut metrics, mut footer) = (known(&h.strings("metrics"), &METRICS), known(&h.strings("footer"), &FOOTER));
        if fresh {
            // The v1 `cards` list: tiles and the two footer lines in one.
            if let Some(a) = opts.get("cards").and_then(Value::as_array) {
                let c = known(&a.iter().filter_map(Value::as_str).collect::<Vec<_>>(), &CARDS);
                metrics = c.iter().filter(|&&i| i < 7).filter_map(|&i| METRICS.iter().position(|m| *m == CARDS[i])).collect();
                footer = c.iter().filter(|&&i| i >= 7).map(|&i| i - 7).collect();
            }
        }
        let style = if fresh { if opts.get("cardStyle").and_then(Value::as_str) == Some("bar") { 0 } else { 1 } } else { [1, 0, 2][h.pick("style")] };
        Hover {
            metrics,
            footer,
            style,
            columns: h.num64("columns") as usize,
            labels: h.flag("labels"),
            fmt: Fmt::parse(&h),
            history: history(&h),
            det_temp: h.flag("detTemp"),
            det_used: h.flag("detUsed"),
            det_disk: h.pick("detDisk"),
            det_net_up: h.flag("detNetUp"),
            det_charging: h.flag("detCharging"),
            look: Look::parse(&h),
        }
    }
}

#[derive(Default)]
struct System {
    to: String,
    watching: bool,
    // Options.
    card: Card,
    hover: Hover,
    icon: f32,
    card_h: f32,
    es: bool,
    // State.
    last: Option<SystemStats>,
    seq: Option<u64>,
    net_peak: f64,
    /// Per metric (the value 0–100; network: bytes/s down), then network up and down + up.
    hist: [VecDeque<f32>; NI + 2],
    /// Per drive ("C:"), its space used (%): history index `H_DRIVES + i`.
    drive_hist: Vec<(String, VecDeque<f32>)>,
    view: Option<WData>,
    /// Settings' preview ([`demo`]): its samples are invented, its GPU named in the UI's language.
    demo: bool,
}

/// One metric of a sample: `value` 0–100 for the ring / bar / graph, `raw` in %, °C or bytes/s (down).
struct Raw {
    value: f64,
    raw: f64,
}

fn ratio(a: Option<u64>, b: Option<u64>) -> Option<f64> {
    match (a, b) {
        (Some(a), Some(b)) if b > 0 => Some(a as f64 / b as f64 * 100.0),
        _ => None,
    }
}

/// bytes/s → ("820", "K"), ("3.2", "M"); bits: ("8.2", "Mb").
fn rate_parts(mut b: f64, bits: bool) -> (String, &'static str) {
    let u = if bits { ["b", "Kb", "Mb", "Gb"] } else { ["B", "K", "M", "G"] };
    let base = if bits { 1000.0 } else { 1024.0 };
    if bits {
        b *= 8.0;
    }
    let mut i = 0;
    while b >= 1000.0 && i < 3 {
        b /= base;
        i += 1;
    }
    (if b < 10.0 && i > 0 { format!("{b:.1}") } else { format!("{}", b.round()) }, u[i])
}

fn uptime(sec: u64) -> String {
    let (d, h, m) = (sec / 86400, sec % 86400 / 3600, sec % 3600 / 60);
    if d > 0 { format!("{d} d {h} h") } else if h > 0 { format!("{h} h {m} min") } else { format!("{m} min") }
}

fn gb(b: u64) -> String {
    format!("{:.1}", b as f64 / 1024f64.powi(3))
}

/// A drive's space used, 0–100.
fn drive_pct(d: &Drive) -> f64 {
    if d.total == 0 { 0.0 } else { d.used as f64 / d.total as f64 * 100.0 }
}

/// `n` columns side by side, `w` px wide and `gap` apart, filled from the bottom of `h` by each
/// value (0–100; at least 1 px, so an idle processor still shows): (the values' path, the whole
/// columns' path), in px. No values yet: only the columns.
fn columns(v: &[f64], n: usize, w: f32, gap: f32, h: f32) -> (String, String) {
    let (mut vals, mut track) = (String::new(), String::new());
    for i in 0..n {
        let x = i as f32 * (w + gap);
        _ = write!(track, "M{x:.1} 0h{w:.1}v{h:.1}h-{w:.1}Z");
        if let Some(&p) = v.get(i) {
            let vh = (p.clamp(0.0, 100.0) as f32 / 100.0 * h).max(1.0);
            _ = write!(vals, "M{x:.1} {:.1}h{w:.1}v{vh:.1}h-{w:.1}Z", h - vh);
        }
    }
    (vals, track)
}

/// The card's processors in `h` px, each as `shape` ([`FORMATS`]) says: a small ring, a bar, a dot that
/// grows, or a column (all, when they'd be too wide as something else). Their width, and the paths of the values and of what's behind them.
fn cells(v: &[f64], n: usize, shape: usize, h: f32) -> (f32, String, String) {
    const MOST: f32 = 130.0;
    // Even rows, about twice as many across as down, none under `min` px.
    let rows = |min: f32, most: f32| {
        let mut r = most.min((h + 2.0) / (min + 2.0)).max(1.0) as usize;
        while n % r != 0 {
            r -= 1;
        }
        r
    };
    let (mut vals, mut track) = (String::new(), String::new());
    let round = rows(if shape == 0 { 8.0 } else { 5.0 }, (n as f32 / 2.0).sqrt().ceil());
    let r = rows(2.0, n as f32);
    let bar = (h * 0.8).clamp(12.0, 24.0);
    let d = ((h + 2.0) / round as f32 - 2.0).min(16.0);
    let across = n.div_ceil(round);
    if shape == 1 && n.div_ceil(r) as f32 * (bar + 4.0) <= MOST {
        let t = ((h - 2.0 * (r - 1) as f32) / r as f32).clamp(2.0, 4.0);
        let (w, top) = (bar, (h - r as f32 * (t + 2.0) + 2.0) / 2.0);
        for i in 0..n {
            let (x, y) = ((i / r) as f32 * (w + 4.0), top + (i % r) as f32 * (t + 2.0));
            _ = write!(track, "M{x:.1} {y:.1}h{w:.1}v{t:.1}h-{w:.1}Z");
            if let Some(p) = v.get(i) {
                let l = (p.clamp(0.0, 100.0) as f32 / 100.0 * w).max(1.0);
                _ = write!(vals, "M{x:.1} {y:.1}h{l:.1}v{t:.1}h-{l:.1}Z");
            }
        }
        (n.div_ceil(r) as f32 * (w + 4.0) - 4.0, vals, track)
    } else if matches!(shape, 0 | 5) && (round > 1 || n <= 4) && across as f32 * (d + 2.0) <= MOST {
        let (o, top) = (d / 2.0, (h - round as f32 * (d + 2.0) + 2.0) / 2.0);
        // A whole circle of radius `r`, one way or the other round (a hole).
        let disc = |out: &mut String, x: f32, y: f32, r: f32, way: u8| {
            _ = write!(out, "M{x:.2} {:.2}A{r:.2} {r:.2} 0 1 {way} {x:.2} {:.2}A{r:.2} {r:.2} 0 1 {way} {x:.2} {:.2}Z", y - r, y + r, y - r);
        };
        let inner = o - (d * 0.17).max(1.6);
        for i in 0..n {
            let (x, y) = ((i % across) as f32 * (d + 2.0) + o, top + (i / across) as f32 * (d + 2.0) + o);
            disc(&mut track, x, y, o, 1);
            if shape == 0 {
                disc(&mut track, x, y, inner, 0);
            }
            let Some(p) = v.get(i).map(|p| p.clamp(0.0, 100.0) as f32 / 100.0) else { continue };
            if shape == 5 {
                disc(&mut vals, x, y, (o * p.sqrt()).max(0.8), 1); // its area
            } else {
                let (s, c) = (p.clamp(0.03, 0.998) * std::f32::consts::TAU).sin_cos();
                let big = (p > 0.5) as u8;
                _ = write!(vals, "M{x:.2} {:.2}A{o:.2} {o:.2} 0 {big} 1 {:.2} {:.2}L{:.2} {:.2}A{inner:.2} {inner:.2} 0 {big} 0 {x:.2} {:.2}Z", y - o, x + o * s, y - o * c, x + inner * s, y - inner * c, y - inner);
            }
        }
        (across as f32 * (d + 2.0) - 2.0, vals, track)
    } else {
        let (w, gap) = if n <= 8 { (3.0, 1.5) } else { (2.0, 1.0) };
        let (vals, track) = columns(v, n, w, gap, h);
        (n as f32 * (w + gap) - gap, vals, track)
    }
}

/// An item of the card, ready to lay out.
struct Item {
    k: usize,
    fmt: Format,
    label: String,
    text: String,
    ring: String,
    value: f64,
    color: f32,
    hist: usize,
    /// "cores": each logical processor's usage.
    bars: Vec<f64>,
}

/// A tile of the hover.
struct Tile {
    /// Its history (`tail`): the metric's, or its drive's.
    hist: usize,
    /// "cores": each logical processor's usage (drawn instead of the bar or the graph).
    cores: Vec<f64>,
    label: String,
    note: Option<(String, f32)>,
    value: String,
    unit: String,
    bar: f64,
    color: f32,
}

impl System {
    fn raw(&self, k: usize, s: &SystemStats) -> Option<Raw> {
        let p = |v: Option<f64>| v.map(|v| Raw { value: v, raw: v });
        match METRICS[k] {
            "cpu" => p(Some(s.cpu)),
            "ram" => p(ratio(Some(s.ram_used), Some(s.ram_total))),
            "gpu" => p(s.gpu),
            "gpuMem" => p(ratio(s.gpu_mem_used, s.gpu_mem_total)),
            "gpuTemp" => p(s.gpu_temp),
            "cpuTemp" => p(s.cpu_temp),
            "disk" => p(s.disk),
            "diskSpace" => p(ratio(s.disk_used, s.disk_total)),
            // The busiest one. Shown once Windows has two samples of each; coloured by the whole CPU.
            "cores" => s.cores.iter().copied().reduce(f64::max).map(|top| Raw { value: top, raw: s.cpu }),
            "battery" => p(s.battery),
            "net" => s.net_down.map(|d| Raw { value: (d + s.net_up.unwrap_or(0.0)) / self.net_peak * 100.0, raw: d }),
            _ => None,
        }
    }

    fn short(&self, key: &str) -> &'static str {
        match key {
            "cpu" => "CPU",
            "cores" if self.es => "NÚCLEOS",
            "cores" => "CORES",
            "cpuTemp" => "CPU°",
            "ram" => "RAM",
            "gpu" => "GPU",
            "gpuTemp" => "GPU°",
            "gpuMem" => "VRAM",
            "disk" if self.es => "DISCO",
            "disk" => "DISK",
            "diskSpace" => "C:",
            "net" if self.es => "RED",
            "net" => "NET",
            _ => "BAT",
        }
    }

    fn arrow(&self) -> &'static str {
        ["↓", "↑", "↕"][self.card.net_dir]
    }

    /// Fold one sample into the history (replayed samples take the same path as live ones).
    fn take(&mut self, x: &Sample) {
        if self.seq.is_some_and(|q| x.seq <= q) {
            return;
        }
        self.seq = Some(x.seq);
        let s = &x.stats;
        self.net_peak = (self.net_peak * 0.97).max(s.net_down.unwrap_or(0.0) + s.net_up.unwrap_or(0.0)).max(NET_MIN);
        let put = |h: &mut VecDeque<f32>, v: f64| {
            if h.len() == SLOTS {
                h.pop_front();
            }
            h.push_back(v as f32);
        };
        for k in 0..NI {
            if let Some(m) = self.raw(k, s) {
                let mut h = std::mem::take(&mut self.hist[k]);
                put(&mut h, if k == NET { m.raw } else { m.value });
                self.hist[k] = h;
            }
        }
        if let Some(d) = s.net_down {
            let u = s.net_up.unwrap_or(0.0);
            put(&mut self.hist[H_UP], u);
            put(&mut self.hist[H_TOTAL], d + u);
        }
        for d in &s.drives {
            let i = match self.drive_hist.iter().position(|(r, _)| *r == d.root) {
                Some(i) => i,
                None => {
                    self.drive_hist.push((d.root.clone(), VecDeque::new()));
                    self.drive_hist.len() - 1
                }
            };
            put(&mut self.drive_hist[i].1, drive_pct(d));
        }
        self.last = Some(s.clone());
    }

    fn peak(&self, h: usize) -> f64 {
        if matches!(h, NET | H_UP | H_TOTAL) { self.hist[h].iter().fold(NET_MIN, |a, &v| a.max(v as f64)) } else { 100.0 }
    }

    /// The last `n` samples of a history.
    fn tail(&self, h: usize, n: usize) -> Vec<f32> {
        let d = if h < H_DRIVES { &self.hist[h] } else { match self.drive_hist.get(h - H_DRIVES) { Some(d) => &d.1, None => return Vec::new() } };
        d.iter().skip(d.len().saturating_sub(n)).copied().collect()
    }

    /// The history index of a drive's space.
    fn drive_slot(&self, root: &str) -> usize {
        H_DRIVES + self.drive_hist.iter().position(|(r, _)| r == root).unwrap_or(usize::MAX - H_DRIVES)
    }

    fn watch(&mut self) {
        if !self.watching {
            self.watching = true;
            self.seq = None;
            self.net_peak = NET_MIN;
            self.hist.iter_mut().for_each(VecDeque::clear);
            self.drive_hist.clear();
            for x in system_watch(&self.to, 0) {
                self.take(&x);
            }
        }
    }

    fn unwatch(&mut self) {
        if std::mem::take(&mut self.watching) {
            system_unwatch(&self.to, 0);
        }
    }

    /// The text of a card item for a number (`ring`: the shorter one inside a ring).
    fn card_text(&self, k: usize, num: f64) -> (String, String) {
        let f = &self.card.fmt;
        match kind_of(k) {
            Kind::Net => (format!("{}{}", self.arrow(), f.rate(num)), f.rate(num)),
            Kind::Temp => (f.temp(num), format!("{}", f.conv(num).round())),
            _ => (f.pct(num), format!("{}", num.round())),
        }
    }

    /// The room a value keeps on one line, so what follows stays put as its digits come and go.
    fn text_room(&self, k: usize, text: &str, fs: f32) -> f32 {
        let f = &self.card.fmt;
        let usual = match kind_of(k) {
            Kind::Net => self.card_text(k, if f.bits { 111_000.0 } else { 888.0 * 1024.0 }).0,
            Kind::Temp => f.pct(88.0).replace('%', if f.fahrenheit { "°F" } else { "°" }),
            _ => f.pct(88.0),
        };
        text_w(text, fs, 600).max(text_w(&usual, fs, 600))
    }

    fn items(&self) -> Vec<Item> {
        let c = &self.card;
        let mut out = Vec::new();
        let named = |l: &str| if c.labels { l.to_string() } else { String::new() };
        for &k in &c.show {
            let fmt = c.fmt_of(k);
            // The space: one item per fixed drive ("C:", "D:"...).
            if k == SPACE
                && let Some(s) = &self.last
                && !s.drives.is_empty()
            {
                for d in &s.drives {
                    let v = drive_pct(d);
                    let (text, ring) = self.card_text(k, v);
                    out.push(Item { k, fmt, label: named(&d.root), text, ring, value: v, color: c.look.color(Kind::Use, v), hist: self.drive_slot(&d.root), bars: Vec::new() });
                }
                continue;
            }
            // One number for all of them: the busiest's.
            let top = k == CORES && fmt != Format::Cores;
            let label = if !top { named(self.short(METRICS[k])) } else if self.es { named("MÁX") } else { named(&crate::lang::en("max").to_uppercase()) };
            let (num, value, color, hist) = match &self.last {
                // Before the first sample: empty cells.
                None => (0.0, 0.0, NONE, k),
                Some(s) => {
                    let Some(m) = self.raw(k, s) else { continue };
                    if k == NET {
                        let (d, u) = (s.net_down.unwrap_or(0.0), s.net_up.unwrap_or(0.0));
                        let (n, h) = [(d, NET), (u, H_UP), (d + u, H_TOTAL)][c.net_dir];
                        (n, m.value, c.look.color(Kind::Net, 0.0), h)
                    } else {
                        (if top { m.value } else { m.raw }, m.value, c.look.color(kind_of(k), m.raw), k)
                    }
                }
            };
            let (text, ring) = self.card_text(k, num);
            let bars = if k == CORES { self.last.as_ref().map_or_else(Vec::new, |s| s.cores.clone()) } else { Vec::new() };
            out.push(Item { k, fmt, label, text, ring, value, color, hist, bars });
        }
        out
    }

    fn build(&mut self) {
        let items = self.items();
        if items.is_empty() {
            self.view = Some(data(0.0, &[], &[]));
            return;
        }
        let c = self.card.clone();
        let i = self.icon;
        let fs = super::text_px(i);
        let sp = c.spacing;
        let ring = super::ring_px(i, c.inline);
        let (lf, cf) = ((i * 0.24).clamp(7.5, 10.0), fs * 0.85);
        // A label under something: its letters stand a little apart (system.slint `Named`).
        let under = |l: &str| text_w(l, lf, 400) + l.chars().count() as f32 * lf * 0.04 + 0.5;
        let barw = (i * 1.2).round();
        let (sw, sh) = ((i * 1.5).round(), (i * 0.5).round());
        let rowh = fs * 1.15;
        let rowgap = 2.0 * sp;
        // Between two items. Side by side with their texts they stand further apart than each from its own.
        let round = |f: Format| !c.inline && matches!(f, Format::Rings | Format::Cores);
        let gap = |a: Format, b: Format| if round(a) && round(b) { i * 0.3 * sp } else { (12.0 * sp).max(9.0) };
        let mut ss: Vec<String> = Vec::with_capacity(items.len() * 4);
        let mut ns: Vec<f32> = Vec::with_capacity(items.len() * 9);
        let mut x = 4.0f32;
        let mut idx = 0;
        while idx < items.len() {
            if items[idx].fmt.stacks() {
                // A run of bars / text items: columns of up to 3 rows (one `inline`, where what goes over
                // or under a ring or a graph goes beside it).
                let mut j = idx;
                while j < items.len() && items[j].fmt.stacks() {
                    j += 1;
                }
                let fit = ((self.card_h - 2.0) / rowh).floor().clamp(1.0, 3.0) as usize; // as many as the bar has room for
                let rows = if c.inline { 1 } else { (j - idx).min(fit) };
                let rowgap = rowgap.min((self.card_h - 2.0 - rows as f32 * rowh) / (rows - 1).max(1) as f32).max(0.0);
                let bh = rows as f32 * rowh + (rows - 1) as f32 * rowgap;
                for a in (idx..j).step_by(rows) {
                    if a > 0 {
                        x += gap(items[a - 1].fmt, items[a].fmt);
                    }
                    let col = &items[a..(a + rows).min(j)];
                    // Its bars start and end together.
                    let widest = |f: &dyn Fn(&Item) -> f32| col.iter().filter(|it| it.fmt == Format::Bars).map(f).fold(0.0, f32::max);
                    let lblw = widest(&|it| if it.label.is_empty() { 0.0 } else { text_w(&it.label, fs, 400) });
                    let valw = widest(&|it| self.text_room(it.k, &it.text, fs));
                    let mut col_w = 0.0f32;
                    for (r, it) in col.iter().enumerate() {
                        let has = !it.label.is_empty();
                        let (w, la, lb) = if it.fmt == Format::Bars {
                            (lblw + if has { 6.0 } else { 0.0 } + barw + 6.0 + valw, lblw, valw)
                        } else {
                            let lw = if has { text_w(&it.label, fs, 400) } else { 0.0 };
                            let vw = if c.inline { self.text_room(it.k, &it.text, fs) } else { text_w(&it.text, fs, 600) };
                            (lw + if has { fs * 0.28 } else { 0.0 } + vw, lw, 0.0)
                        };
                        col_w = col_w.max(w);
                        ss.extend([it.label.clone(), it.text.clone(), String::new(), String::new()]);
                        ns.extend([it.value as f32, it.color, x, w, la, lb, it.fmt as u8 as f32, r as f32 * (rowh + rowgap), bh]);
                    }
                    x += col_w;
                }
                idx = j;
            } else {
                let it = &items[idx];
                if idx > 0 {
                    x += gap(items[idx - 1].fmt, it.fmt);
                }
                let has = !it.label.is_empty();
                if it.fmt == Format::Cores {
                    // As tall as a ring. Until the first numbers: as many empty ones as Windows
                    // reports, so nothing moves when they arrive.
                    let n = if it.bars.is_empty() { std::thread::available_parallelism().map_or(4, |n| n.get()) } else { it.bars.len() };
                    let (cols_w, vals, track) = cells(&it.bars, n, c.cores, ring);
                    let w = if c.inline { cols_w + if has { SIDE + text_w(&it.label, fs, 400) } else { 0.0 } } else { cols_w.max(under(&it.label)) };
                    ss.extend([it.label.clone(), String::new(), vals, track]);
                    ns.extend([it.value as f32, it.color, x, w, cols_w, 0.0, Format::Cores as u8 as f32, 0.0, ring + if has && !c.inline { 1.0 + lf * 1.15 } else { 0.0 }]);
                    x += w;
                } else if it.fmt == Format::Rings {
                    let net = kind_of(it.k) == Kind::Net;
                    let inner_px = if net { (i * 0.19).clamp(7.0, 10.0) } else { (i * 0.26).clamp(9.0, 12.0) };
                    if c.inline {
                        // The number after the label: the ring is too small for it.
                        let lw = if has { text_w(&it.label, fs, 400) } else { 0.0 };
                        let vw = self.text_room(it.k, &it.text, fs);
                        let tw = lw + vw + if lw > 0.0 && vw > 0.0 { fs * 0.4 } else { 0.0 };
                        let w = ring + if tw > 0.0 { SIDE + tw } else { 0.0 };
                        ss.extend([it.label.clone(), it.ring.clone(), it.text.clone(), String::new()]);
                        ns.extend([it.value as f32, it.color, x, w, 0.0, vw, 0.0, 0.0, ring]);
                        x += w;
                        idx += 1;
                        continue;
                    }
                    let w = ring.max(under(&it.label)).max(if net { text_w(&it.ring, inner_px, 600) } else { 0.0 });
                    ss.extend([it.label.clone(), it.ring.clone(), String::new(), String::new()]);
                    ns.extend([it.value as f32, it.color, x, w, inner_px, 0.0, 0.0, 0.0, ring + if has { 1.0 + lf * 1.15 } else { 0.0 }]);
                    x += w;
                } else {
                    let caption = if has { text_w(&it.label, cf, 400) + 6.0 } else { 0.0 };
                    let w = if c.inline { caption + self.text_room(it.k, &it.text, cf) + SIDE + sw } else { sw.max(caption + text_w(&it.text, cf, 600)) };
                    let (line, fill, dot) = spark(&self.tail(it.hist, c.history), self.peak(it.hist), sw, sh, c.history);
                    ss.extend([it.label.clone(), it.text.clone(), line, fill]);
                    ns.extend([it.value as f32, it.color, x, w, sw, dot, 3.0, 0.0, if c.inline { sh.max(cf * 1.15) } else { cf * 1.15 + 1.0 + sh }]);
                    x += w;
                }
                idx += 1;
            }
        }
        let mut hn = vec![0.0f32; 10];
        hn[1] = items.len() as f32;
        hn[2] = ring;
        hn[3] = fs;
        hn[4] = self.last.is_none() as u8 as f32;
        hn[5] = c.inline as u8 as f32;
        hn[6] = lf;
        hn[7] = barw;
        hn[8] = sh;
        hn[9] = cf;
        hn.extend(ns);
        let refs: Vec<&str> = ss.iter().map(String::as_str).collect();
        self.view = Some(data(x + 4.0, &refs, &hn));
    }

    fn tiles(&self, s: &SystemStats) -> Vec<Tile> {
        let h = &self.hover;
        let f = &h.fmt;
        let mut out = Vec::new();
        for &k in &h.metrics {
            // The space: one tile per fixed drive, its used / total underneath.
            if k == SPACE && !s.drives.is_empty() {
                for d in &s.drives {
                    let v = drive_pct(d);
                    out.push(Tile {
                        hist: self.drive_slot(&d.root),
                        cores: Vec::new(),
                        label: if h.labels { d.root.clone() } else { String::new() },
                        note: h.det_used.then(|| (format!("{}/{} GB", gb(d.used), gb(d.total)), NONE)),
                        value: f.num(v),
                        unit: if f.units { "%".into() } else { String::new() },
                        bar: v,
                        color: h.look.color(Kind::Use, v),
                    });
                }
                continue;
            }
            let Some(m) = self.raw(k, s) else { continue };
            let kind = kind_of(k);
            let mut t = Tile {
                hist: k,
                cores: Vec::new(),
                label: if h.labels { self.short(METRICS[k]).to_string() } else { String::new() },
                note: None,
                value: f.num(m.raw),
                unit: if f.units { "%".into() } else { String::new() },
                bar: m.value,
                color: h.look.color(kind, m.raw),
            };
            let temp_note = |c: Option<f64>| c.filter(|_| h.det_temp).map(|c| (f.temp(c), h.look.color(Kind::Temp, c)));
            let used = |u: Option<u64>, tot: Option<u64>| match (u, tot) {
                (Some(u), Some(tot)) if tot > 0 && h.det_used => Some((format!("{}/{} GB", gb(u), gb(tot)), NONE)),
                _ => None,
            };
            match METRICS[k] {
                "cpuTemp" | "gpuTemp" => {
                    t.value = f.num(f.conv(m.raw));
                    t.unit = if f.units { if f.fahrenheit { "°F" } else { "°C" }.into() } else { String::new() };
                }
                "cpu" => t.note = temp_note(s.cpu_temp),
                // The whole CPU's number; the busiest processor beside it.
                "cores" => {
                    t.cores = s.cores.clone();
                    if let Some(top) = s.cores.iter().copied().reduce(f64::max) {
                        t.note = Some((format!("{} {}", if self.es { "máx." } else { crate::lang::en("max") }, f.pct(top)), h.look.color(Kind::Use, top)));
                    }
                }
                "gpu" => t.note = temp_note(s.gpu_temp),
                "ram" => t.note = used(Some(s.ram_used), Some(s.ram_total)),
                "gpuMem" => t.note = used(s.gpu_mem_used, s.gpu_mem_total),
                "diskSpace" => t.note = used(s.disk_used, s.disk_total),
                "disk" => {
                    t.note = match (h.det_disk, ratio(s.disk_used, s.disk_total), s.disk_used, s.disk_total) {
                        (0, Some(c), _, _) => Some((format!("C: {}%", c.round()), NONE)),
                        (1, _, Some(u), Some(tot)) if tot > 0 => Some((format!("{} GB {}", gb(tot.saturating_sub(u)), if self.es { "libres" } else { crate::lang::en("free") }), NONE)),
                        _ => None,
                    }
                }
                "net" => {
                    let (n, u) = rate_parts(m.raw, f.bits);
                    t.value = format!("↓{n}");
                    t.unit = if f.units { format!("{u}/s") } else { String::new() };
                    if h.det_net_up {
                        t.note = Some((format!("↑{}", f.rate(s.net_up.unwrap_or(0.0))), NONE));
                    }
                }
                "battery" if s.charging && h.det_charging => t.note = Some(("⚡".into(), NONE)),
                _ => {}
            }
            out.push(t);
        }
        out
    }

    /// Bottom lines: two texts per line, the first left and the second right.
    fn lines(&self, s: &SystemStats) -> Vec<(String, String)> {
        let f = &self.hover.fmt;
        let es = self.es;
        let txt: Vec<String> = self
            .hover
            .footer
            .iter()
            .flat_map(|&k| match FOOTER[k] {
                "gpuName" => s.gpu_name.iter().cloned().collect(),
                "uptime" => vec![format!("{} {}", if es { "Encendido" } else { crate::lang::en("Up") }, uptime(s.uptime))],
                "ram" => vec![format!("RAM {}/{} GB", gb(s.ram_used), gb(s.ram_total))],
                // Every fixed drive's free space, each its own text.
                "disk" => s.drives.iter().map(|d| format!("{} {} GB {}", d.root, gb(d.total.saturating_sub(d.used)), if es { "libres" } else { crate::lang::en("free") })).collect(),
                _ => s.net_down.map(|d| format!("↓{}  ↑{}", f.rate(d), f.rate(s.net_up.unwrap_or(0.0)))).into_iter().collect::<Vec<_>>(),
            })
            .collect();
        txt.chunks(2).map(|c| (c[0].clone(), c.get(1).cloned().unwrap_or_default())).collect()
    }
}

/// The area chart in px: (line path, fill path, y of the newest point). Newest sample at
/// the right edge, a short history fills less of the width (`slots` samples fill all of it); 1 px of
/// headroom top and bottom.
fn spark(h: &[f32], max: f64, w: f32, ht: f32, slots: usize) -> (String, String, f32) {
    if h.len() < 2 {
        return (String::new(), String::new(), if h.is_empty() { -1.0 } else { ht / 2.0 });
    }
    let step = 100.0 / (slots.max(2) - 1) as f32;
    let first = 100.0 - (h.len() - 1) as f32 * step;
    let pt = |i: usize, v: f32| (first + i as f32 * step, 29.0 - (v as f64 / max.max(1e-9)).clamp(0.0, 1.0) as f32 * 28.0);
    let (kx, ky) = (w / 100.0, ht / 30.0);
    let mut line = String::with_capacity(h.len() * 40);
    let mut prev = (0.0, 0.0);
    for (i, &v) in h.iter().enumerate() {
        let (x, y) = pt(i, v);
        if i == 0 {
            _ = write!(line, "M{:.1} {:.1}", x * kx, y * ky);
        } else {
            let mx = (prev.0 + x) / 2.0 * kx;
            _ = write!(line, "C{mx:.1} {:.1} {mx:.1} {:.1} {:.1} {:.1}", prev.1 * ky, y * ky, x * kx, y * ky);
        }
        prev = (x, y);
    }
    let fill = format!("{line}L{:.1} {ht:.1}L{:.1} {ht:.1}Z", w, first * kx);
    (line, fill, prev.1 * ky)
}

impl System {
    fn parse(&mut self, inst: &WidgetInstance, s: &Settings) {
        // `migrate`: the saved options over the defaults, key by key.
        self.card = Card::parse(&inst.opts);
        self.hover = Hover::parse(&inst.opts);
        self.icon = super::scale(s);
        self.card_h = super::card_h(s);
        self.card.inline |= super::slim(s);
        if super::column(s).is_some() {
            self.card.cores = 2; // a ring's width: the busiest one's number
        }
        self.es = crate::lang::is_es(&s.lang);
    }
}

impl Widget for System {
    fn configure(&mut self, inst: &WidgetInstance, s: &Settings) {
        self.parse(inst, s);
        if self.demo
            && let Some(l) = &mut self.last
        {
            l.gpu_name = Some(String::from(if self.es { "Tarjeta gráfica" } else { crate::lang::en("Graphics card") }));
        }
        self.build();
    }

    fn view(&self) -> WData {
        self.view.clone().unwrap_or_else(|| data(0.0, &[], &[]))
    }

    fn on_event(&mut self, ev: &Event) -> bool {
        match ev {
            Event::System { to, sample } if self.watching && *to == self.to => {
                let before = self.seq;
                self.take(sample);
                if self.seq == before {
                    return false;
                }
                self.build();
                true
            }
            _ => false,
        }
    }

    fn input(&mut self, ev: WIn) -> bool {
        if let WIn::Up(Button::Left, ..) = ev {
            // ShellExecute, not a spawn: taskmgr asks for elevation, which CreateProcess can't do.
            zlagdock_core::shell::apps::launch("taskmgr".into());
        }
        false
    }

    fn seen(&mut self, on: bool) {
        if on {
            self.watch();
            self.build();
        } else {
            self.unwatch();
        }
    }

    fn pop(&self, _room: &super::Room) -> Option<PopView> {
        let h = &self.hover;
        if h.metrics.is_empty() && h.footer.is_empty() {
            return None;
        }
        let Some(s) = &self.last else {
            let d = data(0.0, &["", "", "", if self.es { "Cargando…" } else { crate::lang::en("Loading…") }], &[0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0]);
            return Some(PopView { d, w: 292.0, h: 13.0 });
        };
        let tiles = self.tiles(s);
        let lines = self.lines(s);
        let graph = h.style == 1;
        let mut cols = if h.columns > 0 { h.columns } else if graph { 2 } else { 3 }.min(tiles.len()).max(1);
        // In a block of Start, as many as it has room for, and more when they'd be taller than it.
        if let Some((bw, bh)) = block().filter(|_| h.columns == 0) {
            let fits = |n: usize, w: f32| n < tiles.len() && (n + 1) as f32 * (w + 6.0) - 6.0 <= bw;
            while fits(cols, if graph { 136.0 } else { 99.0 }) || graph && fits(cols, 90.0) && tiles.len().div_ceil(cols) as f32 * 70.0 > bh {
                cols += 1;
            }
        }
        // Tile width per column count; the CSS width adds the popover's padding and border (13 px per side).
        let tw0 = if graph { [190.0, 144.0, 144.0][cols.min(3) - 1] } else { [150.0, 99.0, 280.0 / 3.0][cols.min(3) - 1] };
        let w = if tiles.is_empty() { if graph { 294.0 } else { 204.0 } } else { (tw0 * cols as f32 + 6.0 * (cols - 1) as f32).round() };
        let w = block().map_or(w, |b| b.0);
        let tw = ((w - 6.0 * (cols - 1) as f32) / cols as f32).floor();
        let rows = tiles.len().div_ceil(cols);
        let under = if lines.is_empty() { 0.0 } else { (if rows > 0 { 8.0 } else { 0.0 }) + lines.len() as f32 * 13.0 + (lines.len() - 1) as f32 * 3.0 };
        let th = [52.0f32, 79.0, 42.0][h.style];
        let th = block().filter(|_| rows > 0).map_or(th, |b| ((b.1 - under + 6.0) / rows as f32 - 6.0).floor().clamp(th * if graph { 0.75 } else { 1.0 }, th * if graph { 3.0 } else { 1.5 }));
        let gh = th - 45.0; // the graph's, under the number
        let mut ss: Vec<String> = Vec::with_capacity(2 + tiles.len() * 6 + lines.len() * 2);
        let mut ns: Vec<f32> = vec![h.style as f32, cols as f32, tw, th, tiles.len() as f32, tw - 3.0, lines.len() as f32, 0.0];
        ss.extend([String::new(), String::new()]);
        for t in &tiles {
            // Per processor: columns across the tile where the graph or the bar (6 px) go;
            // numbers only: none.
            let cores = !t.cores.is_empty() && h.style != 2;
            let (line, fill, dot) = if cores {
                let n = t.cores.len();
                let gap = if n > 24 { 1.0 } else { 2.0 };
                let bw = ((tw - 16.0 - gap * (n - 1) as f32) / n as f32).max(1.0);
                let (vals, track) = columns(&t.cores, n, bw, gap, if graph { gh } else { 6.0 });
                (vals, track, -1.0)
            } else if graph {
                spark(&self.tail(t.hist, h.history), self.peak(t.hist), tw - 3.0, gh, h.history)
            } else {
                (String::new(), String::new(), -1.0)
            };
            let (note, nc) = t.note.clone().unwrap_or_default();
            ss.extend([t.label.clone(), note, t.value.clone(), t.unit.clone(), line, fill]);
            ns.extend([t.bar as f32, t.color, if t.note.is_some() { nc } else { NONE }, dot, cores as u8 as f32]);
        }
        for (l, r) in &lines {
            ss.extend([l.clone(), r.clone()]);
        }
        let mut height: f32 = if rows > 0 { rows as f32 * th + (rows - 1) as f32 * 6.0 } else { 0.0 };
        height += under;
        Some(PopView { d: data(0.0, &ss.iter().map(String::as_str).collect::<Vec<_>>(), &ns), w, h: height })
    }
}

impl Drop for System {
    fn drop(&mut self) {
        self.unwatch();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats() {
        let f = Fmt::default();
        assert_eq!(f.rate(820.0), "820 B");
        assert_eq!(f.rate(3.2 * 1024.0 * 1024.0), "3.2 M");
        assert_eq!(f.rate(900.0 * 1024.0), "900 K");
        assert_eq!(f.rate(1000.0), "1.0 K"); // 1000 B → 0.98 K
        assert_eq!(Fmt { bits: true, ..f }.rate(1000.0), "8.0 Kb");
        assert_eq!((f.pct(12.4), f.temp(70.4)), ("12%".into(), "70°".into()));
        let g = Fmt { units: false, fahrenheit: true, prec: 1, ..f };
        assert_eq!((g.pct(12.34), g.temp(100.0)), ("12.3".into(), "212.0".into()));
        assert_eq!(uptime(90_000), "1 d 1 h");
        assert_eq!(uptime(3700), "1 h 1 min");
        assert_eq!(uptime(600), "10 min");
    }

    #[test]
    fn colors() {
        let l = Look::default();
        assert_eq!((l.color(Kind::Use, 59.0), l.color(Kind::Use, 60.0), l.color(Kind::Use, 90.0)), (ACCENT, AMBER, RED));
        assert_eq!((l.color(Kind::Temp, 50.0), l.color(Kind::Temp, 70.0), l.color(Kind::Temp, 85.0)), (GREEN, AMBER, RED));
        assert_eq!((l.color(Kind::Bat, 80.0), l.color(Kind::Bat, 30.0), l.color(Kind::Bat, 15.0)), (GREEN, AMBER, RED));
        let o = serde_json::json!({ "colors": "accent", "warnUse": 10, "okColor": "#102030", "critColor": "#ff5a5f", "warnColor": "bad" });
        let m = Look::parse(&OPTS.read(&o));
        assert!(m.accent_only && m.warn_use == 10.0 && m.warn == AMBER && m.crit == RED);
        assert_eq!(m.color(Kind::Temp, 99.0), enc(0x102030));
        assert_eq!(Look::parse(&OPTS.read(&serde_json::json!({ "critColor": "#123456" }))).crit, enc(0x123456));
    }

    #[test]
    fn spark_shape() {
        let (l, f, dot) = spark(&[], 100.0, 36.0, 12.0, SLOTS);
        assert!(l.is_empty() && f.is_empty() && dot < 0.0);
        let h: Vec<f32> = (0..SLOTS).map(|i| if i == SLOTS - 1 { 100.0 } else { 0.0 }).collect();
        let (l, f, dot) = spark(&h, 100.0, 100.0, 30.0, SLOTS);
        assert!(l.starts_with("M0.0 29.0") && l.matches('C').count() == SLOTS - 1);
        assert!(f.ends_with("L100.0 30.0L0.0 30.0Z"));
        assert!((dot - 1.0).abs() < 1e-3); // full scale: 1 px from the top
        // A shorter window (10 samples) fills the whole width too.
        let (l, _, _) = spark(&h[SLOTS - 10..], 100.0, 100.0, 30.0, 10);
        assert!(l.starts_with("M0.0 29.0"));
    }

    fn parsed(o: Value) -> System {
        let inst = WidgetInstance { id: "a".into(), kind: "system".into(), place: zlagdock_core::settings::Place::Dock, group: None, opts: o };
        let mut w = System::default();
        // English whatever this PC's language (the labels below are checked).
        w.parse(&inst, &Settings { lang: "en".into(), ..Settings::default() });
        w
    }
    fn names(l: &[usize], all: &[&str]) -> Vec<String> {
        l.iter().map(|&i| all[i].to_string()).collect()
    }

    #[test]
    fn opts() {
        // Defaults: today's look.
        let w = parsed(serde_json::json!({}));
        assert_eq!(names(&w.card.show, &METRICS), ["cpu", "ram", "gpu", "battery"]);
        assert!(w.card.format == Format::Rings && w.card.labels && w.card.fmt.units && w.card.history == SLOTS);
        assert_eq!(names(&w.hover.metrics, &METRICS), ["cpu", "gpu", "ram", "gpuMem", "disk", "net", "battery"]);
        assert_eq!(names(&w.hover.footer, &FOOTER), ["gpuName", "uptime"]);
        assert!(w.hover.style == 1 && w.hover.det_temp && w.hover.det_disk == 0);

        // Saved with the old keys: cards / cardStyle become hover, `show` keeps the METRICS order.
        let w = parsed(serde_json::json!({ "show": ["net", "cpu", "nope"], "format": "bars", "cards": ["gpu", "uptime"], "cardStyle": "bar" }));
        assert_eq!(names(&w.card.show, &METRICS), ["cpu", "net"]);
        assert_eq!(w.card.format, Format::Bars);
        assert_eq!(names(&w.hover.metrics, &METRICS), ["gpu"]);
        assert_eq!(names(&w.hover.footer, &FOOTER), ["uptime"]);
        assert_eq!(w.hover.style, 0);
        let w = parsed(serde_json::json!({ "cards": [] }));
        assert!(w.hover.metrics.is_empty() && w.hover.footer.is_empty() && w.pop(&crate::widgets::Room::default()).is_none());

        // The first version's switches.
        let w = parsed(serde_json::json!({ "cpu": false }));
        assert_eq!(names(&w.card.show, &METRICS), ["ram", "battery"]);

        // New schema: the saved order is kept; each side is independent.
        let w = parsed(serde_json::json!({
            "show": ["net", "cpu"], "format": "text", "styles": { "cpu": "graph", "net": "nope" }, "labels": false,
            "units": false, "tempUnit": "f", "netDir": "total", "spacing": "compact", "history": 5,
            "hover": { "metrics": ["battery", "ram"], "footer": [], "style": "number", "columns": 2, "precision": 1,
                       "history": 20, "detDisk": "free", "detNetUp": false, "labels": "no" }
        }));
        assert_eq!(names(&w.card.show, &METRICS), ["net", "cpu"]);
        assert!(w.card.format == Format::Text && w.card.styles[0] == Some(Format::Graph) && w.card.styles[NET].is_none());
        assert!(!w.card.labels && !w.card.fmt.units && w.card.fmt.fahrenheit && w.card.net_dir == 2 && w.card.spacing == 0.5);
        assert_eq!(w.card.history, 10); // clamped
        assert_eq!(names(&w.hover.metrics, &METRICS), ["battery", "ram"]);
        assert!(w.hover.footer.is_empty() && w.hover.style == 2 && w.hover.columns == 2 && w.hover.fmt.prec == 1);
        assert!(w.hover.fmt.units && !w.hover.fmt.fahrenheit); // hover keeps its own units
        assert!(w.hover.labels && w.hover.history == 20 && w.hover.det_disk == 1 && !w.hover.det_net_up);

        // Wrong types: defaults.
        let w = parsed(serde_json::json!({ "show": 3, "format": 7, "labels": "x", "hover": { "metrics": 1, "style": 4 } }));
        assert_eq!(names(&w.card.show, &METRICS), ["cpu", "ram", "gpu", "battery"]);
        assert!(w.card.format == Format::Rings && w.card.labels);
        assert_eq!(w.hover.metrics.len(), 7);
        assert_eq!(w.hover.style, 1);
    }

    #[test]
    fn schema_defaults() {
        let o = OPTS.read(&serde_json::json!({}));
        assert_eq!(o.strings("show"), ["cpu", "ram", "gpu", "battery"]);
        assert_eq!((o.pick("format"), o.pick("netDir"), o.pick("spacing"), o.num64("history")), (0, 0, 1, 60.0));
        assert!(o.flag("labels") && o.flag("units") && o.value("styles").as_object().is_some_and(|m| m.is_empty()));
        assert_eq!((o.pick("colors"), o.num64("warnUse"), o.num64("critTemp"), o.num64("critBat")), (0, 60.0, 85.0, 15.0));
        assert_eq!((o.str("okColor"), o.str("warnColor"), o.str("critColor")), ("", "#f5b301", "#ff5a5f"));
        let h = o.obj("hover");
        assert_eq!(h.strings("metrics"), ["cpu", "gpu", "ram", "gpuMem", "disk", "net", "battery"]);
        assert_eq!(h.strings("footer"), ["gpuName", "uptime"]);
        assert_eq!((h.pick("style"), h.num64("columns"), h.num64("precision"), h.pick("detDisk"), h.num64("history")), (0, 0.0, 0.0, 0, 60.0));
        assert!(h.flag("labels") && h.flag("units") && h.flag("detTemp") && h.flag("detUsed") && h.flag("detNetUp") && h.flag("detCharging"));
    }

    #[test]
    fn drives_and_cores() {
        assert_eq!((METRICS[CORES], METRICS[SPACE], METRICS[NET]), ("cores", "diskSpace", "net"));
        let mut w = parsed(serde_json::json!({ "show": ["cores", "diskSpace"], "hover": { "metrics": ["cores", "diskSpace"], "footer": ["disk"], "style": "bar" } }));
        let gib = 1024u64.pow(3);
        let d = |r: &str, used: u64| Drive { root: r.into(), used: used * gib, total: 100 * gib };
        let stats = SystemStats { cpu: 30.0, cores: vec![10.0, 90.0], drives: vec![d("C:", 50), d("D:", 25)], ..Default::default() };
        w.take(&Sample { seq: 0, stats: stats.clone() });
        // The card: the processors' columns, then one item per drive.
        let items = w.items();
        assert_eq!(items.iter().map(|i| i.label.as_str()).collect::<Vec<_>>(), ["CORES", "C:", "D:"]);
        assert!(items[0].fmt == Format::Cores && items[0].bars == [10.0, 90.0]);
        assert_eq!((items[1].value, items[2].value), (50.0, 25.0));
        assert_eq!(w.tail(items[2].hist, 5), [25.0]);
        // The hover: the same, the busiest processor beside the CPU's number; free space per drive.
        let tiles = w.tiles(&stats);
        assert_eq!(tiles.iter().map(|t| t.label.as_str()).collect::<Vec<_>>(), ["CORES", "C:", "D:"]);
        assert_eq!((tiles[0].value.as_str(), tiles[0].note.as_ref().map(|n| n.0.as_str())), ("30", Some("max 90%")));
        assert_eq!(tiles[1].note.as_ref().map(|n| n.0.as_str()), Some("50.0/100.0 GB"));
        assert_eq!(w.lines(&stats), [("C: 50.0 GB free".to_string(), "D: 75.0 GB free".to_string())]);
        // Columns: the whole ones, and each value from the bottom (at least 1 px).
        let (v, t) = columns(&[0.0, 100.0], 2, 2.0, 1.0, 10.0);
        assert_eq!(t, "M0.0 0h2.0v10.0h-2.0ZM3.0 0h2.0v10.0h-2.0Z");
        assert_eq!(v, "M0.0 9.0h2.0v1.0h-2.0ZM3.0 0.0h2.0v10.0h-2.0Z");
        assert_eq!(columns(&[], 2, 2.0, 1.0, 10.0).0, "");
        // Every shape stays within its height, in even rows; one number of all is the busiest's.
        for n in [2, 6, 8, 12, 16, 20, 24, 32, 64] {
            for h in [12.0, 16.0, 28.0, 50.0] {
                for shape in [0, 1, 4, 5] {
                    let (w, _, track) = cells(&[], n, shape, h);
                    assert!(w > 0.0 && w <= 191.0 && track.matches('Z').count() >= n, "{n} in {h} as {shape}: {w}");
                }
            }
        }
        for f in ["text", "graph"] {
            w.card = Card::parse(&serde_json::json!({ "show": ["cores"], "styles": { "cores": f } }));
            let i = &w.items()[0];
            assert_eq!((i.label.as_str(), i.text.as_str(), w.tail(i.hist, 5)), ("MAX", "90%", vec![90.0]));
        }
    }

    #[test]
    fn one_line() {
        crate::settings_app::headless::in_memory();
        let xs = |layout: &str, cpu: f64| {
            let mut w = parsed(serde_json::json!({ "show": ["cpu", "ram", "net"], "format": "text", "layout": layout }));
            w.last = Some(SystemStats { cpu, ram_total: 100, ram_used: 39, net_down: Some(86.0 * 1024.0), ..Default::default() });
            w.net_peak = NET_MIN;
            w.build();
            let v = w.view();
            let n: Vec<f32> = slint::Model::iter(&v.n).collect();
            (0..3).map(|i| (n[12 + 9 * i], n[17 + 9 * i])).collect::<Vec<_>>()
        };
        // Stacked: one x, three heights. On one line: one height, each past the one before.
        let s = xs("stack", 13.0);
        assert!(s[0].0 == s[2].0 && s[0].1 < s[1].1 && s[1].1 < s[2].1);
        let l = xs("inline", 13.0);
        assert!(l[0].0 < l[1].0 && l[1].0 < l[2].0 && l.iter().all(|p| p.1 == 0.0));
        // A digit less moves nothing.
        assert_eq!(l, xs("inline", 9.0));
    }

    #[test]
    fn samples() {
        let mut w = System::default();
        // Samples are deduplicated by seq (history replay vs live) and the history is bounded.
        w.net_peak = NET_MIN;
        for q in [0, 1, 1, 0, 2] {
            w.take(&Sample { seq: q, stats: SystemStats { cpu: 10.0 + q as f64, ..Default::default() } });
        }
        assert_eq!(w.hist[0].iter().copied().collect::<Vec<_>>(), vec![10.0, 11.0, 12.0]);
        assert_eq!(w.tail(0, 2), vec![11.0, 12.0]);
    }
}
