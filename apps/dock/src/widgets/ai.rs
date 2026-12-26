//! The AI usage widget (options/ai.json): plan usage per provider as rings / bars / compact /
//! minimal / a ring in one line, hover for every meter. Data is `zlagdock_core::sources::ai::ai_usage` (network / log reads), run
//! on a worker thread; the result comes back through an `Inbox`. Refresh: once a minute while a
//! dock is visible (`next_wake`), plus a 30 s tick for the reset countdowns when they are shown.
//! Credentials stay inside core (`secrets`): nothing here reads or prints a key.
//!
//! Options: the card ones are top-level in `opts`, the popover ones live in `opts.hover` (nothing
//! is shared between the two). `parse` also reads the pre-split keys (`popBars`, `popReset`,
//! `popMeters`, and the card's `emphasis` for the popover), like popups/quick/ai.rs `migrate`.
use super::schema::{Opts as Got, Schema};
use super::util::{now_ms, utc_offset_min};
use super::cols::{Sec, block, flow, high, split, tallest};
use super::{Inbox, PopView, WIn, Widget, data, text_w};
use crate::platform::Button;
use crate::lang::{is_es, tr};
use crate::ui::WData;
use zlagdock_core::bus::Event;
use zlagdock_core::sources::ai::switch::{Stuck, switch, switches};
use zlagdock_core::sources::ai::{Auth, Fail, Meter, Provider, ai_usage, forget, named, own, source};
use zlagdock_core::settings::{Settings, WidgetInstance};
use serde_json::Value;
use std::cell::Cell;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

/// This type's options (Settings reads the same file).
static OPTS: LazyLock<Schema> = LazyLock::new(|| Schema::parse(include_str!("options/ai.json")));

/// This type's options.json (the quick editor checks its edits against it).
pub(crate) fn schema() -> &'static Schema {
    &OPTS
}

pub fn new(_inst: &WidgetInstance) -> Option<Box<dyn Widget>> {
    Some(Box::new(Ai::default()))
}

/// Settings' preview: invented usage for each configured provider at a fixed moment, answered
/// 2 min ago; it never asks a provider nor reads a key.
pub fn demo(_inst: &WidgetInstance) -> Box<dyn Widget> {
    Box::new(Ai { demo: Some(now_ms()), ..Ai::default() })
}

/// A provider's sample meters, shaped as core's (`ai_usage`) for that source.
fn sample(id: &str, now: f64) -> Provider {
    const H: f64 = 3_600_000.0;
    let pc = |id: &str, label: &str, p: f64, hours: f64| Meter { id: id.into(), label: label.into(), percent: Some(p), value: None, unit: None, resets: Some(now + hours * H) };
    let sum = |id: &str, label: &str, v: f64, unit: &'static str| Meter { id: id.into(), label: label.into(), percent: None, value: Some(v), unit: Some(unit), resets: None };
    let meters = match source(id).map_or(id, |s| s.id) {
        "claude_cli" => vec![pc("five_hour", "5h", 42.0, 2.25), pc("seven_day", "Weekly", 63.0, 77.0), pc("seven_day_sonnet", "Weekly Sonnet", 18.0, 77.0)],
        "claude_local" => vec![sum("tokens_5h", "5h", 1_240_000.0, "tokens"), sum("tokens_7d", "7 days", 8_400_000.0, "tokens")],
        "codex_local" => vec![pc("primary", "5h", 27.0, 3.2), pc("secondary", "Weekly", 38.0, 98.0)],
        "cursor" => vec![pc("cursor_plan", "Plan", 35.0, 290.0), pc("cursor_auto", "Auto", 12.0, 290.0)],
        "antigravity" => vec![pc("five_hour_gemini", "5h Gemini", 42.0, 1.7), pc("seven_day_gemini", "Weekly Gemini", 30.0, 120.0), pc("seven_day_claude/gpt", "Weekly Claude/GPT", 12.0, 120.0)],
        "anthropic_admin" => vec![sum("cost_month", "This month", 42.5, "usd")],
        "openai_admin" => vec![sum("cost_month", "This month", 18.2, "usd")],
        _ if source(id).is_some_and(|s| !s.plan) => vec![sum("balance", "Balance", 24.6, "usd")],
        _ => vec![pc("five_hour", "5h", 42.0, 1.7), pc("seven_day", "Weekly", 30.0, 120.0)],
    };
    // Another account, another address and less of it used.
    let n = id.split_once('#').and_then(|(_, n)| n.parse::<u8>().ok()).unwrap_or(1);
    let account = if n > 1 { format!("jane{n}@example.com") } else { "jane@example.com".into() };
    let meters = meters.into_iter().map(|m| Meter { percent: m.percent.map(|p| (p / n as f64).round()), ..m }).collect();
    Provider { source: id.into(), name: name_of(id), account: Some(account), meters, error: None }
}

#[derive(Clone, Copy, PartialEq, Default, Debug)]
enum Format {
    #[default]
    Rings,
    Bars,
    Compact,
    Minimal,
    /// One line: its logo (or name), a ring, the percentage. The rest is in the panel.
    Line,
}

/// What's between the line format's parts (ai.slint).
const LINE_GAP: f32 = 6.0;

/// Which meters of a provider: all of them, the first two, only the first, only the second.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Sel {
    All,
    Main,
    First,
    Second,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Tint {
    Threshold,
    Accent,
    Provider,
}

/// What one place (the card, or the popover) decides on its own.
#[derive(Clone, PartialEq, Debug)]
struct Look {
    hide: Vec<String>,
    remaining: bool,
    /// Providers shown the other way round (what is left instead of used, or the reverse).
    flip: Vec<String>,
    logo: bool,
    names: bool,
    pct: bool,
    reset: bool,
    /// Reset as a clock time instead of a countdown.
    abs: bool,
    sel: Sel,
    tint: Tint,
    warn: f64,
    crit: f64,
}

impl Look {
    /// This provider shows what is left (else what is used).
    fn rem(&self, source: &str) -> bool {
        self.remaining != self.flip.iter().any(|f| f == source)
    }

    fn shown(&self, pct: f64, source: &str) -> f64 {
        if self.rem(source) { 100.0 - pct } else { pct }
    }

    /// Colour code for ai.slint: -1 the accent, else 0xRRGGBB.
    fn code(&self, used: f64, source: &str) -> f32 {
        match self.tint {
            Tint::Accent => -1.0,
            Tint::Provider => brand(source),
            Tint::Threshold if used >= self.crit => RED,
            Tint::Threshold if used >= self.warn => AMBER,
            Tint::Threshold => -1.0,
        }
    }

    /// Like `code`; a meter with a period (`st`: its pace state, 1 runs out before the reset, 2
    /// near / at the limit) turns amber by its pace, not by `warn`: 66 % of the week used on its
    /// 5th day is on track.
    fn code_p(&self, used: f64, source: &str, st: Option<u8>) -> f32 {
        match (self.tint, st) {
            (Tint::Threshold, Some(st)) if used >= self.crit || st == 2 => RED,
            (Tint::Threshold, Some(1)) => AMBER,
            (Tint::Threshold, Some(_)) => -1.0,
            _ => self.code(used, source),
        }
    }

    fn reset_text(&self, at: f64, now: f64, es: bool) -> String {
        if self.abs { clock_text(at, now, utc_offset_min() as f64 * 60000.0, es) } else { until_text(at, now) }
    }
}

const RED: f32 = 0xff5a5f as f32;
const AMBER: f32 = 0xf5b301 as f32;
const GREEN: f32 = 0x4cd277 as f32;

struct Opts {
    sources: Vec<String>,
    format: Format,
    card: Look,
    pop: Look,
    /// Popover only: whose account, big rings instead of bars, width in px.
    account: bool,
    rings: bool,
    width: f32,
}

/// The card's `Look` from normalized options (`crit` is at least `warn`).
fn look(o: &Got) -> Look {
    let warn = o.num64("warnAt");
    Look {
        hide: o.strings("hide").into_iter().map(str::to_owned).collect(),
        remaining: o.str("emphasis") == "remaining",
        flip: o.strings("flip").into_iter().map(str::to_owned).collect(),
        logo: o.flag("showLogo"),
        names: o.flag("showNames"),
        pct: o.flag("showPct"),
        reset: o.flag("showReset"),
        abs: o.str("resetStyle") == "absolute",
        sel: sel(o),
        tint: tint(o),
        warn,
        crit: o.num64("critAt").max(warn),
    }
}

fn sel(o: &Got) -> Sel {
    [Sel::All, Sel::Main, Sel::First, Sel::Second][o.pick("meters")]
}

fn tint(o: &Got) -> Tint {
    [Tint::Threshold, Tint::Accent, Tint::Provider][o.pick("color")]
}

