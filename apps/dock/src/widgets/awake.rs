//! Keep awake ("No suspender el PC", options/awake.json): not a widget of its own but the tray's
//! cup (widgets/mod.rs `HOSTED`; its options are `traySystem.awake.opts`), here so it has a panel
//! and can be taken out onto the bar like the other system icons. It turns the session's
//! keep-awake request on and off (crate::awake, the same one the bar's menu and the battery icon's
//! click do), as PowerToys Awake's tray menu and Amphetamine do.
//! - The icon, in the tray or taken out, is the tray's drawing (sysicons.rs `awake_icon`); beside
//!   it while it ends by itself, the time left or the end time ([`beside`]). Its click turns it
//!   off, or on for the time its options say ([`click_for`]).
//! - The panel, each part hideable (`hover`): the state with a switch (on: until it's turned off),
//!   quick durations (30 min, 1 h, 2 h, 4 h, indefinitely; the one running is lit and
//!   turns it off), "until" a time of day (‹ › move it by half hours), whether the screen is kept on
//!   too, and the link to Windows' power settings in the footer.
//!
//! The panel's changes show no on-screen indicator (`awake::quietly`): it already shows them. Its
//! view is ui/widgets/awake.slint (`AwakePop`).
//! It follows changes made anywhere, the minutes left too, through `awake::version`, folded into
//! `next_wake` as due at once (no event, no poll).
use super::cols::{foot, high, wide};
use super::schema::Schema;
use super::{PopView, Room, WIn, Widget, data};
use crate::awake::{self as keep, DURATIONS, Mode};
use crate::lang::{is_es, tr};
use crate::ui::WData;
use zlagdock_core::settings::{Settings, WidgetInstance};
use zlagdock_core::shell::sysicons;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

/// This type's options (Settings' editors check against the same file).
static OPTS: LazyLock<Schema> = LazyLock::new(|| Schema::parse(include_str!("options/awake.json")));

/// This type's icon (SVG path commands, 24×24): its menu, Settings' gallery and the editors. The
/// cup the tray and the menu show (popups/osd.rs `CUP`).
pub const ICON: &str = "M4.5 9h12v5a5 5 0 0 1-5 5h-2a5 5 0 0 1-5-5z M16.5 10.5h1.5a2.5 2.5 0 0 1 0 5h-1.5 M8 3.5v2.5 M11 3.5v2.5 M14 3.5v2.5";

/// This type's options.json (Settings' Tray page fills an icon's options in with it).
pub(crate) fn schema() -> &'static Schema {
    &OPTS
}

/// Windows' power settings (screen and sleep), the footer's link.
const SETTINGS: &str = "ms-settings:powersleep";

/// Panel layout, logical px (the Bluetooth panel's sizes).
const POP_W: f32 = 252.0;
const HEAD_H: f32 = 40.0;
const BTN_H: f32 = 32.0;
const BTN_GAP: f32 = 6.0;
/// The durations: two rows of buttons.
const DUR_H: f32 = 2.0 * BTN_H + BTN_GAP;
const ROW_H: f32 = 32.0;
const GAP: f32 = 10.0;

/// "Until": a time at most this far ahead (minutes), moved in steps of `STEP`.
const MAX_AHEAD: u32 = 23 * 60 + 30;
const STEP: u32 = 30;

/// Settings' preview: on for an hour, 42 min left, until 15:30; the "until" picked from 14:48.
const DEMO: Now = Now { mode: Mode::For(60), left_min: Some(42), end_min: Some(15 * 60 + 30), screen: true };
const DEMO_CLOCK: u32 = 14 * 60 + 48;

pub fn new(_inst: &WidgetInstance) -> Option<Box<dyn Widget>> {
    Some(Box::new(AwakeW::make(false)))
}

/// Settings' previews (widgets/mod.rs `Sample`): invented state (`DEMO`), nothing read or changed.
pub fn demo(_inst: &WidgetInstance) -> Box<dyn Widget> {
    Box::new(AwakeW::make(true))
}

/// The text beside the cup while it ends by itself.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Time {
    Left,
    End,
    None,
}

/// Options (options/awake.json): the icon's at the top level, the panel's in `hover`.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Opts {
    time: Time,
    /// How long the icon's click turns it on for, minutes (None: until it's turned off).
    click: Option<u32>,
    status: bool,
    durations: bool,
    until: bool,
    screen: bool,
    link: bool,
}

