//! The clock widget (options/clock.json): time and/or date, an optional second zone, click opens
//! Windows' notification center and calendar, hover shows a configurable popover (time, date line,
//! a calendar whose months turn and whose days say how far they are, extra zones, week / day info,
//! day progress). Card options are top-level in `opts`, the
//! popover's are in `opts.hover`; nothing is shared. Formatting is Windows' own (GetTimeFormatEx /
//! GetDateFormatEx with the locale lang.rs `locale` picks), zones go through the system ICU
//! (icuin.dll). Wakes on the next minute, or second when a visible part shows seconds (card
//! seconds / blinking colon, or hover seconds while the pointer is over the card or popover);
//! a resume or a clock change wakes it at once (`on_wake`).
use super::cols::{self, zoom};
use super::schema::{Opts, Schema};
use super::util::{capitalize, hex_rgb};
use super::{PopView, WIn, Widget, data, still_w, text_w};
use crate::platform::Button;
use crate::popups::notify::{civil, days};
use crate::ui::{DayCell, WData};
use zlagdock_core::settings::{Place, Settings, WidgetInstance};
use zlagdock_core::shell::flyouts::{self, Flyout};
use serde_json::Value;
use std::ffi::c_void;
use std::sync::LazyLock;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use windows::Win32::Foundation::SYSTEMTIME;
use windows::Win32::Globalization::*;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::core::{PCSTR, PCWSTR};

/// This type's options (Settings reads the same file).
static OPTS: LazyLock<Schema> = LazyLock::new(|| Schema::parse(include_str!("options/clock.json")));

/// This type's options.json (the quick editor checks its edits against it).
pub(crate) fn schema() -> &'static Schema {
    &OPTS
}

pub fn new(_inst: &WidgetInstance) -> Option<Box<dyn Widget>> {
    Some(Box::new(Clock::default()))
}

/// Settings' preview: today at a fixed 12:45:30 (the zones at that moment too), never woken.
pub fn demo(_inst: &WidgetInstance) -> Box<dyn Widget> {
    let real = now();
    let t = SYSTEMTIME { wHour: 12, wMinute: 45, wSecond: 30, wMilliseconds: 0, ..real };
    let ms = |t: &SYSTEMTIME| ((t.wHour as u32 * 60 + t.wMinute as u32) * 60 + t.wSecond as u32) as f64 * 1000.0 + t.wMilliseconds as f64;
    Box::new(Clock { demo: Some((t, epoch_ms().unwrap_or(0.0) + ms(&t) - ms(&real))), ..Clock::default() })
}

#[derive(Default, Clone, Copy, PartialEq)]
enum Show {
    Time,
    #[default]
    Both,
    Date,
}

#[derive(Default, Clone, Copy, PartialEq)]
enum DateStyle {
    #[default]
    Short,
    Long,
    Numeric,
    DayMonth,
    DayMonthNum,
    Day,
}

impl DateStyle {
    fn parse(s: &str) -> Self {
        match s {
            "long" => Self::Long,
            "numeric" => Self::Numeric,
            "dayMonth" => Self::DayMonth,
            "dayMonthNum" => Self::DayMonthNum,
            "day" => Self::Day,
            _ => Self::Short,
        }
    }
}

#[derive(Default, Clone, Copy, PartialEq)]
enum Layout {
    #[default]
    Stack,
    StackUp,
    Inline,
}

fn hours(o: &Opts) -> Option<bool> {
    match o.str("hours") {
        "12" => Some(true),
        "24" => Some(false),
        _ => None,
    }
}

/// A zone and its label ("" uses the city part of the zone).
fn zone(tz: &str, label: Option<&str>) -> Option<(Zone, String)> {
    Zone::open(tz).map(|z| (z, label.filter(|l| !l.is_empty()).map_or_else(|| tz.rsplit('/').next().unwrap_or(tz).replace('_', " "), str::to_owned)))
}

/// The hover popover's options (`opts.hover`).
struct Hover {
    calendar: bool,
    title: bool,
    week_nums: bool,
    /// Monday = 0 … Sunday = 6; None: the locale's.
    first: Option<u32>,
    today: bool,
    /// 0xRRGGBB; None: the accent.
    today_color: Option<u32>,
    dim_weekends: bool,
    /// None: no line.
    date_line: Option<DateStyle>,
    time: bool,
    h12: Option<bool>,
    seconds: bool,
    zones: Vec<(Zone, String)>,
    week: bool,
    day_of_year: bool,
    progress: bool,
    scale: f32,
}

impl Hover {
    /// From `opts.hover` (`OPTS.read(..).obj("hover")`).
    fn parse(h: &Opts) -> Hover {
        // Up to 5 zones; an element that is no zone (wrong type, unknown tz) is skipped.
        let zones = h.list("zones").iter().filter_map(|z| zone(z.get("tz")?.as_str()?, z.get("label").and_then(Value::as_str))).take(5).collect();
        Hover {
            calendar: h.flag("calendar"),
            title: h.flag("title"),
            week_nums: h.flag("weekNumbers"),
            first: match h.str("firstDay") {
                "mon" => Some(0),
                "sat" => Some(5),
                "sun" => Some(6),
                _ => None,
            },
            today: h.flag("highlightToday"),
            today_color: hex_rgb(h.str("todayColor")),
            dim_weekends: h.flag("dimWeekends"),
            date_line: match h.str("dateLine") {
                "none" => None,
                s => Some(DateStyle::parse(s)),
            },
            time: h.flag("time"),
            h12: hours(h),
            seconds: h.flag("seconds"),
            zones,
            week: h.flag("weekNumber"),
            day_of_year: h.flag("dayOfYear"),
            progress: h.flag("progress"),
            scale: h.num("scale"),
        }
    }