/// The saved options over options.json's defaults.
fn parse(opts: &Value) -> Opts {
    let o = OPTS.read(opts);
    // The card shows up to 3 meters ("all", the default); the old "main" (first two) means "all" now.
    let mut card = look(&o);
    if card.sel == Sel::Main {
        card.sel = Sel::All;
    }
    // The popover says it all for every meter, so it has little of its own; the levels are the card's.
    let h = o.obj("hover");
    let pop = Look {
        hide: h.strings("hide").into_iter().map(str::to_owned).collect(),
        remaining: h.str("emphasis") == "remaining",
        flip: vec![],
        logo: true,
        names: true,
        pct: true,
        reset: true,
        abs: h.str("resetStyle") == "absolute",
        sel: sel(&h),
        tint: tint(&h),
        ..card.clone()
    };
    Opts {
        sources: o.strings("sources").into_iter().map(str::to_owned).collect(),
        format: [Format::Rings, Format::Bars, Format::Compact, Format::Minimal, Format::Line][o.pick("format")],
        card,
        pop,
        account: h.flag("account"),
        rings: h.str("style") == "rings",
        width: h.num("width"),
    }
}

#[derive(Default)]
struct Ai {
    /// What is fetched: the configured sources shown in the card or the popover.
    sources: Vec<String>,
    /// Every configured source (the card shows the ones not hidden there).
    all: Vec<String>,
    o: Option<Opts>,
    icon: f32,
    es: bool,
    data: Option<Vec<Provider>>,
    /// When each source last answered with numbers (unix ms), for the popover's "updated" time.
    at: Vec<(String, f64)>,
    inbox: Inbox<(u32, Vec<Provider>)>,
    /// Bumped when the sources change: older answers are dropped.
    epoch: u32,
    busy: bool,
    seen: bool,
    next_fetch: Option<Instant>,
    /// The countdowns move on every 30 s (only while some are on screen).
    tick: Option<Instant>,
    view: Option<WData>,
    /// The pointer is on the popover's refresh button, whose right edge is at `btn_x`.
    hov_btn: bool,
    btn_x: Cell<f32>,
    /// Settings' preview: its fixed "now" (unix ms); the data are `sample`s, nothing is fetched.
    demo: Option<f64>,
    /// The account being put in use (the panel's "Use this account"), and how it went.
    using: Option<String>,
    used: Inbox<Switched>,
    /// How the last one went, under its provider for a while.
    said: Option<(String, Switched, Instant)>,
}

/// The height of an error or note (kind 2) in a column `w` wide.
fn note_h(s: &str, w: f32) -> f32 {
    // ponytail: wrap estimate, one line off at worst
    (text_w(s, 11.0, 400) / ((w - 21.0) * 0.92)).ceil().max(1.0) * 15.0
}

/// How long the panel says how a switch of account went.
const SAID_FOR: Duration = Duration::from_secs(60);

impl<T: Send + 'static> Default for Inbox<T> {
    fn default() -> Self {
        Inbox::new()
    }
}

impl Widget for Ai {
    fn configure(&mut self, inst: &WidgetInstance, s: &Settings) {
        let mut o = parse(&inst.opts);
        if super::slim(s) && o.format != Format::Minimal {
            o.format = Format::Line; // the others have two lines
        }
        self.icon = super::scale(s);
        self.es = is_es(&s.lang);
        // Hidden in both places: no need to ask for it.
        let sources: Vec<String> = o.sources.iter().filter(|s| !(o.card.hide.contains(s) && o.pop.hide.contains(s))).cloned().collect();
        self.all = o.sources.clone();
        self.o = Some(o);
        if sources != self.sources {
            self.sources = sources;
            self.data = None;
            self.epoch += 1;
            self.busy = false;
            self.next_fetch = None;
            if let Some(now) = self.demo {
                self.data = Some(self.sources.iter().map(|s| sample(s, now)).collect());
                self.at = self.sources.iter().map(|s| (s.clone(), now - 120_000.0)).collect();
            } else if self.seen {
                self.fetch();
            }
        }
        self.build();
    }

    fn view(&self) -> WData {
        self.view.clone().unwrap_or_else(|| data(0.0, &[], &[]))
    }

    fn seen(&mut self, on: bool) {
        self.seen = on;
        if on && !self.busy && self.next_fetch.is_none_or(|t| t <= Instant::now()) {
            self.fetch();
        }
    }

    fn next_wake(&self) -> Option<Instant> {
        // Nothing runs while every dock is hidden.
        let timed = if self.seen { [self.next_fetch, self.tick] } else { [None, None] };
        [self.inbox.due(), self.used.due(), timed[0], timed[1]].into_iter().flatten().min()
    }

    fn on_wake(&mut self) -> bool {
        let now = Instant::now();
        let mut changed = false;
        if let Some(r) = self.used.take()
            && let Some(id) = self.using.take()
        {
            // Its new numbers come with `Event::Account`.
            self.said = Some((told_at(&id, &r, &self.all).into(), r, now));
            changed = true;
        }
        if let Some((g, v)) = self.inbox.take()
            && g == self.epoch
        {
            // A failed ask (a 429, no network) keeps what that source showed before; the
            // popover's "updated" time says how old it is. Not once it's signed out, nor another
            // account's.
            let old = self.data.take().unwrap_or_default();
            let t = now_ms();
            let v = v
                .into_iter()
                .map(|p| match old.iter().find(|o| o.source == p.source && !o.meters.is_empty()) {
                    Some(o) if p.meters.is_empty() && p.account == o.account && p.error.is_some_and(|e| !matches!(e, Fail::SignedOut | Fail::NoKey)) => o.clone(),
                    _ => {
                        self.at.retain(|(s, _)| *s != p.source);
                        self.at.push((p.source.clone(), t));
                        p
                    }
                })
                .collect();
            self.data = Some(v);
            self.busy = false;
            self.next_fetch = Some(now + Duration::from_secs(60));
            changed = true;
        }
        if self.seen && !self.busy && self.next_fetch.is_some_and(|t| t <= now) {
            self.fetch();
        }
        if self.tick.is_some_and(|t| t <= now) {
            changed = true;
        }
        if changed {
            self.build();
        }
        changed
    }

    fn on_event(&mut self, ev: &Event) -> bool {
        // Another account in use: whose is each, and its numbers.
        if !matches!(ev, Event::Account) || self.demo.is_some() || !self.sources.iter().any(|s| switches(s)) {
            return false;
        }
        self.epoch += 1;
        self.busy = false;
        self.next_fetch = None;
        if self.seen {
            self.fetch();
        }
        true
    }

    fn pop_action(&mut self, id: &str, v: f32) -> bool {
        let Some(id) = self.all.get(v as usize).filter(|_| id == "use" && self.demo.is_none() && self.using.is_none()).cloned() else { return false };
        self.said = None;
        self.using = Some(id.clone());
        let to = self.used.clone();
        std::thread::spawn(move || to.put(switch(&id)));
        true
    }

    fn pop(&self, room: &super::Room) -> Option<PopView> {
        self.o.as_ref().map(|o| self.pop_view(o, room))
    }

    fn pop_grab(&self, x: f32, y: f32) -> bool {
        let right = self.btn_x.get();
        !((right - 24.0..=right).contains(&x) && y <= 22.0 && !self.sources.is_empty())
    }

    fn pop_input(&mut self, ev: WIn) -> bool {
        match ev {
            WIn::Move(x, y) => {
                let h = !self.pop_grab(x, y);
                std::mem::replace(&mut self.hov_btn, h) != h
            }
            WIn::Leave => std::mem::replace(&mut self.hov_btn, false),
            // The refresh button asks every source again, past core's cache.
            WIn::Up(Button::Left, x, y) if !self.pop_grab(x, y) && !self.busy => {
                self.sources.iter().for_each(|s| forget(s));
                self.fetch();
                true
            }
            _ => false,
        }
    }
}

impl Ai {
    /// Now (unix ms), or the preview's fixed moment.
    fn now(&self) -> f64 {
        self.demo.unwrap_or_else(now_ms)
    }

    /// Ask core on a worker (it blocks on the network). The answer lands in the inbox.
    fn fetch(&mut self) {
        self.busy = true;
        self.next_fetch = None;
        let (g, src, inbox) = (self.epoch, self.sources.clone(), self.inbox.clone());
        std::thread::spawn(move || inbox.put((g, ai_usage(src))));
    }

    /// The configured providers not hidden by `hide`, empty, until the first answer.
    fn list(&self, hide: &[String]) -> Vec<Provider> {
        match &self.data {
            Some(v) => v.iter().filter(|p| !hide.contains(&p.source)).cloned().collect(),
            None => self.sources.iter().filter(|s| !hide.contains(s)).map(|s| Provider { source: s.clone(), name: name_of(s), account: None, meters: vec![], error: None }).collect(),
        }
    }