fn parse(opts: &serde_json::Value) -> Opts {
    let o = OPTS.read(opts);
    let h = o.obj("hover");
    let time = match o.pick("time") {
        0 => Time::Left,
        1 => Time::End,
        _ => Time::None,
    };
    let click = match o.pick("click") {
        0 => None,
        i => DURATIONS.get(i - 1).copied(),
    };
    Opts { time, click, status: h.flag("status"), durations: h.flag("durations"), until: h.flag("until"), screen: h.flag("screen"), link: h.flag("link") }
}

/// The text beside the icon now, as options `opts` say (tray.rs `label_of`): "" while it doesn't
/// end by itself.
pub(crate) fn beside(opts: &serde_json::Value, es: bool) -> String {
    match parse(opts).time {
        Time::Left => keep::left().map(keep::span_text).unwrap_or_default(),
        Time::End => keep::end_text(es).unwrap_or_default(),
        Time::None => String::new(),
    }
}

/// How long a click on the icon turns it on for, minutes (None: until it's turned off).
pub(crate) fn click_for(opts: &serde_json::Value) -> Option<u32> {
    parse(opts).click
}

/// The state as shown: how it's on, the minutes left (rounded up) and its end (minutes since
/// midnight, local) while it ends by itself, and the screen kept on.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Now {
    mode: Mode,
    left_min: Option<u64>,
    end_min: Option<u32>,
    screen: bool,
}

struct AwakeW {
    o: Opts,
    es: bool,
    now: Now,
    /// `awake::version` when `now` was read.
    version: u32,
    /// The "until" time being picked (minutes since midnight; None: the default). Forgotten when
    /// the pointer leaves the panel.
    pick: Option<u32>,
    /// Earlier than any frame's `now`: "due at once" (a change made elsewhere).
    born: Instant,
    /// Settings' preview ([`demo`]): its card is the tray's icon.
    demo: bool,
    card: WData,
}

/// Minutes from `now` to `at` (both minutes since midnight), 0..1440.
fn ahead(at: u32, now: u32) -> u32 {
    (at % 1440 + 1440 - now % 1440) % 1440
}

/// The "until" offered first: an hour from now, rounded up to the half hour.
fn default_pick(now: u32) -> u32 {
    (now + 60).div_ceil(STEP) * STEP % 1440
}

/// `pick` if it's still ahead (within `MAX_AHEAD`), else the default.
fn valid_pick(pick: Option<u32>, now: u32) -> u32 {
    pick.filter(|&p| (1..=MAX_AHEAD).contains(&ahead(p, now))).unwrap_or_else(|| default_pick(now))
}

/// `pick` moved to the previous (`later` false) or next half hour, if that's still ahead of `now`
/// and within `MAX_AHEAD`.
fn step(pick: u32, now: u32, later: bool) -> Option<u32> {
    let p = pick % 1440;
    let to = (if later { (p / STEP + 1) * STEP } else { p.div_ceil(STEP) * STEP + 1440 - STEP }) % 1440;
    let (a, b) = (ahead(p, now), ahead(to, now));
    let ok = (1..=MAX_AHEAD).contains(&b) && (if later { b > a } else { b < a });
    ok.then_some(to)
}

/// The panel's sections (state, durations, until, screen, link) top to bottom: each one's y (-1:
/// hidden) and the content's height. None: nothing to show. "Until" sits under the durations as
/// one more row of their buttons.
fn layout(on: [bool; 5]) -> Option<([f32; 5], f32)> {
    let hs = [HEAD_H, DUR_H, BTN_H, ROW_H, super::FOOT_H];
    let mut ys = [-1.0f32; 5];
    let mut y = 0.0f32;
    let mut prev: Option<usize> = None;
    for (i, (&show, &hgt)) in on.iter().zip(&hs).enumerate() {
        if !show {
            continue;
        }
        if let Some(j) = prev {
            y += if j == 1 && i == 2 { BTN_GAP } else { GAP };
        }
        ys[i] = y;
        y += hgt;
        prev = Some(i);
    }
    (y > 0.0).then_some((ys, y))
}

