//! Meetings for the dock's agenda widget, from the calendars the user picks (like the AI widget's
//! providers; several at once are merged):
//! - `outlook`: Outlook on this PC, no sign-in: whatever account it has (Exchange / Microsoft 365,
//!   so Teams meetings too). The classic one through its object model while it runs, else the
//!   new one's offline copy of the mailbox (its WebView2 IndexedDB, read with sources::idb).
//! - `ics`: calendar links (iCalendar): Outlook on the web's "Publish calendar", Google's "Secret
//!   address in iCal format", iCloud, Proton... Kept in Credential Manager (`agenda_ics`, separated
//!   by spaces or lines): such a link is a password to the calendar. Recurrences are expanded here.
//! - `graph`: Microsoft 365 through Microsoft Graph, signed in once with a device code (an app
//!   registration's client id: Z LAG Dock has none of its own). The refresh token is kept in
//!   Credential Manager (`agenda_graph`).
//! Errors come back as short codes (`outlook_closed`, `ics_none`, `graph_signin`...) that the UIs
//! translate; anything else is a raw message. Everything here blocks: worker threads only.
use crate::secrets::{secret_get, secret_set};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use windows::Win32::Foundation::SYSTEMTIME;
use windows::Win32::Globalization::*;
use windows::core::{PCSTR, PCWSTR};

/// One meeting (one occurrence of a recurring one). Times are unix seconds.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Meeting {
    pub title: String,
    pub start: i64,
    pub end: i64,
    pub all_day: bool,
    pub location: String,
    /// The online meeting's link (Teams, Meet, Zoom...), "" when none was found.
    pub join: String,
    /// Shown as free, or declined: listed, but not "the next meeting".
    pub free: bool,
    pub source: &'static str,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Agenda {
    /// Sorted by start, duplicates (the same meeting from two sources) dropped.
    pub meetings: Vec<Meeting>,
    /// (source, error code or message).
    pub errors: Vec<(String, String)>,
}

/// Meetings overlapping [from, to) from each source. `client` / `tenant`: the app registration
/// `graph` signs in with.
pub fn agenda(sources: &[String], from: i64, to: i64, client: &str, tenant: &str) -> Agenda {
    let mut a = Agenda::default();
    for s in sources {
        let r = match s.as_str() {
            "outlook" => outlook(from, to),
            "ics" => ics(from, to),
            "graph" => graph(from, to, client, tenant),
            _ => continue,
        };
        match r {
            Ok(m) => a.meetings.extend(m),
            Err(e) => a.errors.push((s.clone(), e)),
        }
    }
    a.meetings.retain(|m| m.end > from && m.start < to);
    a.meetings.sort_by(|x, y| (x.start, &x.title).cmp(&(y.start, &y.title)));
    a.meetings.dedup_by(|b, a| a.start == b.start && a.end == b.end && a.title.trim() == b.title.trim());
    a
}

pub fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/* ---------------- online meetings ---------------- */

/// Hosts of online meeting links (and their subdomains).
const MEETING_HOSTS: [&str; 12] = [
    "teams.microsoft.com",
    "teams.live.com",
    "meet.google.com",
    "zoom.us",
    "zoom.com",
    "webex.com",
    "meet.jit.si",
    "whereby.com",
    "gotomeeting.com",
    "gotomeet.me",
    "chime.aws",
    "bluejeans.com",
];

/// The first online meeting link in `text` (a location, an invitation's body).
pub fn join_link(text: &str) -> Option<String> {
    let mut rest = text;
    while let Some(i) = rest.find("https://") {
        let tail = &rest[i..];
        let end = tail.find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '\'' | ')' | ']' | '\\' | '|')).unwrap_or(tail.len());
        let url = tail[..end].trim_end_matches(['.', ';', ',']);
        let host = url[8..].split(['/', '?', '#', ':']).next().unwrap_or("").to_ascii_lowercase();
        if MEETING_HOSTS.iter().any(|h| host == *h || host.ends_with(&format!(".{h}"))) {
            return Some(url.to_string());
        }
        rest = &tail[8..];
    }
    None
}

/// Open a meeting link: Teams links straight in the Teams app when it's installed (msteams:),
/// the rest in the browser (Meet, Zoom's page starts its app).
pub fn open_join(url: &str) {
    let target = match url.strip_prefix("https://teams.microsoft.com/") {
        Some(rest) if has_protocol("msteams") => format!("msteams:/{rest}"),
        _ => url.to_string(),
    };
    crate::shell::apps::launch(target);
}

fn has_protocol(scheme: &str) -> bool {
    use windows::Win32::System::Registry::{HKEY_CLASSES_ROOT, RRF_RT_REG_SZ, RegGetValueW};
    let mut size = 0u32;
    let key = windows::core::HSTRING::from(scheme);
    unsafe { RegGetValueW(HKEY_CLASSES_ROOT, &key, windows::core::w!("URL Protocol"), RRF_RT_REG_SZ, None, None, Some(&mut size)).ok().is_ok() }
}

/* ---------------- dates ---------------- */

/// Days since 1970-01-01 of a civil date (Howard Hinnant's algorithm).
pub fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

/// (year, month, day) of days since 1970-01-01.
pub fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// 0 Monday … 6 Sunday (1970-01-01 was a Thursday).
pub fn weekday(days: i64) -> i64 {
    (days + 3).rem_euclid(7)
}

fn days_in_month(y: i64, m: i64) -> i64 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 => 29,
        _ => 28,
    }
}

/// A wall-clock time somewhere.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Parts {
    pub y: i64,
    pub mo: i64,
    pub d: i64,
    pub h: i64,
    pub mi: i64,
    /// 0 Monday … 6 Sunday.
    pub wday: i64,
}

impl Parts {
    pub fn systemtime(&self) -> SYSTEMTIME {
        SYSTEMTIME { wYear: self.y as u16, wMonth: self.mo as u16, wDayOfWeek: ((self.wday + 1) % 7) as u16, wDay: self.d as u16, wHour: self.h as u16, wMinute: self.mi as u16, wSecond: 0, wMilliseconds: 0 }
    }
}

/// A time zone, through the system's ICU (icuin.dll): converts between unix seconds and its
/// wall clock, daylight saving included.
pub struct Tz(*mut *mut c_void);

impl Tz {
    fn open(id: Option<&[u16]>) -> Option<Tz> {
        let mut st = U_ZERO_ERROR;
        let cal = match id {
            Some(w) => unsafe { ucal_open(w.as_ptr(), w.len() as i32, PCSTR::null(), UCAL_GREGORIAN, &mut st) },
            None => unsafe { ucal_open(std::ptr::null(), 0, PCSTR::null(), UCAL_GREGORIAN, &mut st) },
        };
        (st.0 <= 0 && !cal.is_null()).then_some(Tz(cal))
    }

    /// This PC's zone.
    pub fn local() -> Option<Tz> {
        Tz::open(None)
    }

    /// An iCalendar TZID: an IANA name ("Europe/Madrid", also behind a "/mozilla.org/.../"
    /// prefix) or a Windows one ("Romance Standard Time", what Outlook writes). None: unknown.
    pub fn named(id: &str) -> Option<Tz> {
        let id = id.trim().trim_matches('"');
        if id.is_empty() {
            return None;
        }
        let segs: Vec<&str> = id.split('/').filter(|s| !s.is_empty()).collect();
        for k in 0..segs.len() {
            let w: Vec<u16> = segs[k..].join("/").encode_utf16().collect();
            let mut st = U_ZERO_ERROR;
            let mut out = [0u16; 64];
            let mut sys = 0i8;
            unsafe { ucal_getCanonicalTimeZoneID(w.as_ptr(), w.len() as i32, out.as_mut_ptr(), out.len() as i32, &mut sys, &mut st) };
            if st.0 <= 0 && sys != 0 {
                return Tz::open(Some(&w));
            }
        }
        let w: Vec<u16> = id.encode_utf16().collect();
        let mut st = U_ZERO_ERROR;
        let mut out = [0u16; 64];
        let n = unsafe { ucal_getTimeZoneIDForWindowsID(w.as_ptr(), w.len() as i32, PCSTR::null(), out.as_mut_ptr(), out.len() as i32, &mut st) };
        (st.0 <= 0 && n > 0).then(|| Tz::open(Some(&out[..n as usize]))).flatten()
    }