    fn build(&mut self) {
        let Some(o) = self.o.as_ref() else { return };
        let c = &o.card;
        let list = self.list(&c.hide);
        let now = self.now();
        let i = self.icon;
        let fs = super::text_px(i);
        let gap = i * 0.35;
        let ring = super::ring_px(i, o.format == Format::Line);
        let f2 = fs * 0.9;
        let es = self.es;
        let mut s: Vec<String> = vec![];
        // Globals [format, count, font px, ring px], then 15 per provider:
        // [x, w, a shown, a used, b shown, b used, c shown, c used, text w, value w, bad, logo's ink,
        //  a tint, b tint, c tint] (-1: none; tints: -1 accent, else 0xRRGGBB). a, b, c are the
        // provider's first three meters (c: e.g. the Fable weekly). The logo stands in front of
        // the name, or for it when names are off. text w / value w: see each format below.
        let lg = fs.round();
        let f3 = (i * 0.28).clamp(8.5, fs * 0.85); // up to three lines of it
        let mut n = vec![o.format as u8 as f32, list.len() as f32, fs, ring];
        let mut x = 0.0f32;
        let mut any_reset = false;
        for p in &list {
            let pc: Vec<&Meter> = p.meters.iter().filter(|m| m.percent.is_some()).collect();
            let (a, b, m3) = match c.sel {
                Sel::First => (pc.first().copied(), None, None),
                Sel::Second => (pc.get(1).or(pc.first()).copied(), None, None),
                Sel::Main => (pc.first().copied(), pc.get(1).copied(), None),
                Sel::All => (pc.first().copied(), pc.get(1).copied(), pc.get(2).copied()),
            };
            let sh = |m: Option<&Meter>| m.map_or(-1.0, |m| c.shown(m.percent.unwrap(), &p.source) as f32);
            let used = |m: Option<&Meter>| m.map_or(-1.0, |m| m.percent.unwrap() as f32);
            let tint = |m: Option<&Meter>| m.map_or(-1.0, |m| c.code(m.percent.unwrap(), &p.source));
            // The percentage text of a meter ("" when percentages are off or there is no meter).
            let pt = |m: Option<&Meter>| m.filter(|_| c.pct).map(|m| pct_text(c.shown(m.percent.unwrap(), &p.source))).unwrap_or_default();
            let any = p.meters.iter().find_map(|m| m.resets);
            let r = if matches!(c.sel, Sel::Main | Sel::All) { any } else { a.and_then(|m| m.resets).or(any) };
            any_reset |= c.reset && r.is_some() && o.format != Format::Line;
            let until = c.reset.then(|| r.map(|r| c.reset_text(r, now, es))).flatten();
            let val = match (a, p.meters.first()) {
                (Some(_), _) if !c.pct => String::new(),
                (Some(a), _) => pct_text(c.shown(a.percent.unwrap(), &p.source)),
                (None, Some(m)) => amount(m, es),
                _ => "—".into(),
            };
            let bad = p.error.is_some() && p.meters.is_empty();
            let (mut au, mut ash) = (used(a), sh(a));
            let (name, v1, dim): (String, String, String);
            let (v2, v3) = (pt(b), pt(m3));
            let (w, tw, vw);
            let (mark, ink) = if c.logo { logo_of(&p.source) } else { ("", 0.0) };
            let logo = !mark.is_empty();
            // Logo, then the name: the head line's width at font size `f`.
            let head = |f: f32| {
                let l = if logo { lg } else { 0.0 };
                if c.names { l + if l > 0.0 { 4.0 } else { 0.0 } + text_w(&p.name, f, 600) } else { l }
            };
            match o.format {
                Format::Rings => {
                    if a.is_none() && p.meters.is_empty() {
                        (au, ash) = (0.0, 0.0);
                    }
                    let ring_on = au >= 0.0;
                    dim = until.as_ref().map(|u| format!("· {u}")).unwrap_or_default();
                    name = if c.names { p.name.clone() } else { String::new() };
                    v1 = val.clone();
                    vw = if val.is_empty() { 0.0 } else { text_w(&val, fs, 400) + fs * 0.3 };
                    let row = text_w(&val, fs, 400) + if dim.is_empty() { 0.0 } else { fs * 0.3 + text_w(&dim, fs, 400) };
                    tw = head(fs).max(row);
                    w = if ring_on { ring + 7.0 } else { 0.0 } + tw;
                }
                // One row: [logo + (name over reset)] [up to 3 bars, each with its % on the right].
                // text w: the left block (0: none); value w: the % column.
                Format::Bars => {
                    name = if c.names { p.name.clone() } else { String::new() };
                    dim = until.clone().unwrap_or_default();
                    v1 = val.clone();
                    let l = if logo { lg } else { 0.0 };
                    let col = text_w(&name, f2, 600).max(text_w(&dim, f3, 400));
                    let left = l + if l > 0.0 && col > 0.0 { 4.0 } else { 0.0 } + col;
                    let pw = [&v1, &v2, &v3].iter().map(|v| text_w(v, f3, 400)).fold(0.0, f32::max);
                    let right = if a.is_some() { bar_w(i) + if pw > 0.0 { 5.0 + pw } else { 0.0 } } else { pw };
                    tw = left;
                    vw = pw;
                    w = left + if left > 0.0 && right > 0.0 { 8.0 } else { 0.0 } + right;
                }
                // One row: [logo] [name] [big % over a thin bar] [the other meters as mini bars, then the reset].
                // text w: the big column; value w: the mini column (0: none).
                Format::Compact => {
                    name = if c.names { p.name.clone() } else { String::new() };
                    dim = until.clone().unwrap_or_default();
                    v1 = val.clone();
                    let mb = (i * 0.45).round();
                    let big = if val.is_empty() && a.is_some() { mb * 1.3 } else { text_w(&val, fs * 1.4, 600) };
                    let mpw = text_w(&v2, f3, 400).max(text_w(&v3, f3, 400));
                    let mini = (if b.is_some() { mb + if mpw > 0.0 { 4.0 + mpw } else { 0.0 } } else { 0.0 }).max(text_w(&dim, f3, 400));
                    let parts = [if logo { lg } else { 0.0 }, text_w(&name, fs, 600), big, mini];
                    let (sum, k) = parts.iter().filter(|w| **w > 0.0).fold((0.0, 0), |(s, k), w| (s + w, k + 1));
                    tw = big;
                    vw = mini;
                    w = sum + 7.0 * (k.max(1) - 1) as f32;
                }
                Format::Minimal => {
                    name = if c.names { p.name.clone() } else { String::new() };
                    v1 = val.clone();
                    dim = until.as_ref().map(|u| format!("· {u}")).unwrap_or_default();
                    vw = 0.0;
                    let parts = [lg, text_w(&name, fs, 600), text_w(&val, fs, 400), text_w(&dim, fs, 400)];
                    let cnt = [logo, !name.is_empty(), !val.is_empty(), !dim.is_empty()];
                    let (sum, k) = parts.iter().zip(cnt).filter(|(_, c)| *c).fold((0.0, 0), |(s, k), (w, _)| (s + w, k + 1));
                    tw = sum + 5.0 * (k.max(1) - 1) as f32;
                    w = 8.0 + 7.0 + tw;
                }
                Format::Line => {
                    if a.is_none() && p.meters.is_empty() {
                        (au, ash) = (0.0, 0.0);
                    }
                    name = if logo { String::new() } else { p.name.clone() };
                    v1 = val.clone();
                    dim = String::new();
                    tw = if logo { lg } else { text_w(&name, fs, 600) };
                    vw = text_w(&val, fs, 600);
                    let parts = [tw, if au >= 0.0 { ring } else { 0.0 }, vw];
                    w = parts.iter().sum::<f32>() + LINE_GAP * (parts.iter().filter(|w| **w > 0.0).count().max(1) - 1) as f32;
                }
            }
            n.extend([x, w, ash, au, sh(b), used(b), sh(m3), used(m3), tw, vw, bad as u8 as f32, ink, tint(a), tint(b), tint(m3)]);
            // Per provider: [name, value, dim, b pct, c pct, logo, its name even if it isn't shown].
            s.extend([name, v1, dim, v2, v3, mark.into(), p.name.clone()]);
            x += w + gap;
        }
        // Sources but all hidden in the card: nothing to show (w 0). No sources at all: "AI".
        let total = if list.is_empty() { if o.sources.is_empty() { text_w("AI", fs, 400) } else { 0.0 } } else { x - gap };
        // Countdowns on screen: the card's, the popover's and its "updated" line.
        let pop_reset = self.data.as_ref().is_some_and(|v| v.iter().any(|p| !o.pop.hide.contains(&p.source) && p.meters.iter().any(|m| m.resets.is_some())));
        let want = any_reset || pop_reset || self.data.is_some();
        self.tick = want.then(|| Instant::now() + Duration::from_secs(30));
        let refs: Vec<&str> = s.iter().map(String::as_str).collect();
        self.view = Some(data(total, &refs, &n));
    }