impl AwakeW {
    fn make(demo: bool) -> AwakeW {
        AwakeW {
            o: parse(&serde_json::Value::Null),
            es: false,
            now: if demo { DEMO } else { Now { mode: Mode::Off, left_min: None, end_min: None, screen: true } },
            version: 0,
            pick: None,
            born: Instant::now(),
            demo,
            card: data(0.0, &[], &[]),
        }
    }

    /// Read the shared state (ending it first if its time came). True: what's shown changed.
    fn read(&mut self) -> bool {
        if self.demo {
            return false;
        }
        keep::check();
        self.version = keep::version();
        let left = keep::left();
        let now = Now { mode: keep::mode(), left_min: left.map(|l| l.as_secs().div_ceil(60).max(1)), end_min: keep::end().map(keep::min_of_day), screen: keep::screen() };
        let changed = now != self.now;
        self.now = now;
        changed
    }

    /// Local time now, minutes since midnight (the demo's own).
    fn clock(&self) -> u32 {
        if self.demo { DEMO_CLOCK } else { keep::now_local().0 }
    }

    /// The "until" shown: the running one's end, else the one being picked.
    fn until_pick(&self, now: u32) -> u32 {
        match (self.now.mode, self.now.end_min) {
            (Mode::Until, Some(e)) => e,
            _ => valid_pick(self.pick, now),
        }
    }

    fn left_text(&self) -> Option<String> {
        self.now.left_min.map(|m| keep::span_text(Duration::from_secs(m * 60)))
    }

    fn end_text(&self) -> Option<String> {
        self.now.end_min.map(|m| keep::hm_text(m, self.es))
    }

    /// Something changed it here: read it back.
    fn changed(&mut self) -> bool {
        self.read();
        true
    }
}

impl Widget for AwakeW {
    fn configure(&mut self, inst: &WidgetInstance, s: &Settings) {
        self.o = parse(&inst.opts);
        self.es = is_es(&s.lang);
        if self.demo {
            // As the tray's (`made`, `label_of`): on, with its text.
            let text = match self.o.time {
                Time::Left => self.left_text(),
                Time::End => self.end_text(),
                Time::None => None,
            };
            self.card = crate::tray::sample_card(s, "awake", sysicons::awake_icon(true), (text.unwrap_or_default(), false, (0.0, 0.0)));
        }
        self.read();
    }

    /// No card of its own: the tray draws the icon (Settings' preview: its picture, [`demo`]).
    fn view(&self) -> WData {
        self.card.clone()
    }

    fn next_wake(&self) -> Option<Instant> {
        // Changed elsewhere (the menu, the tray, its timer): at once.
        (!self.demo && keep::version() != self.version).then_some(self.born)
    }

    fn on_wake(&mut self) -> bool {
        self.read()
    }

    fn pop(&self, _room: &Room) -> Option<PopView> {
        let o = self.o;
        let (mut ys, h) = layout([o.status, o.durations, o.until, o.screen, o.link])?;
        ys[4] = foot(ys[4]);
        let w = wide(POP_W);
        let t = tr(self.es);
        let on = self.now.mode != Mode::Off;
        let state = keep::state_line(self.now.mode, self.end_text().as_deref(), self.left_text().as_deref(), self.es);
        let clock = self.clock();
        let pick = self.until_pick(clock);
        let picked = match self.now.mode {
            Mode::For(m) => DURATIONS.iter().position(|&d| d == m).map_or(-1.0, |i| i as f32),
            Mode::Forever => 4.0,
            _ => -1.0,
        };
        let mut s: Vec<String> = vec![
            t("Keep awake", "No suspender el PC").into(),
            state,
            t("Power & battery settings", "Configuración de energía y batería").into(),
        ];
        s.extend(DURATIONS.iter().map(|&m| keep::span_text(Duration::from_secs(u64::from(m) * 60))));
        s.push(t("Indefinitely", "Indefinidamente").into());
        s.push(keep::until_text(&keep::hm_text(pick, self.es), self.es));
        s.push(t("Keep the screen on", "Mantener la pantalla encendida").into());
        let flag = |b: bool| f32::from(u8::from(b));
        let n = [
            ys[0],
            flag(on),
            ys[1],
            picked,
            ys[2],
            flag(self.now.mode == Mode::Until),
            ys[3],
            flag(self.now.screen),
            ys[4],
            flag(step(pick, clock, false).is_some()),
            flag(step(pick, clock, true).is_some()),
        ];
        let refs: Vec<&str> = s.iter().map(String::as_str).collect();
        Some(PopView { d: data(w, &refs, &n), w, h: high(h) })
    }