    /// Whether the open popover shows seconds.
    fn wants_secs(&self) -> bool {
        self.seconds && (self.time || !self.zones.is_empty())
    }
}

pub struct Clock {
    show: Show,
    /// None: the locale's own; Some(true): 12 h.
    h12: Option<bool>,
    seconds: bool,
    blink: bool,
    style: DateStyle,
    weekday: bool,
    layout: Layout,
    /// 0 right, 1 left, 2 center.
    align: f32,
    weight: i32,
    scale: f32,
    highlight: bool,
    click: bool,
    /// The click opens Z LAG Dock's notifications panel, not Windows' (`notifyPanel`).
    own_panel: bool,
    zone: Option<(Zone, String)>,
    hover: Hover,
    /// Null-terminated locale name.
    loc: Vec<u16>,
    icon: f32,
    card_h: f32,
    /// The pill's padding on each side: 10, 6 in the tray (as the tray icons' own buttons).
    pad: f32,
    /// The pointer is over the card / the popover: the popover is (about to be) open.
    card_hot: bool,
    pop_hot: bool,
    /// The popover's month, from this one, and the day pressed in it (days since the epoch): both
    /// forgotten when it opens again.
    turn: i32,
    picked: Option<i64>,
    // What is shown, and when it next changes.
    time: String,
    /// `time` as drawn: with the colon off on odd seconds when it blinks.
    shown: String,
    date: String,
    time2: String,
    due: Option<Instant>,
    view: Option<WData>,
    /// Settings' preview: the fixed moment it shows (local time, ms since the epoch).
    demo: Option<(SYSTEMTIME, f64)>,
}

impl Default for Clock {
    fn default() -> Self {
        Clock {
            show: Show::Both,
            h12: None,
            seconds: false,
            blink: false,
            style: DateStyle::Short,
            weekday: true,
            layout: Layout::Stack,
            align: 0.0,
            weight: 600,
            scale: 1.0,
            highlight: true,
            click: true,
            own_panel: false,
            zone: None,
            hover: Hover::parse(&OPTS.read(&Value::Null).obj("hover")),
            loc: Vec::new(),
            icon: 0.0,
            card_h: 52.0,
            pad: 10.0,
            card_hot: false,
            pop_hot: false,
            turn: 0,
            picked: None,
            time: String::new(),
            shown: String::new(),
            date: String::new(),
            time2: String::new(),
            due: None,
            view: None,
            demo: None,
        }
    }
}

impl Widget for Clock {
    fn configure(&mut self, inst: &WidgetInstance, s: &Settings) {
        // The saved options over options.json's defaults, as Settings' `migrate`.
        let o = OPTS.read(&inst.opts);
        self.show = match o.str("show") {
            "time" => Show::Time,
            "date" => Show::Date,
            _ => Show::Both,
        };
        self.h12 = hours(&o);
        self.seconds = o.flag("seconds");
        self.blink = o.flag("blink");
        self.style = DateStyle::parse(o.str("dateStyle"));
        self.weekday = o.flag("weekday");
        self.layout = match o.str("layout") {
            "stackUp" => Layout::StackUp,
            "inline" => Layout::Inline,
            _ => Layout::Stack,
        };
        self.align = match o.str("align") {
            "left" => 1.0,
            "center" => 2.0,
            _ => 0.0,
        };
        self.weight = match o.str("weight") {
            "normal" => 400,
            "bold" => 700,
            _ => 600,
        };
        if super::slim(s) {
            self.layout = Layout::Inline;
        }
        self.scale = o.num("scale");
        self.highlight = o.flag("highlight");
        self.click = o.flag("click");
        self.own_panel = s.notify_panel == "Z LAG Dock";
        self.zone = zone(o.str("tz2"), Some(o.str("tz2Label")));
        self.hover = Hover::parse(&o.obj("hover"));
        self.loc = locale(&s.lang);
        self.icon = super::scale(s);
        self.card_h = super::card_h(s);
        self.pad = if inst.place == Place::Tray { 6.0 } else { 10.0 };
        self.tick();
    }

    fn view(&self) -> WData {
        self.view.clone().unwrap_or_else(|| data(0.0, &[], &[]))
    }

    fn next_wake(&self) -> Option<Instant> {
        self.due
    }

    fn on_wake(&mut self) -> bool {
        self.tick(); // the time moved on: always a new view
        true
    }

    fn input(&mut self, ev: WIn) -> bool {
        match ev {
            WIn::Up(Button::Left, ..) if self.click && self.own_panel => crate::popups::notify::request(),
            // A second click only closes it: the press did (flyouts::press), and opening would reopen it.
            WIn::Up(Button::Left, ..) if self.click && flyouts::pressed() != Some(Flyout::Notifications) => {
                zlagdock_core::shell::apps::calendar();
            }
            WIn::Move(..) => return self.hot(Some(true), None),
            WIn::Leave => return self.hot(Some(false), None),
            // A right click closes the popover (no Leave may follow).
            WIn::Down(Button::Right, ..) => return self.hot(Some(false), Some(false)),
            _ => {}
        }
        false
    }

    fn pop_input(&mut self, ev: WIn) -> bool {
        match ev {
            WIn::Move(..) => self.hot(None, Some(true)),
            WIn::Leave => self.hot(None, Some(false)),
            WIn::Down(Button::Right, ..) => self.hot(Some(false), Some(false)),
            // The wheel turns the months (up: back), as in Windows' calendar.
            WIn::Wheel(d, ..) if d != 0 && self.hover.calendar => self.pop_action("month", -d.signum() as f32),
            _ => false,
        }
    }