    fn pop_view(&self, o: &Opts, room: &super::Room) -> PopView {
        let l = &o.pop;
        let t = tr(self.es);
        let list = self.list(&l.hide);
        let now = self.now();
        let (div, between) = (12.0, 14.0);
        let mut parts: Vec<(Items, Sec)> = vec![];
        // Per provider: header (logo + name), then each meter: how it's going in words, its bar or
        // ring with a mark where an even spend would be by now, what's left and when it renews.
        // The accounts its app could use instead go under the one it uses, a line each.
        let usable = |p: &Provider| role(&p.source, p.error, &self.all) == Some(Role::Usable);
        let first = |p: &Provider| p.source.split('#').next().unwrap_or_default().to_owned();
        let under = |p: &Provider| usable(p) && list.iter().any(|f| f.source == first(p) && role(&f.source, f.error, &self.all) == Some(Role::InUse));
        let (w, two) = split(o.width, list.iter().filter(|p| !under(p)).count() > 1);
        for p in list.iter().filter(|p| !under(p)) {
            let mut it = Items::default();
            let mut y = 0.0f32;
            let (mark, ink) = logo_of(&p.source);
            it.put(1, y, 20.0, &p.name, mark, ink, 0.0);
            y += 30.0;
            // Whose it is, close under the name (a key's end is only of use in Settings); at its
            // right, whether it's the one its app uses or the click that makes it so.
            let who = p.account.as_deref().filter(|_| o.account && !source(&p.source).is_some_and(|s| matches!(s.auth, Auth::Key(_)))).unwrap_or_default();
            let (used, at) = match role(&p.source, p.error, &self.all) {
                _ if self.data.is_none() => ("", -1.0),
                Some(Role::InUse) => (t("In use", "En uso"), -1.0),
                Some(Role::Usable) if self.using.as_ref() == Some(&p.source) => (t("Switching…", "Cambiando…"), -1.0),
                Some(Role::Usable) => (t("Use this account", "Usar esta cuenta"), self.all.iter().position(|s| *s == p.source).map_or(-1.0, |i| i as f32)),
                None => ("", -1.0),
            };
            if !who.is_empty() || !used.is_empty() {
                y = (y - 8.0).max(0.0);
                it.put(3, y, 14.0, who, used, if used.is_empty() { 0.0 } else { text_w(used, 11.0, 600) + 10.0 }, at);
                y += 20.0;
            }
            if let Some((_, r, _)) = self.said.as_ref().filter(|s| s.0 == p.source && s.2.elapsed() < SAID_FOR) {
                let s = used_text(&p.source, r, self.es);
                let h = note_h(&s, w);
                it.put(2, y, h, &s, "", 0.0, 0.0);
                y += h + 6.0;
            }
            if let Some(e) = p.error {
                let e = fail_text(&p.source, e, self.es);
                let h = note_h(&e, w);
                it.put(2, y, h, &e, "", 0.0, 0.0);
                y += h;
            } else if p.meters.is_empty() && p.error.is_none() {
                it.put(3, y, 14.0, if self.data.is_some() { t("No data yet", "Aún no hay datos") } else { t("Loading…", "Cargando…") }, "", 0.0, 0.0);
                y += 14.0;
            }
            let ms: Vec<&Meter> = match l.sel {
                Sel::All => p.meters.iter().collect(),
                Sel::Main => p.meters.iter().take(2).collect(),
                Sel::First => p.meters.first().into_iter().collect(),
                Sel::Second => p.meters.get(1).or(p.meters.first()).into_iter().collect(),
            };
            // What has no percentage (spend, credits) is a line in either style.
            let (rings, lines): (Vec<&Meter>, Vec<&Meter>) = ms.into_iter().partition(|m| o.rings && m.percent.is_some());
            let cols = match rings.len() {
                4 => 2,
                n => n.clamp(1, 3),
            };
            let cw = w / cols as f32;
            for (r, row) in rings.chunks(cols).enumerate() {
                if r > 0 {
                    y += between;
                }
                let px = (cw - 12.0).min(if block().is_some() { 110.0 } else { 84.0 }).round();
                y += 4.0;
                let left = (w - cw * row.len() as f32) / 2.0;
                let mut texts: [Vec<(String, f32)>; 3] = Default::default();
                for (k, m) in row.iter().enumerate() {
                    let g = self.gauge(p, m, l, now);
                    let n = it.n.len();
                    it.put(14, y, px, &g.pct, g.word, g.shown, g.code);
                    if let Some(e) = g.expected {
                        it.put(15, y, px, "", "", e, 0.0);
                    }
                    it.shift((it.n.len() - n) / ITEM, left + k as f32 * cw + (cw - px) / 2.0, 0.0);
                    // (The time in one piece.)
                    let reset = g.reset.map(|(long, u)| long.replace(&u, &u.replace(' ', "\u{a0}")));
                    for (to, text) in texts.iter_mut().zip([(g.label, -2.0), (g.verdict.unwrap_or_default(), g.tone), (reset.unwrap_or_default(), -4.0)]) {
                        to.push(text);
                    }
                }
                // Under them their names, how they go and when they renew, each on a line of its own.
                y += px + 8.0;
                for (texts, (size, weight)) in texts.iter().zip([(13.0, 600), (11.0, 600), (11.0, 400)]) {
                    let lines = texts.iter().map(|t| if t.0.is_empty() { 0.0 } else if text_w(&t.0, size, weight) > cw - 8.0 { 2.0 } else { 1.0 }).fold(0.0, f32::max);
                    for (k, (text, tone)) in texts.iter().enumerate().filter(|t| !t.1.0.is_empty()) {
                        it.put(16, y, lines * (size * 1.4).ceil(), text, "", cw - 8.0, *tone);
                        it.shift(1, left + k as f32 * cw + 4.0, 0.0);
                    }
                    y += lines * (size * 1.4).ceil() + if lines > 0.0 { 1.0 } else { 0.0 };
                }
            }
            for (j, m) in lines.into_iter().enumerate() {
                if j > 0 || !rings.is_empty() {
                    y += between;
                }
                if m.percent.is_none() {
                    let said = if m.value.is_some() { amount(m, self.es) } else { t("No data", "Sin datos").into() };
                    it.put(4, y, 20.0, &label_of(m, self.es), &said, 0.0, -2.0);
                    y += 20.0;
                    continue;
                }
                let g = self.gauge(p, m, l, now);
                it.put(4, y, 18.0, &g.label, g.verdict.as_deref().unwrap_or_default(), 0.0, g.tone);
                y += 23.0;
                it.put(5, y, 12.0, "", "", g.shown, g.code);
                if let Some(e) = g.expected {
                    it.put(7, y - 3.0, 18.0, "", "", e, 0.0);
                }
                y += 15.0;
                let room = text_w(&g.pct, 17.0, 600) + 5.0;
                // The number takes the meter's colour only when it warns.
                it.put(8, y, 22.0, &g.pct, g.word, room, if l.tint == Tint::Threshold && g.code >= 0.0 { g.code } else { -2.0 });
                if let Some((long, short)) = &g.reset {
                    let fits = room + text_w(g.word, 12.0, 400) + 12.0 + text_w(long, 12.0, 400) <= w;
                    it.put(6, y, 22.0, if fits { long } else { short }, "", 0.0, 0.0);
                }
                y += 22.0;
            }
            for (j, a) in list.iter().filter(|a| under(a) && first(a) == p.source).enumerate() {
                if j == 0 {
                    y += between + 2.0;
                    it.put(3, y, 14.0, t("Switch account", "Cambiar de cuenta"), "", 0.0, 0.0);
                    y += 18.0;
                }
                y = self.other(&mut it, a, o, y, now);
            }
            parts.push((it, Sec::new(true, w, y.max(1.0), div * 2.0 + 1.0)));
        }
        // Too tall for one column: two, for as long as the panel stays open.
        let secs: Vec<Sec> = parts.iter().map(|p| p.1).collect();
        let mut f = flow(&secs, tallest(TALL), two || block().is_none() && room.keep(0, 0) > 0);
        if f.split {
            // Each provider in the shorter column so far, when that leaves less of one empty.
            let mut tall = [0.0f32; 2];
            let (mut order, right): (Vec<usize>, Vec<usize>) = (0..secs.len()).partition(|&i| {
                let left = tall[0] <= tall[1];
                tall[usize::from(!left)] += secs[i].h + secs[i].sep;
                left
            });
            order.extend(right);
            let mut even = flow(&order.iter().map(|&i| secs[i]).collect::<Vec<_>>(), TALL, true);
            if even.h < f.h {
                let at = even.at.clone();
                order.iter().zip(at).for_each(|(&i, a)| even.at[i] = a);
                f = even;
            }
        }
        room.keep(0, f.split as usize);
        let mut it = Items::default();
        for ((part, _), at) in parts.iter().zip(&f.at) {
            if !at.top {
                it.put(0, at.y - div - 1.0, 1.0, "", "", 0.0, 0.0);
                it.shift(1, at.x, 0.0);
            }
            it.n.extend(&part.n);
            it.s.extend_from_slice(&part.s);
            it.shift(part.n.len() / ITEM, at.x, at.y);
        }
        let (mut total, mut y) = (f.w.max(w), f.h);
        if let Some(p) = list.first() {
            // The "updated" time and the refresh button, at the panel's top right.
            let x = total - w;
            self.btn_x.set(x + w);
            let ago = self.ago(&p.source, now);
            // 0 idle, 1 pointer on it, 2 fetching.
            let st = if self.busy { 2.0 } else if self.hov_btn { 1.0 } else { 0.0 };
            it.put(10, 0.0, 20.0, &ago, "", st, 0.0);
            it.shift(1, x, 0.0);
        } else {
            let msg = if o.sources.is_empty() { t("No providers: add one in the Widget tab", "Sin proveedores: añade uno en la pestaña Widget") } else { t("All providers are hidden", "Todos los proveedores están ocultos") };
            it.put(3, 0.0, 15.0, msg, "", 0.0, 0.0);
            (total, y) = (w, 15.0);
        }
        let refs: Vec<&str> = it.s.iter().map(String::as_str).collect();
        let mut n = vec![(it.n.len() / ITEM) as f32, w];
        n.extend(&it.n);
        // ponytail: two columns taller than the screen are cut, not scrolled; needs some 25 meters.
        PopView { d: data(0.0, &refs, &n), w: total, h: high(y.max(1.0)) }
    }

