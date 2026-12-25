//! The meetings widget (options/agenda.json): the next meeting on the bar ("Daily · in 12
//! min", "18 min left" with a progress line while it runs, "Free until 15:00" when there's
//! nothing), today's and tomorrow's agenda on hover with a Join button per online meeting, and a
//! click that joins the meeting that's on or about to start. Its view is ui/widgets/agenda.slint.
//! The calendars are zlagdock_core::sources::agenda (classic Outlook, calendar links, Microsoft
//! 365), read on a worker thread every `REFRESH` and when the pointer comes back after a while;
//! the card itself only re-counts each minute (`next_wake` on the minute).
//! In the meeting: while one is on (or about to start) and an app captures from a microphone (a
//! call: `Event::Sound`'s `mic_apps`, Windows' own "X is using your microphone"), the card says
//! you're in it. No meeting app is asked: Microsoft retired Teams' local API in 2026.
//! The card is laid out as the media card's (media/mod.rs `relayout`): a tile the size of its
//! cover, both lines one size, the progress line 3 px under them, the stack centred as one.
use super::cols::{MAX_H, Sec, block, flow, high, split, tallest};
use super::schema::Schema;
use super::{Inbox, PopView, WIn, Widget, data, scale, text_w};
use crate::lang::is_es;
use crate::platform::Button;
use crate::ui::WData;
use zlagdock_core::bus::Event;
use zlagdock_core::media::volume;
use zlagdock_core::settings::{Settings, WidgetInstance};
use zlagdock_core::sources::agenda::{self, Agenda, Meeting, Tz, civil_from_days, days_from_civil};
use std::sync::LazyLock;
use std::time::{Duration, Instant};
use windows::Win32::Globalization::{GetTimeFormatEx, TIME_NOSECONDS};
use windows::core::PCWSTR;

/// This type's options (Settings reads the same file).
static OPTS: LazyLock<Schema> = LazyLock::new(|| Schema::parse(include_str!("options/agenda.json")));

/// This type's options.json (the quick editor checks its edits against it).
pub(crate) fn schema() -> &'static Schema {
    &OPTS
}

/// Calendars are read again this often, and on hover when the last reading is older than `STALE`.
const REFRESH: Duration = Duration::from_secs(300);
const STALE: Duration = Duration::from_secs(60);
/// A reading still out after this is given up on (a hung request) and asked again.
const HUNG: Duration = Duration::from_secs(90);
/// A meeting that started this recently still gets the "starting" highlight.
const JUST_STARTED: i64 = 5 * 60;
/// A click joins a meeting from this long before it starts (online meetings open their lobby
/// early), and the next one instead of the current one once that has this long left.
const JOIN_EARLY: i64 = 15 * 60;
/// Card layout: padding, icon → text gap.
const PAD: f32 = 8.0;
const GAP: f32 = 8.0;
/// Popover: width, row heights, rows per day before "N more".
const POP_W: f32 = 300.0;
const ROW_H: f32 = 46.0;
const HEAD_H: f32 = 26.0;
const NOTE_H: f32 = 20.0;
const MAX_ROWS: usize = 8;

pub fn new(_inst: &WidgetInstance) -> Option<Box<dyn Widget>> {
    Some(Box::new(AgendaW::blank(None)))
}

/// Settings' preview: today at 12:45 with invented meetings (one past, one in 25 min, one this
/// afternoon, one tomorrow), whatever calendars are picked; it reads none and hears no microphone.
pub fn demo(_inst: &WidgetInstance) -> Box<dyn Widget> {
    Box::new(AgendaW::blank(Some(days(agenda::now()).0 + 12 * 3600 + 45 * 60)))
}

/// The preview's meetings around `now` (12:45).
fn sample(es: bool, now: i64) -> Agenda {
    let t = |en: &'static str, es_: &'static str| if es { es_ } else { crate::lang::en(en) };
    let m = |title: &str, from: i64, mins: i64, location: &str, join: &str| Meeting {
        title: title.into(),
        start: now + from * 60,
        end: now + (from + mins) * 60,
        all_day: false,
        location: location.into(),
        join: join.into(),
        free: false,
        source: "outlook",
    };
    let meetings = vec![
        m(t("Weekly sync", "Reunión semanal"), -195, 30, "", ""),
        m(t("(ACME) Design review", "(ACME) Revisión de diseño"), 25, 45, t("Room 4", "Sala 4"), "https://example.com/join/design"),
        m(t("1:1 with Jane Doe", "1:1 con Jane Doe"), 195, 30, "", "https://example.com/join/jane"),
        m(t("Planning", "Planificación"), 1275, 60, t("Room 2", "Sala 2"), ""),
    ];
    Agenda { meetings, errors: Vec::new() }
}