    fn pop_action(&mut self, id: &str, v: f32) -> bool {
        match id {
            // Ten years either way.
            "month" => self.turn = (self.turn + v as i32).clamp(-120, 120),
            "today" => (self.turn, self.picked) = (0, None),
            // A day of the six weeks shown; again, or today: none.
            "day" => {
                let t = self.now();
                let day = self.weeks().1 + v as i64;
                self.picked = (self.picked != Some(day) && day != days(t.wYear, t.wMonth, t.wDay)).then_some(day);
            }
            _ => return false,
        }
        true
    }

    fn pop(&self, _room: &super::Room) -> Option<PopView> {
        let p = self.pop_at(self.hover.scale)?;
        let z = zoom(p.w, p.h);
        let p = if z == 1.0 { p } else { self.pop_at(self.hover.scale * z)? };
        Some(PopView { w: cols::wide(p.w), ..p })
    }
}

impl Clock {
    /// The panel, `k` times its size.
    fn pop_at(&self, k: f32) -> Option<PopView> {
        let h = &self.hover;
        let t = self.now();
        let loc = PCWSTR(self.loc.as_ptr());
        let es = self.es();
        let mut s = vec![String::new(); 29];
        let mut n = vec![0.0f32; 17 + 42];
        n[0] = k;
        let (mut y, mut w): (f32, f32) = (0.0, 0.0);
        let mut put = |h: f32| {
            if y > 0.0 {
                y += 12.0 * k;
            }
            let at = y;
            y += h;
            at
        };
        n[1..7].fill(-1.0);
        // The head: the time, big, over the date.
        if h.time || h.date_line.is_some() {
            let (th, dh) = (if h.time { 42.0 * k } else { 0.0 }, if h.date_line.is_some() { 20.0 * k } else { 0.0 });
            let at = put(th + dh);
            if h.time {
                s[9] = time_fmt(loc, &t, &time_picture(loc, h.h12, h.seconds));
                w = w.max(text_w(&s[9], 36.0 * k, 300) + 8.0 * k);
                n[2] = at;
            }
            if let Some(style) = h.date_line {
                s[8] = first_upper(&date_text(loc, &t, style, true, true));
                w = w.max(text_w(&s[8], 13.0 * k, 400) + 8.0 * k);
                n[1] = at + th;
            }
        }
        if h.calendar {
            let (month, first, cells) = self.weeks();
            for (i, head) in month.heads.into_iter().enumerate() {
                s[1 + i] = head;
            }
            // Its weeks are always six, so it stays as tall in every month.
            for r in 0..6 {
                // The ISO week of the row's Thursday.
                let start = first + 7 * r as i64;
                let (wy, wm, wd) = civil(start + (3 - month.first as i64).rem_euclid(7));
                s[12 + r] = iso_week(wy, wm, wd).to_string();
            }
            s[0] = month.title;
            let wk = h.week_nums;
            w = w.max((7.0 * 36.0 + if wk { 24.0 } else { 0.0 }) * k);
            n[3] = put((if h.title { 32.0 } else { 0.0 } + 24.0 + 6.0 * 30.0) * k);
            n[7] = self.turn as f32;
            n[8] = self.picked.map_or(-1.0, |p| (p - first) as f32);
            n[9] = h.title as u8 as f32;
            n[11] = wk as u8 as f32;
            // Columns of Saturday (5) and Sunday (6).
            (n[12], n[13]) = if h.dim_weekends { (((5 + 7 - month.first) % 7) as f32, ((6 + 7 - month.first) % 7) as f32) } else { (-1.0, -1.0) };
            // A day each: its number, + 100 in the month, + 1000 today.
            for (to, c) in n[17..].iter_mut().zip(&cells) {
                *to = c.day as f32 + if c.inside { 100.0 } else { 0.0 } + if c.now && h.today { 1000.0 } else { 0.0 };
            }
            s[28] = if es { "Hoy" } else { crate::lang::en("Today") }.into();
        }
        n[14] = h.today_color.map_or(-1.0, |c| c as f32);
        if !h.zones.is_empty() {
            let pic = time_picture(loc, h.h12, h.seconds);
            let mut cnt = 0;
            for (z, label) in &h.zones {
                if let Some(t2) = self.ms().and_then(|ms| z.at(&t, ms)) {
                    let (l, tm) = (capitalize(label), time_fmt(loc, &t2, &pic));
                    w = w.max(text_w(&l, 12.0 * k, 400) + 24.0 * k + text_w(&tm, 13.0 * k, 600));
                    (s[18 + cnt * 2], s[19 + cnt * 2]) = (l, tm);
                    cnt += 1;
                }
            }
            if cnt > 0 {
                n[4] = put(cnt as f32 * 24.0 * k);
                n[15] = cnt as f32;
            }
        }
        // The day pressed: how far it is and its week; else today's.
        let mut info = vec![];
        if let Some(p) = self.picked {
            n[10] = 1.0;
            let (y, m, d) = civil(p);
            let at = SYSTEMTIME { wYear: y, wMonth: m, wDay: d, wDayOfWeek: ((dow_mon0(y, m, d) + 1) % 7) as u16, ..Default::default() };
            info.push(first_upper(&date_text(loc, &at, DateStyle::Short, true, false)));
            info.push(away(p - days(t.wYear, t.wMonth, t.wDay), es));
            info.push(format!("{} {}", if es { "Semana" } else { crate::lang::en("Week") }, iso_week(y, m, d)));
        } else if h.week {
            info.push(format!("{} {}", if es { "Semana" } else { crate::lang::en("Week") }, iso_week(t.wYear, t.wMonth, t.wDay)));
        }
        if h.day_of_year && self.picked.is_none() {
            let (doy, len) = (ordinal(t.wYear, t.wMonth, t.wDay), if days_in(t.wYear, 2) == 29 { 366 } else { 365 });
            info.push(format!("{} {doy}/{len}", if es { "Día" } else { crate::lang::en("Day") }));
        }
        if !info.is_empty() {
            s[10] = info.join(" · ");
            // (Not the pressed day's: it would widen the panel, and move everything under the pointer.)
            if self.picked.is_none() {
                w = w.max(text_w(&s[10], 12.0 * k, 400) + 8.0 * k);
            }
            n[5] = put(18.0 * k);
        }
        if h.progress {
            let secs = t.wHour as f32 * 3600.0 + t.wMinute as f32 * 60.0 + t.wSecond as f32;
            n[16] = secs / 86400.0;
            s[11] = format!("{} %", (n[16] * 100.0).floor());
            w = w.max(120.0 * k);
            n[6] = put(14.0 * k);
        }
        if y == 0.0 {
            return None; // nothing enabled
        }
        let w = w.max(150.0 * k);
        let refs: Vec<&str> = s.iter().map(String::as_str).collect();
        Some(PopView { d: data(0.0, &refs, &n), w, h: y })
    }