    /// What the popover says of a meter with a percentage.
    fn gauge(&self, p: &Provider, m: &Meter, l: &Look, now: f64) -> Gauge {
        let t = tr(self.es);
        let used = m.percent.unwrap_or_default();
        let pa = pace(m, used, now, l.crit, self.es);
        let code = l.code_p(used, &p.source, pa.as_ref().map(|p| p.state));
        Gauge {
            label: label_of(m, self.es),
            pct: pct_text(l.shown(used, &p.source)),
            word: if l.rem(&p.source) { t("left", "restante") } else { t("used", "usado") },
            shown: l.shown(used, &p.source) as f32,
            code,
            expected: pa.as_ref().map(|pa| l.shown(pa.expected, &p.source) as f32),
            tone: match pa.as_ref().map(|p| p.state) {
                Some(2) => RED,
                Some(1) => AMBER,
                _ if used >= l.crit => RED,
                _ => GREEN,
            },
            verdict: pa.map(|p| p.text),
            reset: m.resets.map(|r| {
                let u = l.reset_text(r, now, self.es);
                (if l.abs { t("Resets: {t}", "Se renueva: {t}") } else { t("Resets in {t}", "Se renueva en {t}") }.replace("{t}", &u), u)
            }),
        }
    }

    /// Another account its app could use, at `y`: whose it is, what's used of it and the click that
    /// makes it the one. Returns where it ends.
    fn other(&self, it: &mut Items, p: &Provider, o: &Opts, mut y: f32, now: f64) -> f32 {
        let (l, t) = (&o.pop, tr(self.es));
        let who = p.account.as_deref().filter(|_| o.account).unwrap_or(&p.name);
        let ms = p.meters.iter().filter(|m| m.percent.is_some());
        let ms: Vec<&Meter> = match l.sel {
            Sel::First => ms.take(1).collect(),
            Sel::Second if ms.clone().count() > 1 => ms.skip(1).take(1).collect(),
            _ => ms.take(2).collect(),
        };
        let used = |m: &Meter| m.percent.unwrap_or_default();
        let code = |m: &&Meter| l.code_p(used(m), &p.source, pace(m, used(m), now, l.crit, self.es).map(|p| p.state));
        let warn = [RED, AMBER].into_iter().find(|c| l.tint == Tint::Threshold && ms.iter().any(|m| code(m) == *c));
        let said = if let Some(e) = p.error {
            fail_text(&p.source, e, self.es)
        } else if self.data.is_none() {
            t("Loading…", "Cargando…").into()
        } else if ms.is_empty() {
            t("No data yet", "Aún no hay datos").into()
        } else {
            let each: Vec<String> = ms.iter().map(|m| format!("{} {}", label_of(m, self.es), pct_text(l.shown(used(m), &p.source)))).collect();
            format!("{} {}", each.join(" · "), if l.rem(&p.source) { t("left", "restante") } else { t("used", "usado") })
        };
        let going = self.using.as_ref() == Some(&p.source);
        let button = if going { t("Switching…", "Cambiando…") } else { t("Use", "Usar") };
        let room = text_w(button, 12.0, 600) + 22.0;
        // One at a time.
        let at = self.all.iter().position(|s| *s == p.source).filter(|_| self.data.is_some() && self.using.is_none());
        it.put(12, y, OTHER, who, button, room, at.map_or(-1.0, |i| i as f32));
        it.put(13, y, OTHER, &said, &who.chars().take(1).collect::<String>().to_uppercase(), room, warn.unwrap_or(-2.0));
        y += OTHER + 2.0;
        if let Some((_, r, _)) = self.said.as_ref().filter(|s| s.0 == p.source && s.2.elapsed() < SAID_FOR) {
            let s = used_text(&p.source, r, self.es);
            let h = note_h(&s, o.width);
            it.put(2, y, h, &s, "", 0.0, 0.0);
            y += h + 6.0;
        }
        y
    }

    /// "hace 3 min" / "3 min ago" for the source's last answer with data ("" if it never had any).
    fn ago(&self, source: &str, now: f64) -> String {
        let Some((_, at)) = self.at.iter().find(|(s, _)| s == source) else { return String::new() };
        let d = (now - at).max(0.0);
        if d < 60_000.0 {
            return tr(self.es)("just now", "ahora").into();
        }
        let u = until_text(now + d, now);
        if self.es { format!("hace {u}") } else { format!("{u} ago") }
    }
}

/// A meter with a percentage, as the popover says it: its name; the percentage and what it is (left,
/// used); how full it's drawn, its colour, and where an even spend would be by now; how it's going,
/// in words, and their colour; when it renews, and the same without the words.
struct Gauge {
    label: String,
    pct: String,
    word: &'static str,
    shown: f32,
    code: f32,
    expected: Option<f32>,
    verdict: Option<String>,
    tone: f32,
    reset: Option<(String, String)>,
}

/// Where a meter stands against the time elapsed in its period.
#[derive(Debug, PartialEq)]
struct Pace {
    /// Usage (0-100) an even spend would have reached by now: where the mark goes.
    expected: f64,
    /// 0 fine, 1 runs out before the reset, 2 at / near the limit.
    state: u8,
    /// How it's going, in words.
    text: String,
}

/// Length of a meter's period in ms, by its id; None for spend / unknown ones.
fn period_ms(m: &Meter) -> Option<f64> {
    const H: f64 = 3_600_000.0;
    match m.id.as_str() {
        id if id.starts_with("five_hour") || id == "tokens_5h" => Some(5.0 * H),
        "four_hour" => Some(4.0 * H),
        id if id.starts_with("seven_day") || id.contains("fable") || id == "tokens_7d" => Some(168.0 * H),
        // Codex: the label says the window ("5h", "Weekly", "90min").
        "primary" | "secondary" => match m.label.as_str() {
            "Weekly" => Some(168.0 * H),
            l => l.strip_suffix('h').and_then(|v| v.parse::<f64>().ok()).map(|v| v * H).or_else(|| l.strip_suffix("min").and_then(|v| v.parse::<f64>().ok()).map(|v| v * 60_000.0)),
        },
        id if id.starts_with("day") => Some(24.0 * H),
        // Whatever its days: the mark moves by a day at most.
        id if id.starts_with("month") => Some(730.0 * H),
        _ => None,
    }
}

/// `used` (0-100) at `now` against the period that ends at `m.resets`.
fn pace(m: &Meter, used: f64, now: f64, crit: f64, es: bool) -> Option<Pace> {
    let per = period_ms(m).filter(|p| *p > 0.0)?;
    let left = (m.resets? - now).clamp(0.0, per);
    let el = per - left;
    let expected = el / per * 100.0;
    let t = tr(es);
    if used >= 99.5 {
        return Some(Pace { expected, state: 2, text: t("Limit reached", "Límite alcanzado").into() });
    }
    let close = t("Cutting it close", "Vas justo");
    let fine = Pace { expected, state: 0, text: if used >= crit { close } else if expected - used >= 15.0 { t("Plenty left", "Vas sobrado") } else { t("On track", "Vas bien") }.into() };
    // Under 3 % of the period the rate is noise.
    if used <= 0.0 || el < per * 0.03 && used < 10.0 {
        return Some(fine);
    }
    let full = el * (100.0 - used) / used;
    Some(if full < left {
        let state = if used >= crit || full < 30.0 * 60_000.0 { 2 } else { 1 };
        // Just before the reset is as good as with it.
        let text = if state == 1 && full > left * 0.9 { close.into() } else { format!("{} ~{}", t("Runs out in", "Se agota en"), approx(full)) };
        Pace { expected, state, text }
    } else {
        fine
    })
}

/// Rough duration: "1 d", "2 h", "40 min".
fn approx(ms: f64) -> String {
    let m = (ms / 60000.0).round().max(1.0) as i64;
    match m {
        1440.. => format!("{} d", (m + 720) / 1440),
        60.. => format!("{} h", (m + 30) / 60),
        _ => format!("{m} min"),
    }
}

/// Width of one bar of the "bars" card (ai.slint draws the same).
fn bar_w(icon: f32) -> f32 {
    (icon * 1.1).round()
}

/// The provider's colour for its meters, packed as 0xRRGGBB; -1 (the accent) if it's gone.
fn brand(id: &str) -> f32 {
    source(id).map_or(-1.0, |s| s.color as f32)
}