    /// The wall clock here at unix time `t`.
    pub fn parts(&self, t: i64) -> Parts {
        let mut st = U_ZERO_ERROR;
        unsafe { ucal_setMillis(self.0, t as f64 * 1000.0, &mut st) };
        let get = |f: UCalendarDateFields, st: &mut UErrorCode| unsafe { ucal_get(self.0 as *const *const c_void, f, st) } as i64;
        Parts {
            y: get(UCAL_YEAR, &mut st),
            mo: get(UCAL_MONTH, &mut st) + 1,
            d: get(UCAL_DATE, &mut st),
            h: get(UCAL_HOUR_OF_DAY, &mut st),
            mi: get(UCAL_MINUTE, &mut st),
            wday: (get(UCAL_DAY_OF_WEEK, &mut st) + 5) % 7,
        }
    }

    /// Unix time of a wall clock here (`secs`: seconds into the day).
    pub fn utc(&self, y: i64, mo: i64, d: i64, secs: i64) -> i64 {
        let mut st = U_ZERO_ERROR;
        unsafe {
            ucal_clear(self.0);
            ucal_setDateTime(self.0, y as i32, (mo - 1) as i32, d as i32, (secs / 3600) as i32, (secs / 60 % 60) as i32, (secs % 60) as i32, &mut st);
            (ucal_getMillis(self.0 as *const *const c_void, &mut st) / 1000.0).floor() as i64
        }
    }

    /// Midnight starting the day `t` falls on, here.
    pub fn day_start(&self, t: i64) -> i64 {
        let p = self.parts(t);
        self.utc(p.y, p.mo, p.d, 0)
    }
}

impl Drop for Tz {
    fn drop(&mut self) {
        unsafe { ucal_close(self.0) };
    }
}

/* ---------------- iCalendar ---------------- */

struct Prop {
    name: String,
    params: Vec<(String, String)>,
    value: String,
}

impl Prop {
    fn param(&self, k: &str) -> Option<&str> {
        self.params.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str())
    }
}

/// Lines with their continuations (a leading space or tab) joined.
fn unfold(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for raw in text.split('\n') {
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        if (line.starts_with(' ') || line.starts_with('\t'))
            && let Some(last) = out.last_mut()
        {
            last.push_str(&line[1..]);
        } else if !line.is_empty() {
            out.push(line.to_string());
        }
    }
    out
}

/// `s` split at `sep`, except inside double quotes.
fn split_unquoted(s: &str, sep: char) -> Vec<&str> {
    let (mut out, mut start, mut quoted) = (Vec::new(), 0, false);
    for (i, c) in s.char_indices() {
        if c == '"' {
            quoted = !quoted;
        } else if c == sep && !quoted {
            out.push(&s[start..i]);
            start = i + c.len_utf8();
        }
    }
    out.push(&s[start..]);
    out
}

/// `NAME;PARAM=value;...:value`.
fn parse_prop(line: &str) -> Option<Prop> {
    let mut quoted = false;
    let colon = line.char_indices().find(|&(_, c)| {
        if c == '"' {
            quoted = !quoted;
        }
        c == ':' && !quoted
    })?;
    let (head, value) = (&line[..colon.0], &line[colon.0 + 1..]);
    let mut parts = split_unquoted(head, ';').into_iter();
    let name = parts.next()?.trim().to_ascii_uppercase();
    let params = parts.filter_map(|p| p.split_once('=')).map(|(k, v)| (k.trim().to_ascii_uppercase(), v.trim().trim_matches('"').to_string())).collect();
    Some(Prop { name, params, value: value.to_string() })
}

/// A TEXT value: `\n`, `\,`, `\;`, `\\`.
fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match it.next() {
            Some('n' | 'N') => out.push('\n'),
            Some(o) => out.push(o),
            None => {}
        }
    }
    out
}

/// The top-level VEVENTs' properties (alarms and other nested components skipped).
fn vevents(text: &str) -> Vec<Vec<Prop>> {
    let (mut out, mut cur, mut depth) = (Vec::new(), None::<Vec<Prop>>, 0usize);
    for line in unfold(text) {
        let Some(p) = parse_prop(&line) else { continue };
        let (name, val) = (p.name.clone(), p.value.trim().to_ascii_uppercase());
        match name.as_str() {
            "BEGIN" if cur.is_none() => {
                if val == "VEVENT" {
                    cur = Some(Vec::new());
                    depth = 0;
                }
            }
            "BEGIN" => depth += 1,
            "END" if cur.is_some() && depth == 0 => {
                if val == "VEVENT" {
                    out.extend(cur.take());
                }
            }
            "END" if cur.is_some() => depth -= 1,
            _ => {
                if depth == 0
                    && let Some(e) = cur.as_mut()
                {
                    e.push(p);
                }
            }
        }
    }
    out
}

/// A DATE / DATE-TIME value.
#[derive(Clone, Debug, PartialEq)]
enum When {
    /// An all-day date (days since 1970), on this PC's calendar.
    Date(i64),
    /// (day, seconds into it) in UTC.
    Utc(i64, i64),
    /// (day, seconds into it) in a zone (None: floating, this PC's).
    Local(i64, i64, Option<String>),
}

impl When {
    fn day(&self) -> i64 {
        match self {
            When::Date(d) | When::Utc(d, _) | When::Local(d, _, _) => *d,
        }
    }
}

fn parse_dt(v: &str, tzid: Option<&str>) -> Option<When> {
    let v = v.trim();
    let n = |a: usize, b: usize| v.get(a..b)?.parse::<i64>().ok();
    let day = days_from_civil(n(0, 4)?, n(4, 6)?, n(6, 8)?);
    if v.len() == 8 {
        return Some(When::Date(day));
    }
    if v.as_bytes().get(8) != Some(&b'T') {
        return None;
    }
    let tod = n(9, 11)? * 3600 + n(11, 13)? * 60 + n(13, 15).unwrap_or(0);
    Some(if v.ends_with('Z') { When::Utc(day, tod) } else { When::Local(day, tod, tzid.map(str::to_string)) })
}

fn prop_dt(p: &Prop) -> Option<When> {
    parse_dt(&p.value, p.param("TZID"))
}

/// `P1D`, `PT1H30M`, `-PT15M`... in seconds.
fn duration(v: &str) -> Option<i64> {
    let v = v.trim();
    let (neg, v) = match v.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, v.strip_prefix('+').unwrap_or(v)),
    };
    let (mut secs, mut num, mut time) = (0i64, 0i64, false);
    for c in v.strip_prefix('P')?.chars() {
        match c {
            'T' => time = true,
            '0'..='9' => num = num * 10 + (c as i64 - '0' as i64),
            'W' => (secs, num) = (secs + num * 604_800, 0),
            'D' => (secs, num) = (secs + num * 86_400, 0),
            'H' => (secs, num) = (secs + num * 3_600, 0),
            'M' if time => (secs, num) = (secs + num * 60, 0),
            'S' => (secs, num) = (secs + num, 0),
            _ => return None,
        }
    }
    Some(if neg { -secs } else { secs })
}