    fn es(&self) -> bool {
        self.loc.starts_with(&[b'e' as u16, b's' as u16])
    }

    /// The popover's month: its title and weekdays, its first day shown, its six weeks.
    fn weeks(&self) -> (Month, i64, Vec<DayCell>) {
        weeks_in(&self.loc, self.hover.first, &self.now(), self.turn)
    }

    /// The pointer entered / left the card and / or the popover. Whether the popover is open
    /// decides if its seconds need a per-second wake, so the schedule is redone when that changes.
    fn hot(&mut self, card: Option<bool>, pop: Option<bool>) -> bool {
        let was = self.card_hot || self.pop_hot;
        if card == Some(true) && !was {
            (self.turn, self.picked) = (0, None);
        }
        self.card_hot = card.unwrap_or(self.card_hot);
        self.pop_hot = pop.unwrap_or(self.pop_hot);
        let now_open = self.card_hot || self.pop_hot;
        if was != now_open && self.hover.wants_secs() {
            self.tick();
            return true;
        }
        false
    }

    /// The time shown: now, or the preview's sample.
    fn now(&self) -> SYSTEMTIME {
        self.demo.map_or_else(now, |(t, _)| t)
    }

    /// That moment in ms since the epoch (the zones').
    fn ms(&self) -> Option<f64> {
        self.demo.map_or_else(epoch_ms, |(_, ms)| Some(ms))
    }

    /// Read the time, format, measure; schedule the next change.
    fn tick(&mut self) {
        let t = self.now();
        let loc = PCWSTR(self.loc.as_ptr());
        let pic = time_picture(loc, self.h12, self.seconds);
        self.time = time_fmt(loc, &t, &pic);
        // ponytail: U+2008 (a period's width) stands in for the colon; widths are measured with it on.
        self.shown = if self.blink && t.wSecond % 2 == 1 { self.time.replace(':', "\u{2008}") } else { self.time.clone() };
        self.date = date_text(loc, &t, self.style, self.weekday, false);
        self.time2 = match &self.zone {
            Some((z, _)) => self.ms().and_then(|ms| z.at(&t, ms)).map(|t2| time_fmt(loc, &t2, &pic)).unwrap_or_default(),
            None => String::new(),
        };
        // Next minute (second) boundary, a hair after it.
        let per_sec = (self.show != Show::Date && (self.seconds || self.blink)) || (self.card_hot || self.pop_hot) && self.hover.wants_secs();
        let into = if per_sec { t.wMilliseconds as u64 } else { t.wSecond as u64 * 1000 + t.wMilliseconds as u64 };
        let period = if per_sec { 1000 } else { 60_000 };
        self.due = self.demo.is_none().then(|| Instant::now() + Duration::from_millis(period - into.min(period - 1) + 5));
        self.build();
    }

    fn build(&mut self) {
        let i = self.icon;
        // As big as it's asked to be, if the bar has room for its lines (1.25 their px).
        let (tf, df) = (super::text_px(i), super::text_px(i));
        let two = self.layout != Layout::Inline && (self.show == Show::Both || !self.time2.is_empty());
        let k = self.scale.min((self.card_h - 1.0) / (1.25 * if two { tf + df } else { tf })).max(self.scale.min(1.0));
        let (tf, df) = (tf * k, df * k);
        let wt = self.weight;
        let date = first_upper(&self.date);
        let inline = self.show == Show::Both && self.layout == Layout::Inline;
        let tw = still_w(&self.time, tf, wt);
        let dw = text_w(&date, df, 400);
        let main_w = match self.show {
            Show::Time => tw,
            Show::Both if inline => tw + 6.0 + dw,
            Show::Both => tw.max(dw),
            Show::Date => text_w(&date, tf, wt),
        };
        // One line: the zone's label (`lw`) and its time side by side too.
        let (label, lw, sec_w) = match &self.zone {
            Some((_, label)) if !self.time2.is_empty() => {
                let label = capitalize(label);
                let (lw, t2) = (text_w(&label, df, 400), still_w(&self.time2, tf, wt));
                if self.layout == Layout::Inline { (label, lw + 6.0, lw + 6.0 + t2) } else { (label, 0.0, lw.max(t2)) }
            }
            _ => (String::new(), 0.0, 0.0),
        };
        // Pill padding + main column [+ gap 12 + divider 1 + padding 12 + second column] + padding.
        let w = 2.0 * self.pad + main_w + if sec_w > 0.0 { 25.0 + sec_w } else { 0.0 };
        let show = match self.show {
            Show::Time => 0.0,
            Show::Both => 1.0,
            Show::Date => 2.0,
        };
        let layout = match self.layout {
            Layout::Stack => 0.0,
            Layout::StackUp => 1.0,
            Layout::Inline => 2.0,
        };
        let n = [show, main_w, sec_w, tf, df, layout, self.align, wt as f32, self.highlight as u8 as f32, tw, dw, self.pad, lw];
        self.view = Some(data(w, &[&self.shown, &date, &label, &self.time2], &n));
    }
}