/// "14:30" for today, "Mon 14:30" for another day (`off`: local - UTC in ms).
fn clock_text(at: f64, now: f64, off: f64, es: bool) -> String {
    const DAY: f64 = 86_400_000.0;
    let (a, n) = (at + off, now + off);
    let (da, dn) = ((a / DAY).floor() as i64, (n / DAY).floor() as i64);
    let m = (a.rem_euclid(DAY) / 60000.0) as i64;
    let hm = format!("{:02}:{:02}", m / 60, m % 60);
    if da == dn {
        return hm;
    }
    let days = if es { ["dom", "lun", "mar", "mié", "jue", "vie", "sáb"] } else { ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"] };
    // 1970-01-01 was a Thursday.
    format!("{} {hm}", days[(da + 4).rem_euclid(7) as usize])
}

/// The tallest one column gets, content px: more than other panels (cols::MAX_H), so three
/// providers don't leave half of a second column empty. It still fits Z LAG Dock's smallest work areas.
const TALL: f32 = 560.0;

/// The height of another account's line.
const OTHER: f32 = 40.0;

/// Numbers per popover item.
const ITEM: usize = 6;

/// Popover items, 6 numbers each: [kind, x, y, h, a, b], and 2 texts. A column wide.
///   kinds: 0 divider, 1 logo (the 2nd text, in ink a) + name, 2 error or note, 3 muted line (the
///          2nd text at its right, in a px: b -1 a mark, else a link, `action("use", b)`),
///          4 label + how it's going (b: its colour; -2: an amount instead, in the text's),
///          5 bar (a shown %, b colour), 6 reset line, 7 the bar's mark (a shown %), 8 the
///          percentage + "left" / "used" (a: its x; b: the number's colour, -2 the text's),
///          10 header right: text = "updated", a = refresh button (0 idle, 1 hover, 2 busy), 12 another account + its button (a: the
///          button's px; b: `action("use", b)`, -1 not now), 13 over it: what's used of it (b its
///          colour, -2 the text's) + its initial, 14 ring `h` px across (a shown %, b colour) with the
///          percentage + "left" / "used" in it, 15 its mark (a shown %), 16 a text under it, centred
///          in a px (b its colour, -2 a name, -4 dimmed)
#[derive(Default)]
struct Items {
    n: Vec<f32>,
    s: Vec<String>,
}

impl Items {
    fn put(&mut self, kind: u8, y: f32, h: f32, a: &str, b: &str, na: f32, nb: f32) {
        self.n.extend([kind as f32, 0.0, y, h, na, nb]);
        self.s.extend([a.to_owned(), b.to_owned()]);
    }

    /// Move the last `count` items.
    fn shift(&mut self, count: usize, x: f32, y: f32) {
        let from = self.n.len() - count * ITEM;
        for i in self.n[from..].chunks_exact_mut(ITEM) {
            i[1] += x;
            i[2] += y;
        }
    }
}

/// The name on the bar and in the panel.
fn name_of(id: &str) -> String {
    source(id).map_or("?".into(), |s| named(s.name, id))
}

/// The name in Settings, where Claude's two ways are told apart.
pub(crate) fn long_name(id: &str, es: bool) -> String {
    match (id, source(id)) {
        ("claude_local", _) => tr(es)("Claude (local estimate)", "Claude (estimación local)").into(),
        (_, Some(s)) => named(s.name, id),
        _ => id.into(),
    }
}

/// A provider's logo (an SVG path, 24 × 24, even-odd) and its ink: -1 the text's colour, -3
/// Antigravity's (Google's colours across its arch), else 0xRRGGBB.
pub(crate) fn logo_of(id: &str) -> (&'static str, f32) {
    match source(id) {
        Some(s) if s.id == "antigravity" => (s.logo, -3.0),
        Some(s) => (s.logo, if s.colored { s.color as f32 } else { -1.0 }),
        None => ("", 0.0),
    }
}

/// Why provider `id` has no numbers, and what to do about it.
pub(crate) fn fail_text(id: &str, f: Fail, es: bool) -> String {
    let t = tr(es);
    let Some(s) = source(id) else { return t("This provider is no longer available", "Este proveedor ya no está disponible").into() };
    let (app, n) = match (f, &s.auth) {
        (Fail::Http(c), _) => ("", c),
        (_, Auth::App(a)) => (*a, 0),
        (_, Auth::Cli(c)) => (c.app, 0),
        _ => ("", 0),
    };
    let text = match (f, &s.auth) {
        (Fail::SignedOut, Auth::App(_)) => t("Not signed in: sign in with {app}", "Sin sesión: iníciala en {app}"),
        (Fail::SignedOut, _) => t("Not signed in: sign in from the widget's settings", "Sin sesión: iníciala desde la configuración del widget"),
        (Fail::Expired, Auth::App(_)) => t("Sign-in expired: open {app} to renew it", "Sesión caducada: abre {app} para renovarla"),
        // Its app only renews its own.
        (Fail::Expired, Auth::Cli(_)) if !own(id) => t("Sign-in expired: open {app} or sign in again", "Sesión caducada: abre {app} o vuelve a iniciarla"),
        (Fail::Expired, _) => t("Sign-in expired: sign in again", "Sesión caducada: vuelve a iniciarla"),
        (Fail::NoKey, _) => t("Its key is missing: add it in the widget's settings", "Falta su clave: añádela en la configuración del widget"),
        (Fail::Rejected, _) => t("{name} doesn't accept this key", "{name} no acepta esta clave"),
        (Fail::Http(429), _) => t("{name} asks to wait: trying again in a few minutes", "{name} pide esperar: se reintenta en unos minutos"),
        (Fail::Http(_), _) => t("{name} answered with error {n}", "{name} respondió con el error {n}"),
        (Fail::Offline, _) => t("Couldn't reach {name}", "Sin conexión con {name}"),
        (Fail::Unexpected, _) => t("{name}'s answer has changed: look for a Z LAG Dock update", "La respuesta de {name} ha cambiado: busca una actualización de Z LAG Dock"),
        (Fail::Empty, _) => t("This account has no limits or spend to show", "Esta cuenta no tiene límites ni gasto que mostrar"),
    };
    text.replace("{app}", app).replace("{name}", s.name).replace("{n}", &n.to_string())
}

/// How putting an account in use went (`switch`).
pub(crate) type Switched = Result<Option<&'static str>, Stuck>;

/// An account's part in what its app uses, when it has several.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Role {
    InUse,
    /// Another, that could be.
    Usable,
}

/// Account `id`'s, of the ones `listed`; `fail`: why it has no numbers. None: it's signed out, or
/// there's nothing to choose.
pub(crate) fn role(id: &str, fail: Option<Fail>, listed: &[impl AsRef<str>]) -> Option<Role> {
    if !switches(id) || fail == Some(Fail::SignedOut) {
        return None;
    }
    if own(id) {
        // Z LAG Dock couldn't renew it: the app couldn't either.
        return (fail != Some(Fail::Expired)).then_some(Role::Usable);
    }
    let more = |s: &str| s.strip_prefix(id).is_some_and(|n| n.starts_with('#'));
    listed.iter().any(|s| more(s.as_ref())).then_some(Role::InUse)
}

/// Which of the `listed` says how putting `id` in use went: done, the one in use, where it is now.
pub(crate) fn told_at<'a>(id: &'a str, r: &Switched, listed: &[impl AsRef<str>]) -> &'a str {
    let first = id.split('#').next().unwrap_or(id);
    if r.is_ok() && listed.iter().any(|s| s.as_ref() == first) { first } else { id }
}

/// What's said of it, under that account.
pub(crate) fn used_text(id: &str, r: &Switched, es: bool) -> String {
    let t = tr(es);
    let app = source(id).map_or("", |s| if let Auth::Cli(c) = &s.auth { c.app } else { s.name });
    match r {
        Ok(None) => t("Restart the apps you already have open (terminal, VS Code) so they use this account", "Reinicia las apps que ya tengas abiertas (terminal, VS Code) para que usen esta cuenta").into(),
        Ok(Some(var)) => t("{app} still won't use this account: the environment variable {var} is set in Windows and comes first. Remove it", "{app} seguirá sin usar esta cuenta: la variable de entorno {var} está definida en Windows y tiene prioridad. Quítala").replace("{var}", var),
        Err(Stuck::Expired) => return fail_text(id, Fail::Expired, es),
        Err(Stuck::Keyring) => t("{app} keeps its sign-in in Windows Credential Manager: switch account in {app}", "{app} guarda su sesión en el Administrador de credenciales de Windows: cambia de cuenta en {app}").into(),
        Err(Stuck::Failed) => t("Couldn't switch account: {app} keeps the one it had. Try again", "No se pudo cambiar de cuenta: {app} sigue con la que tenía. Inténtalo de nuevo").into(),
    }
    .replace("{app}", app)
}