impl AgendaW {
    fn blank(demo: Option<i64>) -> AgendaW {
        AgendaW {
            o: Opts::default(),
            id: String::new(),
            es: false,
            loc: Vec::new(),
            i: 36.0,
            h: 50.0,
            icon: 30.0,
            tf: 12.0,
            call: Vec::new(),
            agenda: None,
            inbox: Inbox::new(),
            asked: None,
            read_at: None,
            hovered: false,
            seen: true,
            tick: Instant::now(),
            now_join: None,
            links: Vec::new(),
            view: data(0.0, &[], &[]),
            pop: None,
            demo,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Opts {
    sources: Vec<String>,
    client: String,
    tenant: String,
    /// Hours ahead a meeting counts as "next" on the card.
    ahead: i64,
    /// Minutes before the start that highlight it (0: never).
    soon: i64,
    /// Nothing within `ahead`: "free" (Free until…), "next" (the next one anyway), "hide".
    idle: String,
    titles: bool,
    max_title: usize,
    /// Free / declined meetings count as the next one too.
    show_free: bool,
    click_join: bool,
    /// The card: 0 title over when, 1 both on one line, 2 just when (or "Free").
    layout: u8,
    show_icon: bool,
    /// The icon's tile, px; 0: the media card's cover size. Text px; 0: from the bar.
    icon_size: f32,
    text_size: f32,
    /// The line under a meeting on now, filling up.
    progress: bool,
    /// Drop leading tags in brackets: "(ACME) Review" → "Review".
    clean: bool,
    tomorrow: bool,
    location: bool,
    past: bool,
}

impl Default for Opts {
    fn default() -> Self {
        Opts::parse(&serde_json::Value::Null)
    }
}

impl Opts {
    fn parse(v: &serde_json::Value) -> Opts {
        let o = OPTS.read(v);
        let h = o.obj("hover");
        Opts {
            sources: o.strings("sources").into_iter().map(str::to_string).collect(),
            client: o.str("graphClient").trim().to_string(),
            tenant: o.str("graphTenant").trim().to_string(),
            ahead: o.num("ahead") as i64,
            // Older versions had a separate "Highlight" switch: off meant never.
            soon: if v.get("alert") == Some(&serde_json::Value::Bool(false)) { 0 } else { o.num("soon") as i64 },
            idle: o.str("idle").to_string(),
            titles: o.flag("titles"),
            max_title: o.num("maxTitle") as usize,
            show_free: o.flag("showFree"),
            click_join: o.flag("clickJoin"),
            layout: o.pick("layout").min(2) as u8,
            show_icon: o.flag("showIcon"),
            icon_size: o.num("iconSize"),
            text_size: o.num("textSize"),
            progress: o.flag("progress"),
            clean: o.flag("cleanTitles"),
            tomorrow: h.flag("tomorrow"),
            location: h.flag("location"),
            past: h.flag("past"),
        }
    }
}

struct AgendaW {
    o: Opts,
    id: String,
    es: bool,
    /// Null-terminated locale name (the dock's language) for the times.
    loc: Vec<u16>,
    /// The widgets' scale (widgets::scale): the bar's tile; and how tall the card is.
    i: f32,
    h: f32,
    /// The icon's tile and the text (both lines), px.
    icon: f32,
    tf: f32,
    /// The apps capturing from a microphone now (`Event::Sound`): a call is on.
    call: Vec<String>,
    agenda: Option<Agenda>,
    inbox: Inbox<Agenda>,
    /// A reading is out since then.
    asked: Option<Instant>,
    read_at: Option<Instant>,
    hovered: bool,
    seen: bool,
    /// The next minute boundary: the card re-counts.
    tick: Instant,
    /// What a click on the card joins now.
    now_join: Option<String>,
    /// The popover rows' links (by row index; "" none).
    links: Vec<String>,
    view: WData,
    pop: Option<PopView>,
    /// Settings' preview: its fixed "now" (unix s); the meetings are `sample`s, nothing is read.
    demo: Option<i64>,
}

/// What the card says.
#[derive(Clone, Copy, PartialEq, Debug)]
enum State {
    Idle = 0,
    Next = 1,
    Soon = 2,
    Now = 3,
    Problem = 4,
    /// On now (or about to start) and a call is on: you're in it.
    In = 5,
}

impl AgendaW {
    fn t<'a>(&self, en: &'a str, es: &'a str) -> &'a str {
        if self.es { es } else { crate::lang::en(en) }
    }

    /// Read the calendars on a worker (unless a reading is already out).
    fn fetch(&mut self) {
        if self.asked.is_some_and(|t| t.elapsed() < HUNG) || self.o.sources.is_empty() {
            return;
        }
        self.asked = Some(Instant::now());
        let (sources, client, tenant, inbox) = (self.o.sources.clone(), self.o.client.clone(), self.o.tenant.clone(), self.inbox.clone());
        std::thread::spawn(move || {
            let (from, to) = window();
            inbox.put(agenda::agenda(&sources, from, to, &client, &tenant));
        });
    }

    fn time(&self, t: i64) -> String {
        let st = Tz::local().map(|z| z.parts(t)).unwrap_or_default().systemtime();
        let mut buf = [0u16; 32];
        let n = unsafe { GetTimeFormatEx(PCWSTR(self.loc.as_ptr()), TIME_NOSECONDS, Some(&st), PCWSTR::null(), Some(&mut buf)) }.max(1) as usize - 1;
        String::from_utf16_lossy(&buf[..n])
    }

    fn title(&self, m: &Meeting) -> String {
        if !self.o.titles {
            return self.t("Meeting", "Reunión").to_string();
        }
        let t = if self.o.clean { strip_tags(&m.title) } else { m.title.trim() };
        let t = if t.is_empty() { self.t("(No title)", "(Sin título)") } else { t };
        elide(t, self.o.max_title)
    }

    /// An error code from the core in words.
    fn error(&self, code: &str) -> String {
        let (key, n) = code.split_once(':').unwrap_or((code, ""));
        let es = self.es;
        let s = match (key, es) {
            ("outlook_closed", true) => "Outlook está cerrado",
            ("outlook_closed", false) => "Outlook isn't running",
            ("outlook_missing", true) => "Outlook clásico no está instalado",
            ("outlook_missing", false) => "Classic Outlook isn't installed",
            ("outlook_new", true) => "Activa «Sin conexión» en Outlook",
            ("outlook_new", false) => "Turn on Offline in Outlook",
            ("ics_none", true) => "Falta el enlace del calendario",
            ("ics_none", false) => "No calendar link saved",
            ("ics_net", true) => "No se pudo descargar el calendario",
            ("ics_net", false) => "Couldn't download the calendar",
            ("ics_http", true) => return format!("El enlace del calendario falló ({n})"),
            ("ics_http", false) => return format!("The calendar link failed ({n})"),
            ("ics_parse", true) => "El enlace no es un calendario",
            ("ics_parse", false) => "The link isn't a calendar",
            ("graph_client", true) => "Falta el Client ID de Microsoft 365",
            ("graph_client", false) => "Microsoft 365 needs a client ID",
            ("graph_signin", true) => "Inicia sesión en Microsoft 365",
            ("graph_signin", false) => "Sign in to Microsoft 365",
            ("graph_net", true) => "Sin conexión con Microsoft 365",
            ("graph_net", false) => "Couldn't reach Microsoft 365",
            ("graph_http" | "graph_error", true) => return format!("Error de Microsoft 365 {n}").trim().to_string(),
            ("graph_http" | "graph_error", false) => return format!("Microsoft 365 error {n}").trim().to_string(),
            _ => return code.to_string(),
        };
        s.to_string()
    }

    /// "in 12 min", "at 15:30", "tomorrow 9:00".
    fn when(&self, m: &Meeting, now: i64, today_end: i64) -> String {
        let mins = (m.start - now + 59).div_euclid(60);
        if mins <= 0 {
            self.t("now", "ahora").to_string()
        } else if mins < 60 {
            format!("{} {mins} min", self.t("in", "en"))
        } else if m.start < today_end {
            format!("{} {}", self.t("at", "a las"), self.time(m.start))
        } else {
            format!("{} {}", self.t("tomorrow", "mañana"), self.time(m.start))
        }
    }

    /// Now, or the preview's sample moment.
    fn now(&self) -> i64 {
        self.demo.unwrap_or_else(agenda::now)
    }

    fn build(&mut self) {
        let now = self.now();
        let (today, tomorrow, after) = days(now);
        let empty = Vec::new();
        let list = self.agenda.as_ref().map_or(&empty, |a| &a.meetings);
        let counts = |m: &&Meeting| !m.all_day && (self.o.show_free || !m.free);
        // The one on now (the latest started), and the next one.
        let current = list.iter().filter(counts).filter(|m| m.start <= now && now < m.end).max_by_key(|m| m.start);
        let next = list.iter().filter(counts).find(|m| m.start > now);
        let ahead = next.filter(|m| m.start - now <= self.o.ahead * 3600);
        let soon = |m: &Meeting| m.start - now <= self.o.soon * 60;
        // In a call: the meeting on now, or one starting within the lobby's time.
        let joined = if self.call.is_empty() { None } else { current.or(next.filter(|m| m.start - now <= JOIN_EARLY)) };
        let (state, title, sub, progress, join): (State, String, String, f32, Option<&Meeting>) = if self.o.sources.is_empty() {
            (State::Problem, self.t("Meetings", "Reuniones").into(), self.t("Pick a calendar", "Elige un calendario").into(), -1.0, None)
        } else if let Some(m) = joined {
            let inside = self.t("In the meeting", "En la reunión");
            let (sub, p) = if m.start <= now {
                let left = (m.end - now + 59).div_euclid(60);
                let p = ((now - m.start) as f32 / (m.end - m.start).max(1) as f32).clamp(0.0, 1.0);
                (if self.es { format!("{inside} · quedan {left} min") } else { format!("{inside} · {left} min left") }, p)
            } else {
                (inside.to_string(), -1.0)
            };
            (State::In, self.title(m), sub, p, Some(m))
        } else if let Some(m) = current {
            let left = (m.end - now + 59).div_euclid(60);
            let sub = if self.es { format!("quedan {left} min") } else { format!("{left} min left") };
            let p = ((now - m.start) as f32 / (m.end - m.start).max(1) as f32).clamp(0.0, 1.0);
            let st = if self.o.soon > 0 && now - m.start < JUST_STARTED { State::Soon } else { State::Now };
            // A next one about to start takes the click once this one is nearly over.
            let join = match next {
                Some(n) if n.start - now <= JOIN_EARLY && !n.join.is_empty() && m.end - now <= JOIN_EARLY => Some(n),
                _ => Some(m),
            };
            (st, self.title(m), sub, p, join)
        } else if let Some(m) = ahead.or(next.filter(|_| self.o.idle == "next")) {
            let st = if self.o.soon > 0 && soon(m) { State::Soon } else { State::Next };
            (st, self.title(m), self.when(m, now, tomorrow), -1.0, Some(m).filter(|m| m.start - now <= JOIN_EARLY))
        } else if let Some((_, e)) = self.agenda.as_ref().filter(|a| a.meetings.is_empty()).and_then(|a| a.errors.first()) {
            (State::Problem, self.t("Meetings", "Reuniones").into(), self.error(e), -1.0, None)
        } else if self.agenda.is_none() || self.o.idle == "hide" {
            (State::Idle, String::new(), String::new(), -1.0, None)
        } else {
            let sub = match next {
                Some(m) if m.start < tomorrow => format!("{} {}", self.t("until", "hasta las"), self.time(m.start)),
                Some(m) => self.when(m, now, tomorrow),
                None => self.t("No more meetings", "Sin más reuniones").into(),
            };
            (State::Idle, self.t("Free", "Libre").into(), sub, -1.0, None)
        };
        self.now_join = join.filter(|m| !m.join.is_empty()).map(|m| m.join.clone());
        // The texts as the layout puts them: (first, second, first's width, both's width).
        let (a, b, aw, tw) = match self.o.layout {
            1 => {
                let b = if sub.is_empty() { String::new() } else { format!(" · {sub}") };
                let aw = text_w(&title, self.tf, 600);
                let tw = aw + if b.is_empty() { 0.0 } else { text_w(&b, self.tf, 400) };
                (title.clone(), b, aw, tw)
            }
            2 => {
                let one = if matches!(state, State::Now | State::Soon | State::Next | State::In) && !sub.is_empty() { sub.clone() } else { title.clone() };
                let tw = text_w(&one, self.tf, 600);
                (one, String::new(), tw, tw)
            }
            _ => {
                let aw = text_w(&title, self.tf, 600);
                (title.clone(), sub.clone(), aw, aw.max(text_w(&sub, self.tf, 400)))
            }
        };
        let icon = if self.o.show_icon { self.icon } else { 0.0 };
        let tx = PAD + if icon > 0.0 { icon + GAP } else { 0.0 };
        let w = if title.is_empty() { 0.0 } else { tx + tw + PAD };
        let progress = if self.o.progress { progress } else { -1.0 };
        let h = self.h;
        let (y0, lh, bar_y) = stack(h, self.tf, if self.o.layout == 0 && !b.is_empty() { 2 } else { 1 }, progress >= 0.0);
        let n = [
            icon,
            self.tf,
            self.tf,
            tx,
            tw,
            state as i32 as f32,
            progress,
            PAD,
            self.now_join.is_some() as u8 as f32,
            self.o.layout as f32,
            aw,
            y0,
            lh,
            bar_y,
            (icon * 0.55).round(),
            ((h - icon) / 2.0).round(),
        ];
        self.view = data(w, &[&a, &b], &n);
        let pop = self.pop_of(now, today, tomorrow, after);
        (self.pop, self.links) = pop.map_or((None, Vec::new()), |(p, l)| (Some(p), l));
    }

    /// The popover: today, tomorrow (option), each meeting with its times, location and Join. The
    /// days (and the errors) are its sections: too tall in one column, tomorrow goes beside today
    /// (cols.rs `flow`; built here, not in `pop`, from data that changes rarely).
    fn pop_of(&self, now: i64, today: i64, tomorrow: i64, after: i64) -> Option<(PopView, Vec<String>)> {
        let a = self.agenda.as_ref()?;
        let (pw, two) = split(POP_W, self.o.tomorrow);
        let join_label = self.t("Join", "Unirse").to_string();
        let mut texts: Vec<String> = vec![join_label];
        let mut nums: Vec<f32> = vec![pw, 0.0];
        let mut links = Vec::new();
        let mut y = 0.0f32;
        let mut row = |texts: &mut Vec<String>, nums: &mut Vec<f32>, s: [String; 4], kind: f32, state: f32, link: &str, progress: f32, h: f32| {
            texts.extend(s);
            nums.extend([kind, state, f32::from(u8::from(!link.is_empty())), progress, y, 0.0]);
            links.push(link.to_string());
            y += h;
        };
        // Rows so far (6 numbers each, after the first 2).
        let count = |nums: &Vec<f32>| (nums.len() - 2) / 6;
        // Each section's first row: the days, then the errors.
        let mut blocks: Vec<usize> = Vec::new();
        let days: Vec<(&str, i64, i64)> = [(self.t("Today", "Hoy"), today, tomorrow), (self.t("Tomorrow", "Mañana"), tomorrow, after)].into_iter().take(if self.o.tomorrow { 2 } else { 1 }).collect();
        for (label, from, to) in days {
            blocks.push(count(&nums));
            row(&mut texts, &mut nums, [label.to_string(), String::new(), String::new(), String::new()], 0.0, 0.0, "", -1.0, HEAD_H);
            let day: Vec<&Meeting> = a.meetings.iter().filter(|m| m.start < to && m.end > from && (self.o.past || m.end > now || m.all_day)).collect();
            if day.is_empty() {
                let none = if from == today { self.t("No more meetings today", "No quedan reuniones hoy") } else { self.t("No meetings", "Sin reuniones") };
                row(&mut texts, &mut nums, [none.to_string(), String::new(), String::new(), String::new()], 2.0, 0.0, "", -1.0, NOTE_H);
            }
            for m in day.iter().take(MAX_ROWS) {
                let (t1, t2) = if m.all_day { (self.t("All day", "Todo el día").to_string(), String::new()) } else { (self.time(m.start), self.time(m.end)) };
                let sub = if self.o.location && !m.location.is_empty() && m.location != m.join { m.location.clone() } else { String::new() };
                let on = m.start <= now && now < m.end && !m.all_day;
                let state = if on { 1.0 } else if m.end <= now { 2.0 } else if m.free { 3.0 } else { 0.0 };
                let p = if on { (now - m.start) as f32 / (m.end - m.start).max(1) as f32 } else { -1.0 };
                row(&mut texts, &mut nums, [t1, t2, self.title(m), sub], 1.0, state, &m.join, p, ROW_H);
            }
            if day.len() > MAX_ROWS {
                let more = if self.es { format!("y {} más", day.len() - MAX_ROWS) } else { format!("and {} more", day.len() - MAX_ROWS) };
                row(&mut texts, &mut nums, [more, String::new(), String::new(), String::new()], 2.0, 0.0, "", -1.0, NOTE_H);
            }
        }
        blocks.push(count(&nums));
        for (src, e) in &a.errors {
            let name = match src.as_str() {
                "outlook" => "Outlook",
                "ics" => "iCal",
                "graph" => "Microsoft 365",
                s => s,
            };
            row(&mut texts, &mut nums, [format!("{name}: {}", self.error(e)), String::new(), String::new(), String::new()], 3.0, 0.0, "", -1.0, NOTE_H);
        }
        // The sections in one column or two: each row moves with its section.
        let rows = count(&nums);
        blocks.push(rows);
        let tops: Vec<f32> = blocks.iter().map(|&r| if r < rows { nums[2 + r * 6 + 4] } else { y }).collect();
        let secs: Vec<Sec> = blocks.windows(2).enumerate().map(|(k, b)| Sec::new(b[1] > b[0], pw, tops[k + 1] - tops[k], 0.0)).collect();
        let f = flow(&secs, tallest(MAX_H), two);
        for (k, b) in blocks.windows(2).enumerate() {
            for r in b[0]..b[1] {
                let i = 2 + r * 6;
                (nums[i + 4], nums[i + 5]) = (f.at[k].y + nums[i + 4] - tops[k], f.at[k].x);
            }
        }
        nums[1] = links.len() as f32;
        let refs: Vec<&str> = texts.iter().map(String::as_str).collect();
        Some((PopView { d: data(0.0, &refs, &nums), w: f.w, h: high(f.h) }, links))
    }
}

/// The calendar's tile: its own size (12 to 40 px), else the media card's cover (0.82 of the
/// widgets' scale `i`), so it matches the cover and the AI widget's ring beside it.
fn icon_size(own: f32, i: f32) -> f32 {
    if own >= 12.0 { own.min(40.0) } else { (i * 0.82).round() }
}

/// The card's text, as the media card stacks its own: `lines` lines of `fs` px text (1.25 line
/// height), and a 3 px progress line 3 px under them (`bar`), centred as one block in a card `h`
/// tall, raised by the first line's top half-leading (its ink starts that far into its box, while
/// the bar's bottom is its edge). Returns (first line's top, line height, progress line's top).
fn stack(h: f32, fs: f32, lines: u8, bar: bool) -> (f32, f32, f32) {
    let lh = fs * 1.25;
    let text = lines as f32 * lh;
    let total = text + if bar { 6.0 } else { 0.0 };
    let y0 = h / 2.0 - total / 2.0 - (lh - fs) / 2.0;
    (y0, lh, y0 + text + 3.0)
}

/// Leading tags in brackets off a title ("(ACME) Review", "[EXT] - Sync" → "Review", "Sync"), with
/// the separators after them. A title that's only tags stays as it is.
fn strip_tags(s: &str) -> &str {
    let mut t = s.trim();
    loop {
        let close = match t.chars().next() {
            Some('(') => ')',
            Some('[') => ']',
            _ => break,
        };
        let Some(end) = t.find(close).filter(|&e| e <= 24) else { break };
        let rest = t[end + 1..].trim_start_matches([' ', '-', ':', '|', '–', '·']);
        if rest.is_empty() {
            break;
        }
        t = rest;
    }
    t
}

fn elide(s: &str, max: usize) -> String {
    if s.chars().count() <= max { s.to_string() } else { format!("{}…", s.chars().take(max.saturating_sub(1)).collect::<String>().trim_end()) }
}

/// Local midnights: the day of `now`, the next and the one after (unix seconds).
fn days(now: i64) -> (i64, i64, i64) {
    let Some(tz) = Tz::local() else {
        let d = now.div_euclid(86_400) * 86_400;
        return (d, d + 86_400, d + 2 * 86_400);
    };
    let p = tz.parts(now);
    let day = days_from_civil(p.y, p.mo, p.d);
    let at = |k: i64| {
        let (y, m, d) = civil_from_days(day + k);
        tz.utc(y, m, d, 0)
    };
    (at(0), at(1), at(2))
}

/// What the calendars are asked for: today and tomorrow.
fn window() -> (i64, i64) {
    let (today, _, after) = days(agenda::now());
    (today, after)
}

/// When `next_wake` must come back for the calendars: while a reading is out, only when it
/// counts as hung (`read_at` stays old until it's delivered, so `read_at + REFRESH` would be past
/// and the loop would spin); otherwise `REFRESH` after the last reading, while the card is seen.
fn refresh_at(read_at: Option<Instant>, asked: Option<Instant>, seen: bool, any: bool) -> Option<Instant> {
    if !any {
        return None;
    }
    match asked {
        Some(t) => Some(t + HUNG),
        None => read_at.map(|t| t + REFRESH).filter(|_| seen),
    }
}

impl Widget for AgendaW {
    fn configure(&mut self, inst: &WidgetInstance, s: &Settings) {
        let mut o = Opts::parse(&inst.opts);
        if self.demo.is_some() {
            o.sources = vec!["outlook".into()]; // a calendar, so the card isn't "Pick a calendar"
        }
        let refetch = o.sources != self.o.sources || o.client != self.o.client || o.tenant != self.o.tenant;
        self.o = o;
        self.id = inst.id.clone();
        self.es = is_es(&s.lang);
        self.loc = crate::lang::locale(self.es).encode_utf16().chain([0]).collect();
        let i = scale(s);
        self.i = i;
        self.h = super::card_h(s);
        if self.o.layout == 0 && super::slim(s) {
            self.o.layout = 1; // one line
        }
        self.icon = icon_size(self.o.icon_size, i).min(self.h - 4.0);
        // Both lines one size, the media card's (its `fs`).
        self.tf = if self.o.text_size >= 9.0 { self.o.text_size } else { super::text_px(i) };
        // As much as fits the bar.
        self.tf = self.tf.min((self.h - 6.0) / if self.o.layout == 0 { 2.5 } else { 1.25 });
        if let Some(now) = self.demo {
            self.agenda = Some(sample(self.es, now));
            self.build();
            return;
        }
        // Who captures from a microphone: pushed by the sound thread (`Event::Sound`).
        volume::watch();
        if refetch {
            self.agenda = None;
            self.asked = None;
            self.read_at = None;
        }
        if self.read_at.is_none() {
            self.fetch(); // no-op while a reading is out
        }
        self.build();
    }

    fn view(&self) -> WData {
        self.view.clone()
    }

    fn on_event(&mut self, ev: &Event) -> bool {
        let Event::Sound(n) = ev else { return false };
        if n.mic_apps == self.call {
            return false;
        }
        self.call = n.mic_apps.clone();
        self.build();
        true
    }

    fn next_wake(&self) -> Option<Instant> {
        let refresh = refresh_at(self.read_at, self.asked, self.seen, !self.o.sources.is_empty());
        [self.inbox.due(), Some(self.tick), refresh].into_iter().flatten().min()
    }

    fn on_wake(&mut self) -> bool {
        if let Some(a) = self.inbox.take() {
            self.agenda = Some(a);
            self.asked = None;
            self.read_at = Some(Instant::now());
        }
        // A reading out for too long is given up on; asked again below while the card is seen.
        if self.asked.is_some_and(|t| t.elapsed() >= HUNG) {
            self.asked = None;
        }
        // Due again, or the first reading hung (never in the preview: it has its sample agenda).
        let due = match self.read_at {
            Some(t) => t.elapsed() >= REFRESH,
            None => self.agenda.is_none(),
        };
        if self.seen && self.asked.is_none() && due {
            self.fetch();
        }
        // Wake again just after the next minute starts.
        let into = agenda::now().rem_euclid(60) as u64;
        self.tick = Instant::now() + Duration::from_millis((60 - into) * 1000 + 50);
        self.build();
        true
    }

    fn input(&mut self, ev: WIn) -> bool {
        match ev {
            WIn::Move(..) if !self.hovered => {
                self.hovered = true;
                if self.read_at.is_none_or(|t| t.elapsed() >= STALE) {
                    self.fetch();
                }
                false
            }
            WIn::Leave => {
                self.hovered = false;
                false
            }
            WIn::Up(Button::Left, ..) => {
                if self.o.click_join
                    && let Some(url) = &self.now_join
                {
                    agenda::open_join(url);
                } else if self.o.sources.is_empty() || self.agenda.as_ref().is_some_and(|a| !a.errors.is_empty() && a.meetings.is_empty()) {
                    crate::settings_proc::open_settings_at(Some("widgets"), Some(self.id.as_str()));
                }
                false
            }
            _ => false,
        }
    }

    fn pop(&self, _room: &super::Room) -> Option<PopView> {
        if block().is_some() {
            let now = self.now();
            let (today, tomorrow, after) = days(now);
            return self.pop_of(now, today, tomorrow, after).map(|p| p.0);
        }
        self.pop.as_ref().map(|p| PopView { d: p.d.clone(), w: p.w, h: p.h })
    }

    fn pop_action(&mut self, id: &str, v: f32) -> bool {
        if id == "join"
            && let Some(url) = self.links.get(v as usize).filter(|u| !u.is_empty())
        {
            agenda::open_join(url);
        }
        false
    }

    fn seen(&mut self, on: bool) {
        self.seen = on;
        if on && self.read_at.is_none_or(|t| t.elapsed() >= REFRESH) {
            self.fetch();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_and_elide() {
        let o = Opts::default();
        assert_eq!((o.sources.as_slice(), o.ahead, o.soon, o.idle.as_str()), (&["outlook".to_string()][..], 8, 10, "free"));
        assert!(o.titles && o.click_join && o.tomorrow);
        // The old "Highlight" switch, off: never highlight.
        assert_eq!(Opts::parse(&serde_json::json!({"alert": false, "soon": 20})).soon, 0);
        assert_eq!(Opts::parse(&serde_json::json!({"alert": true, "soon": 20})).soon, 20);
        assert_eq!(elide("Daily standup", 40), "Daily standup");
        assert_eq!(elide("Planificación trimestral", 10), "Planifica…");
        assert!(o.show_icon && o.progress && o.clean && o.layout == 0 && o.icon_size == 0.0);
    }

    #[test]
    fn refresh_never_past_while_reading() {
        let old = Instant::now();
        let now = old + REFRESH + Duration::from_secs(30);
        // Read long ago and a reading is out: wait for it (or for it to count as hung), not "now".
        assert_eq!(refresh_at(Some(old), Some(now), true, true), Some(now + HUNG));
        // Nothing out: the next reading REFRESH after the last one, only while seen.
        assert_eq!(refresh_at(Some(old), None, true, true), Some(old + REFRESH));
        assert_eq!(refresh_at(Some(old), None, false, true), None);
        // No calendar picked: nothing to read.
        assert_eq!(refresh_at(Some(old), Some(now), true, false), None);
    }

    #[test]
    fn tags() {
        assert_eq!(strip_tags("(ACME) Weekly review"), "Weekly review");
        assert_eq!(strip_tags("[EXT] - [Ventas] Sync"), "Sync");
        assert_eq!(strip_tags("(Solo etiqueta)"), "(Solo etiqueta)");
        assert_eq!(strip_tags("Daily (equipo)"), "Daily (equipo)");
        assert_eq!(strip_tags("(una etiqueta demasiado larga para serlo) Algo"), "(una etiqueta demasiado larga para serlo) Algo");
    }

    #[test]
    fn card_stack() {
        // Two 12 px lines and the progress line in a 50 px card: 15 + 15 + 3 + 3 = 36 tall,
        // centred (top 7), raised 1.5 px by the half-leading; the line 3 px under the text.
        let (y0, lh, bar) = stack(50.0, 12.0, 2, true);
        assert_eq!((y0, lh, bar), (5.5, 15.0, 38.5));
        // One line, no progress line: just centred and raised.
        assert_eq!(stack(50.0, 12.0, 1, false).0, 16.0);
        // The tile follows the cover (0.82 of the scale); an own size up to 40.
        assert_eq!((icon_size(0.0, 36.0), icon_size(24.0, 36.0), icon_size(60.0, 36.0)), (30.0, 24.0, 40.0));
    }
}