/// The date as the card (or the popover's date line, `year`) shows it.
fn date_text(loc: PCWSTR, t: &SYSTEMTIME, style: DateStyle, weekday: bool, year: bool) -> String {
    if style == DateStyle::Numeric {
        return date_fmt(loc, t, DATE_SHORTDATE, None);
    }
    let month_first = locale_info(loc, LOCALE_SSHORTDATE).trim_start_matches(|c: char| !c.is_alphabetic()).starts_with('M');
    let es = unsafe { loc.as_wide() }.starts_with(&[b'e' as u16, b's' as u16]);
    let mut rest = match (style, month_first) {
        (DateStyle::Long, true) => "MMMM d".to_owned(),
        (DateStyle::Long, false) if es => "d 'de' MMMM".into(),
        (DateStyle::Long, false) => "d MMMM".into(),
        (DateStyle::DayMonthNum, true) => "M/d".into(),
        (DateStyle::DayMonthNum, false) => "d/M".into(),
        (DateStyle::Day, _) => "d".into(),
        (_, true) => "MMM d".into(),
        (_, false) => "d MMM".into(),
    };
    if year && matches!(style, DateStyle::Short | DateStyle::Long | DateStyle::DayMonth) {
        rest.push_str(match (month_first, es && style == DateStyle::Long) {
            (true, _) => ", yyyy",
            (_, true) => " 'de' yyyy",
            _ => " yyyy",
        });
    }
    // Intl's short names carry no abbreviation dot ("nov", not Windows' "nov.").
    let rest = date_fmt(loc, t, ENUM_DATE_FORMATS_FLAGS(0), Some(&rest)).replace('.', "");
    if !weekday {
        return rest;
    }
    let long = style == DateStyle::Long;
    let wd = date_fmt(loc, t, ENUM_DATE_FORMATS_FLAGS(0), Some(if long || es { "dddd" } else { "ddd" })).replace('.', "");
    // Windows abbreviates Spanish weekdays to two letters ("sá."), Intl to three ("sáb").
    let wd = if long || !es { wd } else { wd.chars().take(3).collect() };
    let sep = if matches!(style, DateStyle::Short | DateStyle::Long) { ", " } else { " " };
    format!("{wd}{sep}{rest}")
}

/// A month for Z LAG Dock's notifications panel (popups/notify.rs), as the popover's calendar words
/// it: its title and the weekday initials from the locale's first day.
pub struct Month {
    pub title: String,
    pub heads: [String; 7],
    /// The locale's first day (Monday = 0), and the blank cells before the 1st.
    first: u32,
    pub lead: u32,
}

pub fn month(lang: &str, y: u16, m: u16) -> Month {
    month_in(&locale(lang), None, y, m)
}

/// The month `turn` from `t`'s, its first day shown (days since the epoch) and the six weeks from it.
pub fn weeks(lang: &str, t: &SYSTEMTIME, turn: i32) -> (Month, i64, Vec<DayCell>) {
    weeks_in(&locale(lang), None, t, turn)
}

fn weeks_in(loc: &[u16], first: Option<u32>, t: &SYSTEMTIME, turn: i32) -> (Month, i64, Vec<DayCell>) {
    let n = t.wYear as i32 * 12 + t.wMonth as i32 - 1 + turn;
    let (y, m) = (n.div_euclid(12) as u16, n.rem_euclid(12) as u16 + 1);
    let month = month_in(loc, first, y, m);
    let from = days(y, m, 1) - month.lead as i64;
    let today = days(t.wYear, t.wMonth, t.wDay);
    let cells = (from..from + 42).map(|d| {
        let (_, cm, day) = civil(d);
        DayCell { day: day as i32, inside: cm == m, now: d == today }
    });
    (month, from, cells.collect())
}

/// How far a day is, `n` days from today.
fn away(n: i64, es: bool) -> String {
    let (en, sp) = match n {
        0 => ("Today", "Hoy"),
        1 => ("Tomorrow", "Mañana"),
        -1 => ("Yesterday", "Ayer"),
        2.. => ("In {n} days", "En {n} días"),
        _ => ("{n} days ago", "Hace {n} días"),
    };
    (if es { sp } else { crate::lang::en(en) }).replace("{n}", &n.abs().to_string())
}

fn month_in(loc: &[u16], first: Option<u32>, y: u16, m: u16) -> Month {
    let loc = PCWSTR(loc.as_ptr());
    let first = first.unwrap_or_else(|| locale_info(loc, LOCALE_IFIRSTDAYOFWEEK).parse::<u32>().unwrap_or(0) % 7);
    let t = SYSTEMTIME { wYear: y, wMonth: m, wDay: 1, ..Default::default() };
    let heads = std::array::from_fn(|i| locale_info(loc, LOCALE_SSHORTESTDAYNAME1 + (first + i as u32) % 7).chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_default());
    Month { title: first_upper(&date_fmt(loc, &t, DATE_YEARMONTH, None)), heads, first, lead: (dow_mon0(y, m, 1) + 7 - first) % 7 }
}