fn label_of(m: &Meter, es: bool) -> String {
    // A model's own weekly limit ("Weekly Fable" from the source).
    if m.id.starts_with("seven_day_")
        && let Some(name) = m.label.strip_prefix("Weekly ")
    {
        return if es { format!("Semana ({name})") } else { format!("Week ({name})") };
    }
    // A group of models' own 5 hours (Antigravity's "5h Gemini").
    if m.id.starts_with("five_hour_")
        && let Some(name) = m.label.strip_prefix("5h ")
    {
        return if es { format!("5 horas ({name})") } else { format!("5 hours ({name})") };
    }
    let (en, sp) = match m.id.as_str() {
        "five_hour" => ("5 hours", "5 horas"),
        "seven_day" => ("Week", "Semana"),
        "seven_day_opus" => ("Week (Opus)", "Semana (Opus)"),
        "seven_day_sonnet" => ("Week (Sonnet)", "Semana (Sonnet)"),
        id if id.contains("fable") => ("Week (Fable)", "Semana (Fable)"),
        // Codex: named by its window ("5h", "Weekly", "90min").
        "primary" | "secondary" => match m.label.as_str() {
            "Weekly" => ("Week", "Semana"),
            "5h" => ("5 hours", "5 horas"),
            "Limit" if m.id == "primary" => ("Short window", "Ventana corta"),
            "Limit" => ("Long window", "Ventana larga"),
            l => return l.replace("min", " min").replace('h', " h"),
        },
        "tokens_5h" => ("Tokens, 5 hours", "Tokens, 5 horas"),
        "tokens_7d" => ("Tokens, week", "Tokens, semana"),
        "cost_month" => ("This month", "Este mes"),
        "cursor_plan" => ("Plan", "Plan"),
        "cursor_auto" => ("Auto", "Auto"),
        "cursor_api" => ("API", "API"),
        "four_hour" => ("4 hours", "4 horas"),
        "day" => ("Day", "Día"),
        "month" => ("Month", "Mes"),
        "balance" => ("Balance", "Saldo"),
        "credits" | "month_credits" => ("Credits", "Créditos"),
        "points" => ("Points", "Puntos"),
        "cost_total" => ("Spent", "Gastado"),
        "key_limit" => ("Key limit", "Límite de la clave"),
        "search" => ("Searches", "Búsquedas"),
        "month_tools" => ("Web tools", "Herramientas web"),
        "month_premium" => ("Premium requests", "Solicitudes premium"),
        "month_completions" => ("Completions", "Autocompletado"),
        "month_messages" => ("Messages", "Mensajes"),
        "month_flow" => ("Flow actions", "Acciones de Flow"),
        "month_edits" => ("Edit predictions", "Predicciones de edición"),
        "month_agent" => ("Agent", "Agente"),
        "month_energy" => ("Energy", "Energía"),
        "month_included" => ("Included credits", "Créditos incluidos"),
        "month_characters" => ("Characters", "Caracteres"),
        _ => return m.label.clone(),
    };
    (if es { sp } else { crate::lang::en(en) }).into()
}

fn pct_text(v: f64) -> String {
    format!("{}%", v.round() as i64)
}

/// The time left: "2 d 3 h", "2 h 05 min", "7 min".
fn until_text(at: f64, now: f64) -> String {
    let m = ((at - now) / 60000.0).round().max(0.0) as i64;
    match m {
        1440.. => format!("{} d {} h", m / 1440, m % 1440 / 60),
        60.. => format!("{} h {:02} min", m / 60, m % 60),
        _ => format!("{m} min"),
    }
}

/// One decimal at most, trailing zero dropped, decimal comma in Spanish.
fn dec(v: f64, es: bool) -> String {
    let r = (v * 10.0).round() / 10.0;
    let s = if r.fract() == 0.0 { format!("{}", r as i64) } else { format!("{r:.1}") };
    if es { s.replace('.', ",") } else { s }
}

/// Intl `notation: "compact"` (en: 1.2K 3M; es: 1,2 mil, 3 M).
fn compact(v: f64, es: bool) -> String {
    let (d, en, sp) = match v.abs() {
        a if a >= 1e12 => (1e12, "T", " B"),
        a if a >= 1e9 => (1e9, "B", " mil M"),
        a if a >= 1e6 => (1e6, "M", " M"),
        a if a >= 1e3 => (1e3, "K", " mil"),
        _ => (1.0, "", ""),
    };
    format!("{}{}", dec(v / d, es), if es { sp } else { crate::lang::en(en) })
}

/// USD like Intl: $1,234.56 / 1234,56 US$ (es groups from 5 digits).
fn usd(v: f64, es: bool) -> String {
    let cents = (v.abs() * 100.0).round() as u64;
    let (int, frac) = (cents / 100, cents % 100);
    let digits = int.to_string();
    let (sep, dsep) = if es { ('.', ',') } else { (',', '.') };
    let mut g = String::new();
    if !es || digits.len() > 4 {
        for (i, c) in digits.chars().enumerate() {
            if i > 0 && (digits.len() - i) % 3 == 0 {
                g.push(sep);
            }
            g.push(c);
        }
    } else {
        g = digits;
    }
    let sign = if v < 0.0 { "-" } else { "" };
    if es { format!("{sign}{g}{dsep}{frac:02} US$") } else { format!("{sign}${g}{dsep}{frac:02}") }
}