/// Zones by TZID, opened once per calendar.
struct Zones {
    map: HashMap<String, Option<Tz>>,
    local: Option<Tz>,
}

impl Zones {
    fn new() -> Zones {
        Zones { map: HashMap::new(), local: Tz::local() }
    }

    /// Unix time of a wall clock in zone `tzid` (None or unknown: this PC's).
    fn utc(&mut self, tzid: Option<&str>, day: i64, secs: i64) -> i64 {
        if let Some(id) = tzid
            && !self.map.contains_key(id)
        {
            let z = Tz::named(id);
            self.map.insert(id.to_string(), z);
        }
        let tz = tzid.and_then(|id| self.map.get(id).and_then(Option::as_ref)).or(self.local.as_ref());
        let (y, m, d) = civil_from_days(day);
        match tz {
            Some(tz) => tz.utc(y, m, d, secs),
            None => day * 86_400 + secs,
        }
    }

    fn at(&mut self, w: &When) -> i64 {
        match w {
            When::Date(d) => self.utc(None, *d, 0),
            When::Utc(d, t) => d * 86_400 + t,
            When::Local(d, t, z) => self.utc(z.as_deref(), *d, *t),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Freq {
    Daily,
    Weekly,
    Monthly,
    Yearly,
}

/// An RRULE (the parts calendars use; BYHOUR, BYWEEKNO, BYYEARDAY... are ignored).
#[derive(Clone, Debug, PartialEq)]
struct Rule {
    freq: Freq,
    interval: i64,
    count: Option<i64>,
    until: Option<When>,
    /// (nth, weekday 0 Monday): nth 0 is every such weekday, -1 the last.
    byday: Vec<(i64, i64)>,
    bymonthday: Vec<i64>,
    bymonth: Vec<i64>,
    bysetpos: Vec<i64>,
    wkst: i64,
}

fn weekday_code(s: &str) -> Option<i64> {
    ["MO", "TU", "WE", "TH", "FR", "SA", "SU"].iter().position(|d| s.eq_ignore_ascii_case(d)).map(|i| i as i64)
}

fn parse_rule(v: &str, tzid: Option<&str>) -> Option<Rule> {
    let nums = |s: &str| s.split(',').filter_map(|x| x.trim().parse::<i64>().ok()).collect::<Vec<_>>();
    let mut r = Rule { freq: Freq::Daily, interval: 1, count: None, until: None, byday: vec![], bymonthday: vec![], bymonth: vec![], bysetpos: vec![], wkst: 0 };
    let mut freq = None;
    for part in v.split(';') {
        let Some((k, val)) = part.split_once('=') else { continue };
        let val = val.trim();
        match k.trim().to_ascii_uppercase().as_str() {
            "FREQ" => {
                freq = match val.to_ascii_uppercase().as_str() {
                    "DAILY" => Some(Freq::Daily),
                    "WEEKLY" => Some(Freq::Weekly),
                    "MONTHLY" => Some(Freq::Monthly),
                    "YEARLY" => Some(Freq::Yearly),
                    _ => None, // hourly and finer: not meetings
                }
            }
            "INTERVAL" => r.interval = val.parse().ok().filter(|&n: &i64| n > 0).unwrap_or(1),
            "COUNT" => r.count = val.parse().ok(),
            "UNTIL" => r.until = parse_dt(val, tzid),
            "BYDAY" => {
                r.byday = val
                    .split(',')
                    .filter_map(|d| {
                        let d = d.trim();
                        let (n, w) = d.split_at(d.len().checked_sub(2)?);
                        Some((if n.is_empty() { 0 } else { n.parse().ok()? }, weekday_code(w)?))
                    })
                    .collect()
            }
            "BYMONTHDAY" => r.bymonthday = nums(val),
            "BYMONTH" => r.bymonth = nums(val),
            "BYSETPOS" => r.bysetpos = nums(val),
            "WKST" => r.wkst = weekday_code(val).unwrap_or(0),
            _ => {}
        }
    }
    r.freq = freq?;
    Some(r)
}

/// Safety net: periods walked per rule (a daily meeting since 30 years ago still fits).
const MAX_PERIODS: i64 = 12_000;

/// Days the rule falls on from `d0` (the first occurrence's day), in order, until `emit` says
/// stop or a period starts after `last_day`.
fn occurrences(r: &Rule, d0: i64, last_day: i64, mut emit: impl FnMut(i64) -> bool) {
    let (y0, m0, dom0) = civil_from_days(d0);
    let wd0 = weekday(d0);
    let week0 = d0 - (wd0 - r.wkst).rem_euclid(7);
    let wd_ok = |day: i64| r.byday.is_empty() || r.byday.iter().any(|&(_, w)| w == weekday(day));
    let month_ok = |day: i64| r.bymonth.is_empty() || r.bymonth.contains(&civil_from_days(day).1);
    let mday_ok = |day: i64| {
        let (y, m, d) = civil_from_days(day);
        r.bymonthday.is_empty() || r.bymonthday.iter().any(|&md| md == d || md == d - days_in_month(y, m) - 1)
    };
    // The days of month (y, m) the rule picks.
    let month_days = |y: i64, m: i64| -> Vec<i64> {
        let (n, first) = (days_in_month(y, m), days_from_civil(y, m, 1));
        let mut v = Vec::new();
        if !r.bymonthday.is_empty() {
            for &md in &r.bymonthday {
                let d = if md > 0 { md } else { n + md + 1 };
                if (1..=n).contains(&d) {
                    v.push(first + d - 1);
                }
            }
            v.retain(|&d| wd_ok(d));
        } else if !r.byday.is_empty() {
            for &(nth, w) in &r.byday {
                let all: Vec<i64> = (0..n).map(|i| first + i).filter(|&d| weekday(d) == w).collect();
                let pick = match nth {
                    0 => {
                        v.extend(&all);
                        None
                    }
                    k if k > 0 => all.get(k as usize - 1),
                    k => usize::try_from(all.len() as i64 + k).ok().and_then(|i| all.get(i)),
                };
                v.extend(pick);
            }
        } else if dom0 <= n {
            v.push(first + dom0 - 1);
        }
        v
    };
    for k in 0..MAX_PERIODS {
        let (start, mut days): (i64, Vec<i64>) = match r.freq {
            Freq::Daily => {
                let d = d0 + k * r.interval;
                (d, if wd_ok(d) && month_ok(d) && mday_ok(d) { vec![d] } else { vec![] })
            }
            Freq::Weekly => {
                let ws = week0 + 7 * r.interval * k;
                let mut v: Vec<i64> = if r.byday.is_empty() { vec![ws + (wd0 - r.wkst).rem_euclid(7)] } else { r.byday.iter().map(|&(_, w)| ws + (w - r.wkst).rem_euclid(7)).collect() };
                v.retain(|&d| month_ok(d));
                (ws, v)
            }
            Freq::Monthly => {
                let mi = y0 * 12 + (m0 - 1) + k * r.interval;
                let (y, m) = (mi.div_euclid(12), mi.rem_euclid(12) + 1);
                let first = days_from_civil(y, m, 1);
                (first, if month_ok(first) { month_days(y, m) } else { vec![] })
            }
            Freq::Yearly => {
                let y = y0 + k * r.interval;
                let months = if r.bymonth.is_empty() { vec![m0] } else { r.bymonth.clone() };
                (days_from_civil(y, 1, 1), months.iter().flat_map(|&m| month_days(y, m)).collect())
            }
        };
        if start > last_day {
            return;
        }
        days.sort_unstable();
        days.dedup();
        if !r.bysetpos.is_empty() {
            let n = days.len() as i64;
            days = r.bysetpos.iter().filter_map(|&p| usize::try_from(if p > 0 { p - 1 } else { n + p }).ok().and_then(|i| days.get(i).copied())).collect();
            days.sort_unstable();
        }
        for d in days {
            if d >= d0 && !emit(d) {
                return;
            }
        }
    }
}

/// A VEVENT, read.
struct Ev {
    uid: String,
    start: When,
    /// Length in seconds (all-day: whole days × 86 400).
    len: i64,
    rule: Option<Rule>,
    exdates: Vec<When>,
    rid: Option<When>,
    cancelled: bool,
    /// Title, location, link, free (start / end filled per occurrence).
    m: Meeting,
}

fn read_event(props: &[Prop], source: &'static str, zones: &mut Zones) -> Option<Ev> {
    let get = |n: &str| props.iter().find(|p| p.name == n);
    let text = |n: &str| get(n).map(|p| unescape(&p.value)).unwrap_or_default();
    let start = prop_dt(get("DTSTART")?)?;
    let all_day = matches!(start, When::Date(_));
    let len = match (get("DTEND").and_then(prop_dt), get("DURATION").and_then(|p| duration(&p.value))) {
        (Some(When::Date(e)), _) if all_day => (e - start.day()).max(1) * 86_400,
        (Some(e), _) => {
            let (s, e) = (zones.at(&start), zones.at(&e));
            (e - s).max(0)
        }
        (None, Some(d)) => d.max(0),
        (None, None) if all_day => 86_400,
        (None, None) => 0,
    };
    let tzid = get("DTSTART").and_then(|p| p.param("TZID"));
    let rule = get("RRULE").and_then(|p| parse_rule(&p.value, tzid));
    let exdates = props
        .iter()
        .filter(|p| p.name == "EXDATE")
        .flat_map(|p| p.value.split(',').filter_map(|v| parse_dt(v, p.param("TZID"))).collect::<Vec<_>>())
        .collect();
    let location = text("LOCATION");
    let join = ["X-MICROSOFT-SKYPETEAMSMEETINGURL", "X-GOOGLE-CONFERENCE", "URL", "LOCATION", "DESCRIPTION", "X-ALT-DESC"].iter().find_map(|n| join_link(&text(*n))).unwrap_or_default();
    let busy = text("X-MICROSOFT-CDO-BUSYSTATUS").to_ascii_uppercase();
    let free = text("TRANSP").eq_ignore_ascii_case("TRANSPARENT") || busy == "FREE";
    Some(Ev {
        uid: text("UID"),
        start,
        len,
        rule,
        exdates,
        rid: get("RECURRENCE-ID").and_then(prop_dt),
        cancelled: text("STATUS").eq_ignore_ascii_case("CANCELLED"),
        m: Meeting { title: text("SUMMARY").trim().to_string(), start: 0, end: 0, all_day, location: location.trim().to_string(), join, free, source },
    })
}

/// The meetings of an iCalendar text overlapping [from, to), recurrences expanded.
pub fn parse_ics(text: &str, from: i64, to: i64, source: &'static str) -> Vec<Meeting> {
    let mut zones = Zones::new();
    let evs: Vec<Ev> = vevents(text).iter().filter_map(|p| read_event(p, source, &mut zones)).collect();
    // Occurrences moved or cancelled one by one (RECURRENCE-ID): (uid, original start).
    let moved: Vec<(String, i64)> = evs.iter().filter_map(|e| Some((e.uid.clone(), zones.at(e.rid.as_ref()?)))).collect();
    let last_day = to.div_euclid(86_400) + 2;
    let mut out = Vec::new();
    for e in &evs {
        let one = |zones: &mut Zones, w: &When| -> (i64, i64) {
            let s = zones.at(w);
            // All-day: to the next local midnight(s), not a fixed 24 h (daylight saving days).
            let end = match w {
                When::Date(d) => zones.utc(None, d + e.len / 86_400, 0),
                _ => s + e.len,
            };
            (s, end)
        };
        let rule = match (&e.rule, &e.rid) {
            (Some(r), None) => r,
            _ => {
                let (s, end) = one(&mut zones, &e.start);
                if !e.cancelled && end > from && s < to {
                    out.push(Meeting { start: s, end, ..e.m.clone() });
                }
                continue;
            }
        };
        if e.cancelled {
            continue;
        }
        let until = rule.until.as_ref().map(|u| match u {
            When::Date(d) => zones.utc(None, d + 1, 0) - 1, // the whole last day
            w => zones.at(w),
        });
        let ex: Vec<i64> = e.exdates.iter().map(|w| zones.at(w)).collect();
        let mut n = 0;
        occurrences(rule, e.start.day(), last_day, |day| {
            let w = match &e.start {
                When::Date(_) => When::Date(day),
                When::Utc(_, t) => When::Utc(day, *t),
                When::Local(_, t, z) => When::Local(day, *t, z.clone()),
            };
            let (s, end) = one(&mut zones, &w);
            if until.is_some_and(|u| s > u) || s >= to {
                return false;
            }
            n += 1;
            if rule.count.is_some_and(|c| n > c) {
                return false;
            }
            if end > from && !ex.contains(&s) && !moved.iter().any(|(u, r)| *r == s && *u == e.uid) {
                out.push(Meeting { start: s, end, ..e.m.clone() });
            }
            true
        });
    }
    out
}

/// A text fetched this recently is reused (two widgets, Settings' test).
static ICS_CACHE: Mutex<Option<HashMap<String, (Instant, String)>>> = Mutex::new(None);
const ICS_TTL: Duration = Duration::from_secs(240);

fn ics(from: i64, to: i64) -> Result<Vec<Meeting>, String> {
    let urls = secret_get("agenda_ics").ok_or("ics_none")?;
    let (mut all, mut err) = (Vec::new(), None);
    for url in urls.split_whitespace() {
        let url = match url.strip_prefix("webcal://") {
            Some(r) => format!("https://{r}"),
            None => url.to_string(),
        };
        match fetch_text(&url) {
            Ok(t) if t.contains("BEGIN:VCALENDAR") => all.extend(parse_ics(&t, from, to, "ics")),
            Ok(_) => err = Some("ics_parse".to_string()),
            Err(e) => err = Some(e),
        }
    }
    match err {
        Some(e) if all.is_empty() => Err(e),
        _ => Ok(all),
    }
}

fn fetch_text(url: &str) -> Result<String, String> {
    if let Some((at, t)) = ICS_CACHE.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default().get(url)
        && at.elapsed() < ICS_TTL
    {
        return Ok(t.clone());
    }
    let text = ureq::get(url)
        .header("User-Agent", "Z LAG Dock")
        .call()
        .map_err(|e| match e {
            ureq::Error::StatusCode(c) => format!("ics_http:{c}"),
            _ => "ics_net".to_string(),
        })?
        .body_mut()
        .read_to_string()
        .map_err(|_| "ics_net".to_string())?;
    ICS_CACHE.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default().insert(url.to_string(), (Instant::now(), text.clone()));
    Ok(text)
}

/* ---------------- classic Outlook ---------------- */

mod com {
    //! Late-bound IDispatch calls (Outlook's object model has no type library to bind to here).
    use windows::Win32::System::Com::{DISPATCH_FLAGS, DISPATCH_METHOD, DISPATCH_PROPERTYGET, DISPATCH_PROPERTYPUT, DISPPARAMS, IDispatch};
    use windows::Win32::System::Ole::DISPID_PROPERTYPUT;
    use windows::Win32::System::Variant::{VAR_CHANGE_FLAGS, VARIANT, VT_R8, VariantChangeType};
    use windows::core::{GUID, HSTRING, IUnknown, Interface, PCWSTR};

    const LOCALE_USER_DEFAULT: u32 = 0x0400;

    fn invoke(d: &IDispatch, name: &str, flags: DISPATCH_FLAGS, args: &[VARIANT]) -> Result<VARIANT, String> {
        let wname = HSTRING::from(name);
        let names = [PCWSTR(wname.as_ptr())];
        let mut id = 0i32;
        unsafe { d.GetIDsOfNames(&GUID::zeroed(), names.as_ptr(), 1, LOCALE_USER_DEFAULT, &mut id) }.map_err(|e| e.message())?;
        // Arguments go in reverse order; a property put names its value DISPID_PROPERTYPUT.
        let mut rev: Vec<VARIANT> = args.iter().rev().cloned().collect();
        let mut named = DISPID_PROPERTYPUT;
        let put = flags == DISPATCH_PROPERTYPUT;
        let params = DISPPARAMS {
            rgvarg: if rev.is_empty() { std::ptr::null_mut() } else { rev.as_mut_ptr() },
            rgdispidNamedArgs: if put { &mut named } else { std::ptr::null_mut() },
            cArgs: rev.len() as u32,
            cNamedArgs: u32::from(put),
        };
        let mut out = VARIANT::default();
        unsafe { d.Invoke(id, &GUID::zeroed(), LOCALE_USER_DEFAULT, flags, &params, Some(&mut out), None, None) }.map_err(|e| e.message())?;
        Ok(out)
    }

    pub fn get(d: &IDispatch, name: &str) -> Result<VARIANT, String> {
        invoke(d, name, DISPATCH_PROPERTYGET, &[])
    }

    pub fn call(d: &IDispatch, name: &str, args: &[VARIANT]) -> Result<VARIANT, String> {
        invoke(d, name, DISPATCH_METHOD, args)
    }

    pub fn put(d: &IDispatch, name: &str, v: VARIANT) -> Result<(), String> {
        invoke(d, name, DISPATCH_PROPERTYPUT, &[v]).map(|_| ())
    }

    /// The object in a VARIANT (Err for Nothing / empty).
    pub fn object(v: &VARIANT) -> Result<IDispatch, String> {
        IUnknown::try_from(v).and_then(|u| u.cast::<IDispatch>()).map_err(|e| e.message())
    }

    pub fn text(d: &IDispatch, name: &str) -> String {
        get(d, name).ok().and_then(|v| windows::core::BSTR::try_from(&v).ok()).map(|b| b.to_string()).unwrap_or_default()
    }

    pub fn int(d: &IDispatch, name: &str) -> i32 {
        get(d, name).ok().and_then(|v| i32::try_from(&v).ok()).unwrap_or(0)
    }

    pub fn flag(d: &IDispatch, name: &str) -> bool {
        get(d, name).ok().and_then(|v| bool::try_from(&v).ok()).unwrap_or(false)
    }

    /// An OLE date (days since 1899-12-30) as unix seconds.
    pub fn date(d: &IDispatch, name: &str) -> Option<i64> {
        let v = get(d, name).ok()?;
        let mut r = VARIANT::default();
        unsafe { VariantChangeType(&mut r, &v, VAR_CHANGE_FLAGS(0), VT_R8) }.ok()?;
        let days = f64::try_from(&r).ok()?;
        Some(((days - 25_569.0) * 86_400.0).round() as i64)
    }
}

/// Outlook's own Teams link on an appointment (the Teams add-in writes it there).
const TEAMS_URL_PROP: &str = "http://schemas.microsoft.com/mapi/string/{00020329-0000-0000-C000-000000000046}/SkypeTeamsMeetingUrl";

/// Outlook on this PC: the classic one while it runs, else the new one's offline copy.
fn outlook(from: i64, to: i64) -> Result<Vec<Meeting>, String> {
    match classic_outlook(from, to) {
        Err(e) if e == "outlook_closed" || e == "outlook_missing" => new_outlook(from, to).unwrap_or(Err(e)),
        r => r,
    }
}

/// The running classic Outlook's calendar. Never starts Outlook (that would pop up its profile,
/// its sign-in...): closed, it's the `outlook_closed` error until it runs again.
fn classic_outlook(from: i64, to: i64) -> Result<Vec<Meeting>, String> {
    use windows::Win32::System::Com::{CLSCTX_LOCAL_SERVER, CLSIDFromProgID, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, IDispatch};
    use windows::Win32::System::Ole::GetActiveObject;
    use windows::Win32::System::Variant::VARIANT;
    use windows::Win32::UI::WindowsAndMessaging::FindWindowW;
    use windows::core::{IUnknown, Interface, PCWSTR, w};
    unsafe { _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let clsid = unsafe { CLSIDFromProgID(w!("Outlook.Application")) }.map_err(|_| "outlook_missing".to_string())?;
    let mut unk: Option<IUnknown> = None;
    let app: IDispatch = match unsafe { GetActiveObject(&clsid, None, &mut unk) }.ok().and(unk) {
        Some(u) => u.cast().map_err(|e| e.message())?,
        None => {
            // Not in the Running Object Table, yet maybe running: Office apps only register there
            // once their window has lost focus (KB 238975), and an Outlook started at sign-in or
            // minimized to the notification area can go a long time without doing it. Outlook is
            // a single-instance server, so while its main window (class rctrl_renwnd32, there
            // even when hidden) exists, asking COM for one hands back the running Outlook.
            if unsafe { FindWindowW(w!("rctrl_renwnd32"), PCWSTR::null()) }.is_err() {
                return Err("outlook_closed".into());
            }
            unsafe { CoCreateInstance(&clsid, None, CLSCTX_LOCAL_SERVER) }.map_err(|_| "outlook_closed".to_string())?
        }
    };
    let ns = com::object(&com::call(&app, "GetNamespace", &[VARIANT::from("MAPI")])?)?;
    let folder = com::object(&com::call(&ns, "GetDefaultFolder", &[VARIANT::from(9i32)])?)?; // olFolderCalendar
    let items = com::object(&com::get(&folder, "Items")?)?;
    // Recurrences expanded by Outlook: sort by start, then IncludeRecurrences, then Restrict (that order).
    com::call(&items, "Sort", &[VARIANT::from("[Start]")])?;
    com::put(&items, "IncludeRecurrences", VARIANT::from(true))?;
    let filter = format!("[Start] < '{}' AND [End] > '{}'", jet_date(to), jet_date(from));
    let found = com::object(&com::call(&items, "Restrict", &[VARIANT::from(filter.as_str())])?)?;
    let mut out = Vec::new();
    // With recurrences, Count is meaningless: walk GetFirst / GetNext until Nothing.
    let mut next = com::call(&found, "GetFirst", &[]);
    for _ in 0..300 {
        let Ok(it) = next.as_ref().map_err(|e| e.clone()).and_then(com::object) else { break };
        if let Some(m) = outlook_item(&it)
            && m.end > from
            && m.start < to
        {
            out.push(m);
        }
        next = com::call(&found, "GetNext", &[]);
    }
    Ok(out)
}

/* ---------------- the new Outlook ---------------- */

/// The new Outlook (olk.exe) is a web app in WebView2 with no object model, but it keeps an
/// offline copy of the mailbox in its IndexedDB (on by default: Settings › General › Offline):
/// one `owa-offline-data-<mailbox>` database per account, whose `events` store holds every
/// occurrence (recurrences already expanded) from some weeks back to some weeks ahead, kept up
/// to date while it runs. Read with sources::idb, only again when its files change.
const OLK_DB: &str = r"Microsoft\Olk\EBWebView\Default\IndexedDB\https_outlook.office.com_0.indexeddb.leveldb";
/// A copy this old with the new Outlook closed is left alone (it may be one that's not used any
/// more, after going back to the classic one).
const OLK_STALE: Duration = Duration::from_secs(24 * 3600);

/// The files' names, sizes and times: the copy only changed if this did.
type OlkStamp = Vec<(std::ffi::OsString, u64, SystemTime)>;
static OLK_CACHE: Mutex<Option<(OlkStamp, Vec<Meeting>)>> = Mutex::new(None);

/// None: no new Outlook to read (never used here, or an old copy and it's closed).
fn new_outlook(from: i64, to: i64) -> Option<Result<Vec<Meeting>, String>> {
    let dir = std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join(OLK_DB);
    let stamp = || -> std::io::Result<OlkStamp> {
        let mut v = Vec::new();
        for e in std::fs::read_dir(&dir)? {
            let e = e?;
            let m = e.metadata()?;
            v.push((e.file_name(), m.len(), m.modified()?));
        }
        v.sort();
        Ok(v)
    };
    let st = stamp().ok()?;
    let newest = st.iter().map(|f| f.2).max()?;
    if newest.elapsed().is_ok_and(|age| age > OLK_STALE) && !new_outlook_running() {
        return None;
    }
    let mut cache = OLK_CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let hit = cache.as_ref().filter(|(s, _)| *s == st).map(|(_, m)| m.clone());
    let all = match hit {
        Some(m) => m,
        None => {
            // A compaction can delete a file between listing and reading it: once more.
            let read = || crate::sources::idb::read_store(&dir, "owa-offline-data-", "events");
            match read().or_else(|_| read()) {
                Ok(Some(recs)) => {
                    let m: Vec<Meeting> = recs.iter().filter_map(olk_item).collect();
                    *cache = Some((stamp().unwrap_or(st), m.clone()));
                    m
                }
                // Offline turned off: no copy of the calendar to read.
                Ok(None) => return Some(Err("outlook_new".into())),
                Err(e) => return Some(Err(e.to_string())),
            }
        }
    };
    Some(Ok(all.into_iter().filter(|m| m.end > from && m.start < to).collect()))
}

/// One record of the new Outlook's `events` store (its fields are Exchange's, as OWA keeps them).
fn olk_item(e: &Value) -> Option<Meeting> {
    if e["IsCancelled"].as_bool() == Some(true) || e["CalendarItemType"].as_str() == Some("RecurringMaster") {
        return None;
    }
    // UTC ("2026-12-01T08:00:00.000Z"); an all-day event runs from local midnight to midnight.
    let (start, end) = (utc_time(e["Start"].as_str()?)?, utc_time(e["End"].as_str()?)?);
    let location = e["Location"].as_str().unwrap_or("").trim().to_string();
    let join = e["OnlineMeetingJoinUrl"]
        .as_str()
        .filter(|u| !u.is_empty())
        .map(str::to_string)
        .or_else(|| join_link(&location))
        .unwrap_or_default();
    let free = e["FreeBusyType"].as_str() == Some("Free") || e["ResponseType"].as_str() == Some("Decline");
    Some(Meeting {
        title: e["Subject"].as_str().unwrap_or("").trim().to_string(),
        start,
        end,
        all_day: e["IsAllDayEvent"].as_bool().unwrap_or(false),
        location,
        join,
        free,
        source: "outlook",
    })
}

/// "2026-12-01T08:00:00…" (UTC) as unix seconds.
fn utc_time(s: &str) -> Option<i64> {
    let n = |a: usize, b: usize| s.get(a..b)?.parse::<i64>().ok();
    Some(days_from_civil(n(0, 4)?, n(5, 7)?, n(8, 10)?) * 86_400 + n(11, 13)? * 3600 + n(14, 16)? * 60 + n(17, 19).unwrap_or(0))
}

/// The new Outlook (olk.exe) has a window open: its offline copy is current.
fn new_outlook_running() -> bool {
    use windows::Win32::Foundation::{HWND, LPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, IsWindowVisible};
    use windows::core::BOOL;
    unsafe extern "system" fn each(h: HWND, found: LPARAM) -> BOOL {
        let olk = unsafe { IsWindowVisible(h) }.as_bool()
            && crate::shell::apps::exe_path(h).is_some_and(|p| p.rsplit(['\\', '/']).next().is_some_and(|n| n.eq_ignore_ascii_case("olk.exe")));
        if olk {
            unsafe { *(found.0 as *mut bool) = true };
        }
        BOOL::from(!olk) // stop at the first
    }
    let mut found = false;
    unsafe { _ = EnumWindows(Some(each), LPARAM(&mut found as *mut bool as isize)) };
    found
}

fn outlook_item(it: &windows::Win32::System::Com::IDispatch) -> Option<Meeting> {
    use windows::Win32::System::Variant::VARIANT;
    // olMeetingCanceled / olMeetingReceivedAndCanceled.
    if matches!(com::int(it, "MeetingStatus"), 5 | 7) {
        return None;
    }
    let (start, end) = (com::date(it, "StartUTC")?, com::date(it, "EndUTC")?);
    let location = com::text(it, "Location");
    let teams = com::get(it, "PropertyAccessor")
        .and_then(|v| com::object(&v))
        .and_then(|pa| com::call(&pa, "GetProperty", &[VARIANT::from(TEAMS_URL_PROP)]))
        .ok()
        .and_then(|v| windows::core::BSTR::try_from(&v).ok())
        .map(|b| b.to_string())
        .unwrap_or_default();
    let join = join_link(&teams).or_else(|| join_link(&location)).unwrap_or_default();
    // BusyStatus olFree, ResponseStatus olResponseDeclined.
    let free = com::int(it, "BusyStatus") == 0 || com::int(it, "ResponseStatus") == 4;
    Some(Meeting { title: com::text(it, "Subject").trim().to_string(), start, end, all_day: com::flag(it, "AllDayEvent"), location: location.trim().to_string(), join, free, source: "outlook" })
}

/// A local time as Outlook's Restrict wants it: the user's short date, then hh:mm (24 h).
fn jet_date(t: i64) -> String {
    let p = Tz::local().map(|z| z.parts(t)).unwrap_or_default();
    let st = p.systemtime();
    let mut buf = [0u16; 64];
    let n = unsafe { GetDateFormatEx(PCWSTR::null(), DATE_SHORTDATE, Some(&st), PCWSTR::null(), Some(&mut buf), PCWSTR::null()) }.max(1) as usize - 1;
    format!("{} {:02}:{:02}", String::from_utf16_lossy(&buf[..n]), p.h, p.mi)
}

/* ---------------- Microsoft 365 (Graph) ---------------- */

const GRAPH_SCOPE: &str = "offline_access Calendars.Read";
/// Credential Manager key of the sign-in: {"client", "tenant", "refresh"}.
const GRAPH_SECRET: &str = "agenda_graph";

fn authority(tenant: &str) -> String {
    let t = tenant.trim();
    format!("https://login.microsoftonline.com/{}/oauth2/v2.0", if t.is_empty() { "organizations" } else { t })
}

/// A device-code sign-in in progress: show `user_code` and open `url`.
#[derive(Clone, Debug, Serialize)]
pub struct DeviceCode {
    pub user_code: String,
    pub url: String,
    pub message: String,
    #[serde(skip)]
    device_code: String,
    #[serde(skip)]
    interval: u64,
    #[serde(skip)]
    expires: u64,
}

fn form(url: &str, fields: &[(&str, &str)]) -> Result<Value, ureq::Error> {
    ureq::post(url).header("User-Agent", "Z LAG Dock").send_form(fields.iter().copied())?.body_mut().read_json::<Value>()
}

/// Start signing in: Microsoft gives a code for the user to type at its page.
pub fn graph_device_start(client: &str, tenant: &str) -> Result<DeviceCode, String> {
    if client.trim().is_empty() {
        return Err("graph_client".into());
    }
    let v = form(&format!("{}/devicecode", authority(tenant)), &[("client_id", client.trim()), ("scope", GRAPH_SCOPE)]).map_err(|e| match e {
        ureq::Error::StatusCode(c) => format!("graph_http:{c}"),
        _ => "graph_net".to_string(),
    })?;
    let s = |k: &str| v[k].as_str().unwrap_or("").to_string();
    Ok(DeviceCode {
        user_code: s("user_code"),
        url: s("verification_uri"),
        message: s("message"),
        device_code: s("device_code"),
        interval: v["interval"].as_u64().unwrap_or(5).max(1),
        expires: v["expires_in"].as_u64().unwrap_or(900),
    })
}

/// Wait (polling, as the flow asks) until the user signs in, then keep the sign-in. Minutes:
/// its own thread.
pub fn graph_device_wait(client: &str, tenant: &str, dc: &DeviceCode) -> Result<(), String> {
    let url = format!("{}/token", authority(tenant));
    let deadline = Instant::now() + Duration::from_secs(dc.expires);
    while Instant::now() < deadline {
        std::thread::sleep(Duration::from_secs(dc.interval));
        let r = form(&url, &[("grant_type", "urn:ietf:params:oauth:grant-type:device_code"), ("client_id", client.trim()), ("device_code", &dc.device_code)]);
        match r {
            Ok(v) => return keep_tokens(client, tenant, &v).map(|_| ()),
            // authorization_pending / slow_down (and declined / expired, which time out the same way).
            Err(ureq::Error::StatusCode(400)) => continue,
            Err(ureq::Error::StatusCode(c)) => return Err(format!("graph_http:{c}")),
            Err(_) => continue, // a network blip: try again until the code expires
        }
    }
    Err("graph_timeout".into())
}

/// The access token in memory: (client, token, valid until).
static ACCESS: Mutex<Option<(String, String, Instant)>> = Mutex::new(None);

/// Store a token answer: the refresh token (rotated on every use) in Credential Manager, the
/// access token in memory. Returns the access token.
fn keep_tokens(client: &str, tenant: &str, v: &Value) -> Result<String, String> {
    let access = v["access_token"].as_str().ok_or("graph_signin")?.to_string();
    if let Some(refresh) = v["refresh_token"].as_str() {
        secret_set(GRAPH_SECRET.into(), Some(json!({ "client": client.trim(), "tenant": tenant.trim(), "refresh": refresh }).to_string()))?;
    }
    let life = v["expires_in"].as_u64().unwrap_or(3600).saturating_sub(120);
    *ACCESS.lock().unwrap_or_else(|e| e.into_inner()) = Some((client.trim().to_string(), access.clone(), Instant::now() + Duration::from_secs(life)));
    Ok(access)
}

fn graph_access(client: &str, tenant: &str) -> Result<String, String> {
    if let Some((c, t, until)) = ACCESS.lock().unwrap_or_else(|e| e.into_inner()).as_ref()
        && c == client.trim()
        && Instant::now() < *until
    {
        return Ok(t.clone());
    }
    let saved: Value = secret_get(GRAPH_SECRET).and_then(|s| serde_json::from_str(&s).ok()).ok_or("graph_signin")?;
    let refresh = saved["refresh"].as_str().filter(|_| saved["client"].as_str() == Some(client.trim())).ok_or("graph_signin")?;
    let v = form(&format!("{}/token", authority(tenant)), &[("grant_type", "refresh_token"), ("client_id", client.trim()), ("refresh_token", refresh), ("scope", GRAPH_SCOPE)]).map_err(|e| match e {
        ureq::Error::StatusCode(400 | 401) => "graph_signin".to_string(), // revoked or expired: sign in again
        ureq::Error::StatusCode(c) => format!("graph_http:{c}"),
        _ => "graph_net".to_string(),
    })?;
    keep_tokens(client, tenant, &v)
}

/// "2026-12-01T00:00:00Z".
fn iso(t: i64) -> String {
    let (y, m, d) = civil_from_days(t.div_euclid(86_400));
    let s = t.rem_euclid(86_400);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", s / 3600, s / 60 % 60, s % 60)
}

fn graph(from: i64, to: i64, client: &str, tenant: &str) -> Result<Vec<Meeting>, String> {
    if client.trim().is_empty() {
        return Err("graph_client".into());
    }
    let token = graph_access(client, tenant)?;
    let url = format!(
        "https://graph.microsoft.com/v1.0/me/calendarView?startDateTime={}&endDateTime={}&$top=200&$orderby=start/dateTime&$select=subject,start,end,isAllDay,isCancelled,location,onlineMeeting,showAs,responseStatus,bodyPreview",
        iso(from),
        iso(to)
    );
    let body: Value = ureq::get(&url)
        .header("Authorization", &format!("Bearer {token}"))
        .header("Prefer", "outlook.timezone=\"UTC\"")
        .header("User-Agent", "Z LAG Dock")
        .call()
        .map_err(|e| match e {
            ureq::Error::StatusCode(401) => {
                *ACCESS.lock().unwrap_or_else(|e| e.into_inner()) = None;
                "graph_signin".to_string()
            }
            ureq::Error::StatusCode(c) => format!("graph_http:{c}"),
            _ => "graph_net".to_string(),
        })?
        .body_mut()
        .read_json()
        .map_err(|_| "graph_error".to_string())?;
    let mut zones = Zones::new();
    let mut out = Vec::new();
    for e in body["value"].as_array().into_iter().flatten() {
        if e["isCancelled"].as_bool() == Some(true) {
            continue;
        }
        let all_day = e["isAllDay"].as_bool().unwrap_or(false);
        let (Some(start), Some(end)) = (graph_time(&e["start"], all_day, &mut zones), graph_time(&e["end"], all_day, &mut zones)) else { continue };
        let location = e["location"]["displayName"].as_str().unwrap_or("").trim().to_string();
        let join = e["onlineMeeting"]["joinUrl"]
            .as_str()
            .filter(|u| !u.is_empty())
            .map(str::to_string)
            .or_else(|| join_link(&location))
            .or_else(|| join_link(e["bodyPreview"].as_str().unwrap_or("")))
            .unwrap_or_default();
        let free = e["showAs"].as_str() == Some("free") || e["responseStatus"]["response"].as_str() == Some("declined");
        out.push(Meeting { title: e["subject"].as_str().unwrap_or("").trim().to_string(), start, end, all_day, location, join, free, source: "graph" });
    }
    Ok(out)
}

/// A Graph dateTime ("2026-12-01T08:00:00.0000000", UTC as asked); an all-day date is this PC's day.
fn graph_time(v: &Value, all_day: bool, zones: &mut Zones) -> Option<i64> {
    let s = v["dateTime"].as_str()?;
    let n = |a: usize, b: usize| s.get(a..b)?.parse::<i64>().ok();
    if all_day { Some(zones.utc(None, days_from_civil(n(0, 4)?, n(5, 7)?, n(8, 10)?), 0)) } else { utc_time(s) }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: i64 = 86_400;

    fn at(y: i64, m: i64, d: i64, h: i64, mi: i64) -> i64 {
        days_from_civil(y, m, d) * DAY + h * 3600 + mi * 60
    }

    #[test]
    fn civil() {
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(civil_from_days(days_from_civil(2026, 12, 1)), (2026, 12, 1));
        assert_eq!(civil_from_days(days_from_civil(2024, 2, 29)), (2024, 2, 29));
        assert_eq!(weekday(days_from_civil(2026, 11, 30)), 0); // a Monday
        assert_eq!(iso(at(2026, 12, 1, 8, 5)), "2026-12-01T08:05:00Z");
    }

    #[test]
    fn new_outlook_events() {
        let e = json!({
            "Subject": " Daily ", "Start": "2026-12-01T08:00:00.000Z", "End": "2026-12-01T08:15:00.000Z",
            "IsAllDayEvent": false, "IsCancelled": false, "CalendarItemType": "Occurrence",
            "FreeBusyType": "Tentative", "ResponseType": "NoResponseReceived", "Location": "Reunión de Microsoft Teams",
            "OnlineMeetingJoinUrl": "https://teams.microsoft.com/l/meetup-join/x"
        });
        let m = olk_item(&e).unwrap();
        assert_eq!((m.title.as_str(), m.start, m.end - m.start, m.free), ("Daily", at(2026, 12, 1, 8, 0), 15 * 60, false));
        assert_eq!(m.join, "https://teams.microsoft.com/l/meetup-join/x");
        let mut c = e.clone();
        c["IsCancelled"] = json!(true);
        assert!(olk_item(&c).is_none());
        let mut f = e.clone();
        f["ResponseType"] = json!("Decline");
        assert!(olk_item(&f).unwrap().free);
    }

    #[test]
    fn links() {
        let body = "Join: <https://teams.microsoft.com/l/meetup-join/19%3ameeting_x%40thread.v2/0?context=%7b%7d> \\n more";
        assert_eq!(join_link(body).as_deref(), Some("https://teams.microsoft.com/l/meetup-join/19%3ameeting_x%40thread.v2/0?context=%7b%7d"));
        assert_eq!(join_link("Room 2, https://example.com/x https://us02web.zoom.us/j/123?pwd=a.").as_deref(), Some("https://us02web.zoom.us/j/123?pwd=a"));
        assert_eq!(join_link("https://notzoom.us.evil.com/j/1"), None);
        assert_eq!(join_link("Sala Madrid"), None);
    }

    #[test]
    fn values() {
        assert_eq!(duration("PT1H30M"), Some(5400));
        assert_eq!(duration("P1D"), Some(DAY));
        assert_eq!(duration("-PT15M"), Some(-900));
        assert_eq!(duration("P1M"), None);
        assert_eq!(unescape(r"a\, b\; c\nd\\"), "a, b; c\nd\\");
        let p = parse_prop("DTSTART;TZID=\"W. Europe: x\";VALUE=DATE-TIME:20261201T090000").unwrap();
        assert_eq!((p.name.as_str(), p.param("TZID"), p.value.as_str()), ("DTSTART", Some("W. Europe: x"), "20261201T090000"));
        assert_eq!(parse_dt("20261201", None), Some(When::Date(days_from_civil(2026, 12, 1))));
        assert_eq!(parse_dt("20261201T090000Z", None), Some(When::Utc(days_from_civil(2026, 12, 1), 9 * 3600)));
        let r = parse_rule("FREQ=MONTHLY;BYDAY=-1FR,2MO;INTERVAL=2;UNTIL=20270101", None).unwrap();
        assert_eq!((r.freq, r.interval, r.byday.clone()), (Freq::Monthly, 2, vec![(-1, 4), (2, 0)]));
        assert_eq!(r.until, Some(When::Date(days_from_civil(2027, 1, 1))));
    }

    fn days(rule: &str, d0: (i64, i64, i64), n: usize) -> Vec<(i64, i64, i64)> {
        let r = parse_rule(rule, None).unwrap();
        let mut out = Vec::new();
        occurrences(&r, days_from_civil(d0.0, d0.1, d0.2), days_from_civil(2030, 1, 1), |d| {
            out.push(civil_from_days(d));
            out.len() < n
        });
        out
    }

    #[test]
    fn rules() {
        // Every weekday from a Wednesday.
        assert_eq!(days("FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR", (2026, 12, 2), 4), [(2026, 12, 2), (2026, 12, 3), (2026, 12, 4), (2026, 12, 7)]);
        // Every other week, Monday and Thursday, weeks starting Sunday.
        assert_eq!(days("FREQ=WEEKLY;INTERVAL=2;BYDAY=MO,TH;WKST=SU", (2026, 11, 30), 4), [(2026, 11, 30), (2026, 12, 3), (2026, 12, 14), (2026, 12, 17)]);
        // Last Friday of the month; the first weekday of the month (BYSETPOS).
        assert_eq!(days("FREQ=MONTHLY;BYDAY=-1FR", (2026, 11, 27), 3), [(2026, 11, 27), (2026, 12, 25), (2027, 1, 29)]);
        assert_eq!(days("FREQ=MONTHLY;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=1", (2026, 12, 1), 3), [(2026, 12, 1), (2027, 1, 1), (2027, 2, 1)]);
        // The 31st skips short months; yearly on a date.
        assert_eq!(days("FREQ=MONTHLY", (2026, 12, 31), 3), [(2026, 12, 31), (2027, 1, 31), (2027, 3, 31)]);
        assert_eq!(days("FREQ=YEARLY;BYMONTH=3;BYDAY=2TU", (2027, 3, 9), 2), [(2027, 3, 9), (2028, 3, 14)]);
        assert_eq!(days("FREQ=DAILY;INTERVAL=3", (2026, 12, 30), 3), [(2026, 12, 30), (2027, 1, 2), (2027, 1, 5)]);
    }

    #[test]
    fn calendar() {
        // UTC times only: the zone-free part of the expansion (TZIDs go through ICU).
        let ics = "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:a\r\nSUMMARY:Daily\\, team\r\nDTSTART:20261130T080000Z\r\nDTEND:20261130T081500Z\r\n\
            RRULE:FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR;COUNT=10\r\nEXDATE:20261202T080000Z\r\nLOCATION:https://meet.google.com/abc-defg-hij\r\n\
            BEGIN:VALARM\r\nTRIGGER:-PT10M\r\nSUMMARY:Alarm\r\nEND:VALARM\r\nEND:VEVENT\r\n\
            BEGIN:VEVENT\r\nUID:a\r\nRECURRENCE-ID:20261203T080000Z\r\nSUMMARY:Daily (moved)\r\nDTSTART:20261203T100000Z\r\nDTEND:20261203T101500Z\r\nEND:VEVENT\r\n\
            BEGIN:VEVENT\r\nUID:b\r\nSUMMARY:Off\r\nSTATUS:CANCELLED\r\nDTSTART:20261201T120000Z\r\nDURATION:PT1H\r\nEND:VEVENT\r\n\
            BEGIN:VEVENT\r\nUID:c\r\nSUMMARY:Long title that\r\n  continues\r\nDTSTART:20261201T150000Z\r\nDURATION:PT30M\r\nTRANSP:TRANSPARENT\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
        let mut m = parse_ics(ics, at(2026, 11, 30, 0, 0), at(2026, 12, 4, 0, 0), "ics");
        m.sort_by_key(|m| m.start);
        let got: Vec<(&str, i64)> = m.iter().map(|m| (m.title.as_str(), m.start)).collect();
        assert_eq!(
            got,
            [
                ("Daily, team", at(2026, 11, 30, 8, 0)),
                ("Daily, team", at(2026, 12, 1, 8, 0)),
                ("Long title that continues", at(2026, 12, 1, 15, 0)),
                ("Daily (moved)", at(2026, 12, 3, 10, 0)),
            ]
        );
        assert_eq!(m[0].join, "https://meet.google.com/abc-defg-hij");
        assert_eq!(m[0].end - m[0].start, 900);
        assert!(m[2].free && !m[0].free);
    }
}