/// Today: its long date line ("Martes, 1 de diciembre", as Windows' calendar heads it), year and month.
pub fn today(lang: &str) -> (String, u16, u16) {
    let loc = locale(lang);
    let t = now();
    (first_upper(&date_text(PCWSTR(loc.as_ptr()), &t, DateStyle::Long, true, false)), t.wYear, t.wMonth)
}

/// When a notification came: its time today, else its day and month too.
pub fn stamp(lang: &str, t: &SYSTEMTIME) -> String {
    let loc = locale(lang);
    let loc = PCWSTR(loc.as_ptr());
    let time = time_fmt(loc, t, &time_picture(loc, None, false));
    let n = now();
    if (n.wYear, n.wMonth, n.wDay) == (t.wYear, t.wMonth, t.wDay) { time } else { format!("{} {time}", date_text(loc, t, DateStyle::DayMonth, false, false)) }
}

/// Weekday of a date, Monday = 0.
fn dow_mon0(y: u16, m: u16, d: u16) -> u32 {
    const T: [u32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let y = y as u32 - (m < 3) as u32;
    ((y + y / 4 - y / 100 + y / 400 + T[m as usize - 1] + d as u32) % 7 + 6) % 7
}

fn ordinal(y: u16, m: u16, d: u16) -> u32 {
    (1..m).map(|m| days_in(y, m)).sum::<u32>() + d as u32
}

/// ISO 8601 week number.
fn iso_week(y: u16, m: u16, d: u16) -> u32 {
    let p = |y: i32| (y + y / 4 - y / 100 + y / 400) % 7;
    let weeks = |y: i32| if p(y) == 4 || p(y - 1) == 3 { 53 } else { 52 };
    let w = (ordinal(y, m, d) as i32 - (dow_mon0(y, m, d) as i32 + 1) + 10) / 7;
    match w {
        0 => weeks(y as i32 - 1) as u32,
        w if w > weeks(y as i32) => 1,
        w => w as u32,
    }
}

/// lang.rs `locale`, as the wide string Windows' formatting calls take.
fn locale(lang: &str) -> Vec<u16> {
    crate::lang::locale(crate::lang::is_es(lang)).encode_utf16().chain([0]).collect()
}

fn now() -> SYSTEMTIME {
    unsafe { GetLocalTime() }
}

fn epoch_ms() -> Option<f64> {
    Some(SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_millis() as f64)
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

/// The locale's own data, not the user's overrides in Control Panel: Intl (CLDR) ignores them too
/// (a 24 h user setting would otherwise blank the AM/PM of a forced 12 h clock).
fn locale_info(loc: PCWSTR, what: u32) -> String {
    let mut buf = [0u16; 80];
    let n = unsafe { GetLocaleInfoEx(loc, what | LOCALE_NOUSEROVERRIDE, Some(&mut buf)) }.max(1) as usize - 1;
    String::from_utf16_lossy(&buf[..n])
}

/// Intl `{hour: "numeric", minute: "2-digit", second?, hour12}`: the locale's hour token (H, HH,
/// h, hh) unless 12 / 24 h is forced, AM/PM with 12 h.
fn time_picture(loc: PCWSTR, h12: Option<bool>, seconds: bool) -> String {
    let own = locale_info(loc, LOCALE_STIMEFORMAT);
    let own_h = if own.contains("HH") { "HH" } else if own.contains("hh") { "hh" } else if own.contains('h') { "h" } else { "H" };
    let h = match h12 {
        None => own_h,
        Some(true) => "h",
        Some(false) if own_h == "HH" => "HH",
        Some(false) => "H",
    };
    let tt = if h.starts_with('h') { " tt" } else { "" };
    format!("{h}:mm{}{tt}", if seconds { ":ss" } else { "" })
}

/// With a picture Windows can't skip the user's overrides, so the AM/PM (`tt`) goes in as the
/// locale's own designator, quoted.
fn time_fmt(loc: PCWSTR, t: &SYSTEMTIME, pic: &str) -> String {
    let pic = match pic.contains("tt") {
        true => {
            let am = t.wHour < 12;
            let own = locale_info(loc, if am { LOCALE_S1159 } else { LOCALE_S2359 }).replace('\'', "");
            // Windows' Spanish locales have none; CLDR (Intl) says "a. m." / "p. m.".
            let es = unsafe { loc.as_wide() }.starts_with(&[b'e' as u16, b's' as u16]);
            let tt = match (own.is_empty(), es, am) {
                (false, ..) => own,
                (true, true, true) => "a. m.".into(),
                (true, true, false) => "p. m.".into(),
                (true, false, true) => "AM".into(),
                (true, false, false) => "PM".into(),
            };
            pic.replace("tt", &format!("'{tt}'"))
        }
        false => pic.to_owned(),
    };
    let pic = wide(&pic);
    let mut buf = [0u16; 64];
    let n = unsafe { GetTimeFormatEx(loc, TIME_FORMAT_FLAGS(0), Some(t), PCWSTR(pic.as_ptr()), Some(&mut buf)) }.max(1) as usize - 1;
    String::from_utf16_lossy(&buf[..n])
}

fn date_fmt(loc: PCWSTR, t: &SYSTEMTIME, flags: ENUM_DATE_FORMATS_FLAGS, pic: Option<&str>) -> String {
    let pic = pic.map(wide);
    let mut buf = [0u16; 96];
    let p = pic.as_ref().map_or(PCWSTR::null(), |p| PCWSTR(p.as_ptr()));
    // Without a picture (short date, year-month): the locale's own format, as Intl.
    let flags = if pic.is_none() { ENUM_DATE_FORMATS_FLAGS(flags.0 | LOCALE_NOUSEROVERRIDE) } else { flags };
    let n = unsafe { GetDateFormatEx(loc, flags, Some(t), p, Some(&mut buf), PCWSTR::null()) }.max(1) as usize - 1;
    String::from_utf16_lossy(&buf[..n])
}

/// Dates: only the first letter upper case ("Sábado, 28 de noviembre", not "… De Noviembre").
fn first_upper(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or_else(String::new, |f| f.to_uppercase().chain(c).collect())
}

fn days_in(y: u16, m: u16) -> u32 {
    match m {
        2 if y % 4 == 0 && (y % 100 != 0 || y % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// An IANA zone, through the system ICU (icuin.dll).
struct Zone(*mut *mut c_void);

impl Zone {
    /// None for "" or an unknown zone (the widget then shows no second clock, like Intl's throw).
    fn open(id: &str) -> Option<Zone> {
        if id.is_empty() {
            return None;
        }
        let w: Vec<u16> = id.encode_utf16().collect();
        let mut st = U_ZERO_ERROR;
        let mut out = [0u16; 64];
        let mut sys = 0i8;
        unsafe { ucal_getCanonicalTimeZoneID(w.as_ptr(), w.len() as i32, out.as_mut_ptr(), out.len() as i32, &mut sys, &mut st) };
        if st.0 > 0 || sys == 0 {
            return None;
        }
        let cal = unsafe { ucal_open(w.as_ptr(), w.len() as i32, PCSTR::null(), UCAL_GREGORIAN, &mut st) };
        (st.0 <= 0 && !cal.is_null()).then_some(Zone(cal))
    }

    /// The wall time there at `ms` since the epoch (date fields from `local`; only the time is formatted).
    fn at(&self, local: &SYSTEMTIME, ms: f64) -> Option<SYSTEMTIME> {
        let mut st = U_ZERO_ERROR;
        unsafe { ucal_setMillis(self.0, ms, &mut st) };
        let get = |f, st: &mut UErrorCode| unsafe { ucal_get(self.0 as *const *const c_void, f, st) };
        let (h, m, s) = (get(UCAL_HOUR_OF_DAY, &mut st), get(UCAL_MINUTE, &mut st), get(UCAL_SECOND, &mut st));
        (st.0 <= 0).then_some(SYSTEMTIME { wHour: h as u16, wMinute: m as u16, wSecond: s as u16, wMilliseconds: 0, ..*local })
    }
}

impl Drop for Zone {
    fn drop(&mut self) {
        unsafe { ucal_close(self.0) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helpers() {
        assert_eq!(capitalize("sáb, 28 nov"), "Sáb, 28 Nov");
        assert_eq!(capitalize("New york"), "New York");
        assert_eq!(first_upper("noviembre de 2026"), "Noviembre de 2026");
        assert_eq!((days_in(2024, 2), days_in(2026, 2), days_in(2100, 2), days_in(2026, 11)), (29, 28, 28, 30));
        let en = wide("en-US");
        let es = wide("es-ES");
        let (en, es) = (PCWSTR(en.as_ptr()), PCWSTR(es.as_ptr()));
        assert_eq!(time_picture(en, None, false), "h:mm tt");
        assert_eq!(time_picture(es, None, true), "H:mm:ss");
        assert_eq!(time_picture(es, Some(true), false), "h:mm tt");
        let t = SYSTEMTIME { wYear: 2026, wMonth: 11, wDay: 28, wDayOfWeek: 6, wHour: 21, wMinute: 5, ..Default::default() };
        assert_eq!(time_fmt(es, &t, "H:mm"), "21:05");
        assert_eq!(time_fmt(es, &t, "h:mm tt"), "9:05 p. m.");
        assert_eq!(time_fmt(en, &t, "h:mm:ss tt"), "9:05:00 PM");
        assert_eq!(date_fmt(en, &t, ENUM_DATE_FORMATS_FLAGS(0), Some("ddd, MMM d")), "Sat, Nov 28");
        assert_eq!(date_fmt(es, &t, ENUM_DATE_FORMATS_FLAGS(0), Some("dddd")), "sábado");
        assert!(Zone::open("Nope/Nowhere").is_none() && Zone::open("").is_none());
        let z = Zone::open("America/New_York").expect("ICU zone");
        assert!(z.at(&t, epoch_ms().unwrap()).is_some());
    }

    /// The seconds go by and the bar stays still, with room for every digit.
    #[test]
    fn a_clock_keeps_its_width() {
        crate::platform::init();
        assert_eq!(still_w("11:11:11", 14.0, 400), still_w("20:48:39", 14.0, 400));
        let wide: Vec<_> = (0..10).filter(|d| text_w(&d.to_string().repeat(8), 14.0, 400) > still_w("00000000", 14.0, 400)).collect();
        assert!(wide.is_empty(), "{wide:?} wider than 0");
    }

    #[test]
    fn dates() {
        let (en, es) = (wide("en-US"), wide("es-ES"));
        let (en, es) = (PCWSTR(en.as_ptr()), PCWSTR(es.as_ptr()));
        let t = SYSTEMTIME { wYear: 2026, wMonth: 11, wDay: 28, wDayOfWeek: 6, ..Default::default() };
        let f = |l, s, w, y| date_text(l, &t, s, w, y);
        assert_eq!(f(en, DateStyle::Short, true, false), "Sat, Nov 28");
        assert_eq!(f(en, DateStyle::Short, false, false), "Nov 28");
        assert_eq!(f(en, DateStyle::Long, true, true), "Saturday, November 28, 2026");
        assert_eq!(f(en, DateStyle::Day, true, false), "Sat 28");
        assert_eq!(f(en, DateStyle::DayMonthNum, false, false), "11/28");
        assert_eq!(f(es, DateStyle::Short, true, false), "sáb, 28 nov");
        assert_eq!(f(es, DateStyle::Long, true, false), "sábado, 28 de noviembre");
        assert_eq!(f(es, DateStyle::DayMonthNum, false, false), "28/11");
        assert_eq!((dow_mon0(2026, 11, 28), dow_mon0(2026, 11, 1), dow_mon0(2024, 2, 29)), (5, 6, 3));
        assert_eq!((ordinal(2026, 11, 28), iso_week(2026, 11, 28), iso_week(2026, 1, 1), iso_week(2024, 12, 30), iso_week(2021, 1, 1)), (332, 48, 1, 1, 53));
    }

    #[test]
    fn opts() {
        let o: Value = serde_json::json!({
            "seconds": "yes", "hover": { "calendar": false, "scale": 9, "firstDay": "sun", "todayColor": "#ff8000",
            "dateLine": "long", "zones": [{ "tz": "Europe/Madrid", "label": "" }, { "tz": "Nope/Nowhere" }, 3] }
        });
        let hover = |o: &Value| Hover::parse(&OPTS.read(o).obj("hover"));
        let h = hover(&o);
        assert!(!h.calendar && h.title && h.today && !h.progress);
        assert_eq!((h.scale, h.first, h.today_color), (1.4, Some(6), Some(0xff8000)));
        assert!(h.date_line == Some(DateStyle::Long));
        assert_eq!(h.zones.len(), 1);
        assert_eq!(h.zones[0].1, "Madrid");
        let d = hover(&Value::Null);
        assert!(d.calendar && d.date_line == Some(DateStyle::Long) && d.zones.is_empty() && d.scale == 1.0);
        assert!(!OPTS.read(&o).flag("seconds")); // wrong type: the default
        // Unknown enum values, zones that is no list.
        let h = hover(&serde_json::json!({ "hover": { "dateLine": "x", "firstDay": "fri", "hours": "13", "zones": "Europe/Madrid" } }));
        assert!(h.date_line == Some(DateStyle::Long) && h.first.is_none() && h.h12.is_none() && h.zones.is_empty());
        // A hover that is no object, a scale under the range.
        let h = hover(&serde_json::json!({ "hover": 7 }));
        assert!(h.calendar && h.scale == 1.0);
        assert_eq!(hover(&serde_json::json!({ "hover": { "scale": 0.1 } })).scale, 0.8);
        // At most 5 zones.
        assert_eq!(hover(&serde_json::json!({ "hover": { "zones": vec![serde_json::json!({ "tz": "Europe/Madrid" }); 7] } })).zones.len(), 5);
    }

    #[test]
    fn the_calendar_turns_and_measures() {
        let t = SYSTEMTIME { wYear: 2026, wMonth: 12, wDay: 24, wDayOfWeek: 4, wHour: 12, ..Default::default() };
        let mut c = Clock { demo: Some((t, 0.0)), loc: wide("es-ES"), ..Clock::default() };
        let (m, first, cells) = c.weeks();
        assert_eq!((m.title.as_str(), m.first, civil(first), cells.len()), ("Diciembre de 2026", 0, (2026, 11, 30), 42));
        assert!(!cells[0].inside && cells[24].now && cells[24].day == 24 && cells.iter().filter(|c| c.inside).count() == 31);
        // The 1st of January, in December's last row and in its own month.
        assert!(c.pop_action("day", 32.0));
        assert_eq!(c.picked, Some(days(2027, 1, 1)));
        assert!(c.pop_action("month", 1.0));
        assert_eq!((c.weeks().0.title.as_str(), c.picked), ("Enero de 2027", Some(days(2027, 1, 1))));
        // A day pressed again lets go, and so does today.
        assert!(c.pop_action("today", 0.0) && c.pop_action("day", 25.0) && c.picked.is_some());
        assert!(c.pop_action("day", 25.0) && c.picked.is_none() && c.pop_action("day", 24.0) && c.picked.is_none());
        assert_eq!([-9, -1, 1, 8].map(|n| away(n, true)), ["Hace 9 días", "Ayer", "Mañana", "En 8 días"]);
    }

    #[test]
    fn schema_defaults() {
        let o = OPTS.read(&serde_json::json!({}));
        assert_eq!((o.str("show"), o.pick("show"), o.str("hours"), o.str("dateStyle"), o.str("layout")), ("both", 1, "auto", "short", "stack"));
        assert_eq!((o.str("align"), o.str("weight"), o.num("scale")), ("right", "medium", 1.0));
        assert!(!o.flag("seconds") && !o.flag("blink") && o.flag("weekday") && o.flag("highlight") && o.flag("click"));
        assert_eq!((o.str("tz2"), o.str("tz2Label")), ("", ""));
        let h = o.obj("hover");
        assert!(h.flag("calendar") && h.flag("title") && h.flag("highlightToday"));
        assert!(!h.flag("weekNumbers") && !h.flag("dimWeekends") && h.flag("time") && !h.flag("seconds"));
        assert!(h.flag("weekNumber") && h.flag("dayOfYear") && !h.flag("progress"));
        assert_eq!((h.str("firstDay"), h.str("dateLine"), h.str("hours"), h.str("todayColor"), h.num("scale")), ("auto", "long", "auto", "", 1.0));
        assert!(h.list("zones").is_empty());
    }
}