fn amount(m: &Meter, es: bool) -> String {
    let Some(v) = m.value else { return "—".into() }; // it has a limit and doesn't say how it is
    match m.unit {
        Some("usd") => usd(v, es),
        Some("cny") => format!("¥{}", dec(v, es)),
        Some("tokens") => format!("{} tokens", compact(v, es)),
        _ => compact(v, es),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opts_old_keys_and_defaults() {
        let d = parse(&serde_json::json!({}));
        assert_eq!((d.sources.len(), d.format, d.card.sel, d.pop.sel, d.rings, d.card.reset, d.pop.remaining, d.width), (2, Format::Rings, Sel::All, Sel::All, false, true, true, 320.0));
        assert_eq!(parse(&serde_json::json!({"meters": "main"})).card.sel, Sel::All);
        // The popover is the card's only in its levels; wrong types keep the default.
        let o = parse(&serde_json::json!({"emphasis": "remaining", "showNames": false, "hide": ["cursor"], "meters": "second", "warnAt": 50, "hover": {"emphasis": "used", "meters": "first", "style": "rings", "hide": ["codex_local"], "account": "x", "width": 9999}}));
        assert_eq!((o.card.remaining, o.pop.remaining, o.card.sel, o.pop.sel, o.rings, o.account), (true, false, Sel::Second, Sel::First, true, true));
        assert_eq!((o.card.hide, o.pop.hide, o.pop.warn, o.card.names, o.pop.names, o.width), (vec!["cursor".to_string()], vec!["codex_local".to_string()], 50.0, false, true, 420.0));
        assert_eq!(d.card.code(70.0, "x"), 0xf5b301 as f32);
        // Per provider: flip shows that one the other way round.
        let o = parse(&serde_json::json!({"emphasis": "remaining", "flip": ["codex_local"]}));
        assert_eq!((o.card.shown(30.0, "claude_cli"), o.card.shown(30.0, "codex_local"), o.pop.shown(30.0, "codex_local")), (70.0, 30.0, 70.0));
        // Warn above crit: crit follows; formats and sources.
        let o = parse(&serde_json::json!({"warnAt": 90, "format": "minimal", "sources": ["a", 1, "b"]}));
        assert_eq!((o.card.crit, o.pop.crit, o.format, o.sources), (90.0, 90.0, Format::Minimal, vec!["a".to_string(), "b".to_string()]));
        assert_eq!(parse(&serde_json::json!({"format": "x"})).format, Format::Rings);
        assert!(parse(&serde_json::json!({"resetStyle": "absolute"})).card.abs);
        assert_eq!(clock_text(90_000_000.0, 0.0, 0.0, false), "Fri 01:00");
        assert_eq!(clock_text(3_600_000.0, 0.0, 3_600_000.0, false), "02:00");
    }

    #[test]
    fn schema_defaults() {
        let o = OPTS.read(&serde_json::json!({}));
        assert_eq!((o.str("format"), o.pick("format"), o.pick("meters"), o.pick("color")), ("rings", 0, 0, 0));
        assert_eq!(o.strings("sources"), ["claude_cli", "codex_local"]);
        assert!(o.list("hide").is_empty() && o.flag("showLogo") && o.flag("showNames") && o.flag("showPct") && o.flag("showReset"));
        assert_eq!((o.str("emphasis"), o.str("resetStyle"), o.num("warnAt"), o.num("critAt")), ("used", "relative", 60.0, 85.0));
        let h = o.obj("hover");
        assert!(o.list("flip").is_empty() && h.list("hide").is_empty() && h.flag("account"));
        assert_eq!((h.num("width"), h.pick("meters"), h.str("color"), h.str("style"), h.str("emphasis")), (320.0, 0, "threshold", "bars", "remaining"));
    }

    #[test]
    fn pace_marks_and_wording() {
        let m = |id: &str| Meter { id: id.into(), label: String::new(), percent: Some(0.0), value: None, unit: None, resets: Some(3.0 * 3_600_000.0) };
        let (h, five) = (3_600_000.0, m("five_hour"));
        // 2 h of 5 elapsed: expected 40 %. 31 % used: full in 4.45 h > 3 h left: fine.
        let p = pace(&five, 31.0, 0.0, 85.0, true).unwrap();
        assert_eq!((p.expected.round(), p.state, p.text.as_str()), (40.0, 0, "Vas bien"));
        // Well under it; nearly all used, but it lasts; over it by a hair.
        let said = |used: f64, left: f64| pace(&Meter { resets: Some(left * h), ..m("five_hour") }, used, 0.0, 85.0, true).map(|p| (p.state, p.text));
        assert_eq!([said(10.0, 3.0), said(86.0, 0.2), said(42.0, 3.0), said(1.0, 5.0)], [(0, "Vas sobrado"), (0, "Vas justo"), (1, "Vas justo"), (0, "Vas bien")].map(|(s, t)| Some((s, t.to_string()))));
        // 70 % in 2 h: full in 51 min < 3 h left: high pace; 90 % is near the limit.
        let p = pace(&five, 70.0, 0.0, 85.0, false).unwrap();
        assert_eq!((p.state, p.text.as_str()), (1, "Runs out in ~51 min"));
        // Colour by pace, not by warnAt (60): 70 % on track stays the accent.
        let l = parse(&serde_json::json!({})).pop;
        assert_eq!((l.code_p(70.0, "x", Some(0)), l.code_p(70.0, "x", Some(1)), l.code_p(90.0, "x", Some(0)), l.code_p(70.0, "x", None)), (-1.0, AMBER, RED, AMBER));
        // Codex windows by their length.
        let cx = |id: &str, label: &str| label_of(&Meter { label: label.into(), ..m(id) }, true);
        assert_eq!((cx("primary", "5h"), cx("secondary", "Weekly"), cx("primary", "90min"), cx("secondary", "Limit")), ("5 horas".into(), "Semana".into(), "90 min".into(), "Ventana larga".into()));
        assert_eq!((cx("five_hour_gemini", "5h Gemini"), cx("seven_day_claude/gpt", "Weekly Claude/GPT"), period_ms(&m("five_hour_gemini"))), ("5 horas (Gemini)".into(), "Semana (Claude/GPT)".into(), Some(5.0 * h)));
        assert_eq!(pace(&five, 90.0, 0.0, 85.0, false).unwrap().state, 2);
        assert_eq!(pace(&five, 100.0, 0.0, 85.0, true).unwrap().text, "Límite alcanzado");
        // A month, whatever it counts.
        assert_eq!((period_ms(&m("month")), period_ms(&m("month_credits")), period_ms(&m("balance"))), (Some(730.0 * h), Some(730.0 * h), None));
        // No period (spend) or no reset: nothing.
        assert!(pace(&m("cost_month"), 10.0, 0.0, 85.0, true).is_none());
        assert_eq!((period_ms(&m("seven_day_sonnet")), approx(26.0 * h), approx(2.0 * h)), (Some(168.0 * h), "1 d".into(), "2 h".into()));
    }

    /// Every provider has a sample, and every failure something to say.
    #[test]
    fn every_provider_is_drawn() {
        for s in zlagdock_core::sources::ai::SOURCES {
            assert!(!sample(s.id, 0.0).meters.is_empty() && !logo_of(s.id).0.is_empty(), "{}", s.id);
            for f in [Fail::SignedOut, Fail::Expired, Fail::NoKey, Fail::Rejected, Fail::Http(500), Fail::Offline, Fail::Unexpected, Fail::Empty] {
                let said = fail_text(s.id, f, true);
                assert!(!said.contains(['{', '}']), "{said}");
            }
        }
        assert_eq!(fail_text("cursor", Fail::Expired, true), "Sesión caducada: abre Cursor para renovarla");
        assert_eq!((name_of("gone").as_str(), logo_of("gone").0, brand("gone")), ("?", "", -1.0));
        // Another account of it.
        assert_eq!((name_of("codex_local#2").as_str(), logo_of("codex_local#2"), sample("codex_local#2", 0.0).meters.len()), ("Codex 2", logo_of("codex_local"), 2));
        assert_eq!(fail_text("claude_cli#2", Fail::Expired, true), "Sesión caducada: vuelve a iniciarla");
    }

    /// The panel marks the account in use; the others have the click, which says which one it's for.
    #[test]
    fn the_panel_offers_the_other_accounts() {
        use slint::Model;
        crate::settings_app::headless::in_memory();
        let inst = WidgetInstance { id: "ai-1".into(), kind: "ai".into(), place: zlagdock_core::settings::Place::Bubble, group: None, opts: serde_json::json!({ "sources": ["codex_local", "claude_cli", "claude_cli#2"] }) };
        let mut w = Ai { demo: Some(now_ms()), ..Ai::default() };
        w.configure(&inst, &zlagdock_core::settings::Settings { lang: "es".into(), ..zlagdock_core::settings::parse(None) });
        let lines = |w: &Ai| {
            let d = w.pop(&Default::default()).unwrap().d;
            let (n, s): (Vec<f32>, Vec<String>) = (d.n.iter().collect(), d.s.iter().map(|s| s.to_string()).collect());
            n[2..].chunks(ITEM).zip(s.chunks(2)).filter(|(n, _)| [1.0, 2.0, 3.0, 12.0, 13.0].contains(&n[0])).map(|(n, s)| (s[0].clone(), if n[0] == 1.0 { String::new() } else { s[1].clone() }, n[5])).collect::<Vec<_>>()
        };
        let is = |l: &(String, String, f32), a: &str, b: &str| assert_eq!((l.0.as_str(), l.1.as_str()), (a, b));
        // Codex; Claude, once, and its other account under it.
        let l = lines(&w);
        assert_eq!(l.len(), 7, "{l:?}");
        is(&l[3], "jane@example.com", "En uso");
        is(&l[4], "Cambiar de cuenta", "");
        is(&l[5], "jane2@example.com", "Usar");
        is(&l[6], "5 horas 79% · Semana 68% restante", "J");
        assert_eq!(l[5].2, 2.0);
        assert!(!w.pop_action("use", 2.0), "a preview switches nothing");
        w.said = Some(("claude_cli".into(), Ok(None), Instant::now()));
        assert!(lines(&w)[4].0.contains("Reinicia"));
        // One being switched: no other click meanwhile.
        w.using = Some("claude_cli#2".into());
        assert_eq!((lines(&w)[6].1.as_str(), lines(&w)[6].2), ("Cambiando…", -1.0));
        // The one in use isn't in the panel: the other is shown whole, with its click.
        w.using = None;
        w.o.as_mut().unwrap().pop.hide = vec!["claude_cli".into()];
        let l = lines(&w);
        is(l.last().unwrap(), "jane2@example.com", "Usar esta cuenta");
    }

    /// The whole line of another account is the click, not only its button.
    #[test]
    fn a_click_on_another_account_uses_it() {
        use slint::platform::{PointerEventButton, WindowEvent};
        use slint::{ComponentHandle, LogicalPosition, Model, PhysicalSize};
        crate::settings_app::headless::in_memory();
        let inst = WidgetInstance { id: "ai-1".into(), kind: "ai".into(), place: zlagdock_core::settings::Place::Bubble, group: None, opts: serde_json::json!({ "sources": ["claude_cli", "claude_cli#2", "claude_cli#3", "codex_local", "codex_local#2"] }) };
        let mut w = demo(&inst);
        w.configure(&inst, &zlagdock_core::settings::Settings { lang: "es".into(), ..zlagdock_core::settings::parse(None) });
        let pv = w.pop(&Default::default()).unwrap();
        let n: Vec<f32> = pv.d.n.iter().collect();
        let (ui, win) = crate::platform::create(|| crate::ui::WidgetPop::new().unwrap());
        ui.set_d(WData { kind: "ai".into(), ..pv.d });
        win.set_size(PhysicalSize::new(pv.w as u32 + 14, pv.h as u32 + 12));
        ui.show().unwrap();
        let used = std::rc::Rc::new(std::cell::RefCell::new(vec![]));
        let to = used.clone();
        ui.on_action(move |id, v| to.borrow_mut().push((id.to_string(), v)));
        for i in n[2..].chunks(ITEM).filter(|i| i[0] == 12.0) {
            let position = LogicalPosition::new(i[1] + 7.0 + 60.0, i[2] + 6.0 + OTHER / 2.0);
            win.dispatch_event(WindowEvent::PointerMoved { position });
            win.dispatch_event(WindowEvent::PointerPressed { position, button: PointerEventButton::Left });
            win.dispatch_event(WindowEvent::PointerReleased { position, button: PointerEventButton::Left });
        }
        assert_eq!(*used.borrow(), [1.0, 2.0, 4.0].map(|v| ("use".to_string(), v)));
    }

    #[test]
    fn columns_fill_evenly() {
        crate::settings_app::headless::in_memory();
        let tall = |sources: &[&str]| {
            let inst = WidgetInstance { id: "ai-1".into(), kind: "ai".into(), place: zlagdock_core::settings::Place::Bubble, group: None, opts: serde_json::json!({ "sources": sources }) };
            let mut w = demo(&inst);
            w.configure(&inst, &zlagdock_core::settings::parse(None));
            w.pop(&Default::default()).unwrap().h
        };
        // The third goes under the first, not under the taller second.
        let four = tall(&["codex_local", "claude_cli", "cursor", "openai_admin"]);
        assert!(four < tall(&["claude_cli", "codex_local"]), "{four}");
    }

    #[test]
    fn items_move_together() {
        let mut it = Items::default();
        it.put(0, 1.0, 1.0, "", "", 0.0, 0.0);
        it.put(4, 5.0, 20.0, "a", "b", 7.0, 8.0);
        it.shift(1, 100.0, 10.0);
        assert_eq!(it.n, [0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 4.0, 100.0, 15.0, 20.0, 7.0, 8.0]);
    }

    #[test]
    fn formats() {
        assert_eq!((until_text(90.0 * 60000.0, 0.0), until_text(0.0, 5000.0), until_text(3000.0 * 60000.0, 0.0)), ("1 h 30 min".into(), "0 min".into(), "2 d 2 h".into()));
        assert_eq!((compact(1234.0, false), compact(2_000_000.0, false), compact(1500.0, true), compact(12.0, true)), ("1.2K".into(), "2M".into(), "1,5 mil".into(), "12".into()));
        assert_eq!((usd(1234.5, false), usd(1234.5, true), usd(12345.678, true), usd(0.0, false)), ("$1,234.50".into(), "1234,50 US$".into(), "12.345,68 US$".into(), "$0.00".into()));
        assert_eq!(pct_text(41.6), "42%");
    }
}