    fn pop_input(&mut self, ev: WIn) -> bool {
        if let WIn::Leave = ev {
            self.pick = None; // next time, the default again
        }
        false
    }

    fn pop_action(&mut self, id: &str, v: f32) -> bool {
        if self.demo {
            return false;
        }
        // The panel shows the change itself: no on-screen indicator (osd.rs).
        keep::quietly(|| self.act(id, v)) && self.changed()
    }
}

impl AwakeW {
    /// The panel's action `id` (`v`: a duration's index). True: the state may have changed.
    fn act(&mut self, id: &str, v: f32) -> bool {
        let mode = keep::mode();
        match id {
            // The state's switch: on until it's turned off, as the bar's menu does.
            "switch" => keep::toggle(),
            "for" => {
                let Some(&m) = usize::try_from(v.round() as i64).ok().and_then(|i| DURATIONS.get(i)) else { return false };
                if mode == Mode::For(m) { keep::set(false) } else { keep::keep_for(Some(m)) }
            }
            "forever" => {
                if mode == Mode::Forever { keep::set(false) } else { keep::keep_for(None) }
            }
            "until" => {
                if mode == Mode::Until { keep::set(false) } else { keep::keep_until(self.until_pick(self.clock())) }
            }
            "earlier" | "later" => {
                let clock = self.clock();
                let Some(p) = step(self.until_pick(clock), clock, id == "later") else { return false };
                self.pick = Some(p);
                // The running one moves with it.
                if mode == Mode::Until {
                    keep::keep_until(p);
                }
            }
            "screen" => keep::set_screen(!keep::screen()),
            "settings" => {
                zlagdock_core::shell::apps::launch(SETTINGS.into());
                return false;
            }
            _ => return false,
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn options() {
        let o = parse(&serde_json::Value::Null);
        assert_eq!((o.time, o.click), (Time::Left, None));
        assert!(o.status && o.durations && o.until && o.screen && o.link);
        let o = parse(&json!({ "time": "end", "click": "60", "hover": { "until": false } }));
        assert_eq!((o.time, o.click, o.until, o.link), (Time::End, Some(60), false, true));
        assert_eq!(click_for(&json!({ "click": "240" })), Some(240));
    }

    #[test]
    fn until_picks() {
        let now = 14 * 60 + 10;
        // An hour from now, rounded up to the half hour.
        assert_eq!(default_pick(now), 15 * 60 + 30);
        assert_eq!(default_pick(23 * 60 + 15), 30);
        // Half-hour steps, never back to now or past it, nor more than 23.5 h ahead.
        assert_eq!(step(15 * 60 + 30, now, true), Some(16 * 60));
        assert_eq!(step(15 * 60, now, false), Some(14 * 60 + 30));
        assert_eq!(step(14 * 60 + 30, now, false), None);
        assert_eq!(step(13 * 60 + 30, now, true), None);
        assert_eq!(step(23 * 60 + 30, now, true), Some(0));
        // A time not on the half hour snaps to it.
        assert_eq!(step(15 * 60 + 10, now, true), Some(15 * 60 + 30));
        assert_eq!(step(15 * 60 + 10, now, false), Some(15 * 60));
        // A pick left behind by the clock falls back to the default.
        assert_eq!(valid_pick(Some(14 * 60), now), default_pick(now));
        assert_eq!(valid_pick(Some(18 * 60), now), 18 * 60);
    }

    #[test]
    fn panel_layout() {
        let (ys, h) = layout([true; 5]).unwrap();
        assert_eq!(ys, [0.0, 50.0, 126.0, 168.0, 210.0]);
        assert_eq!(h, 240.0);
        // Without the durations, "until" is a section of its own.
        let (ys, h) = layout([true, false, true, false, false]).unwrap();
        assert_eq!((ys, h), ([0.0, -1.0, 50.0, -1.0, -1.0], 82.0));
        assert!(layout([false; 5]).is_none());
    }
}
