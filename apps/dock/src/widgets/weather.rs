//! The weather widget (options/weather.json): the card (icon, temperature, feels like, condition, high /
//! low, city: each optional) and the popover (`opts.hover`: current block, hourly forecast, city,
//! last update; its own units) are configured separately. Open-Meteo through
//! `zlagdock_core::sources::weather::weather` on a worker thread (result back through an `Inbox`). Refresh:
//! every 10 min via `next_wake`; a failure retries after 1 min (that also covers coming back
//! online: there is no network-change event to hook); a resume from sleep (`on_wake` out of hour)
//! refreshes if the data is over a minute old. No timers, no polling.
use super::cols::{block, wide, zoom};
use super::schema::Schema;
use super::{Inbox, PopView, Widget, data, text_w};
use crate::ui::WData;
use zlagdock_core::settings::{Settings, WidgetInstance};
use zlagdock_core::sources::weather::Weather;
use serde_json::Value;
use std::sync::LazyLock;
use std::time::{Duration, Instant};
use windows::Win32::Globalization::*;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::core::PCWSTR;

/// This type's options (Settings reads the same file).
static OPTS: LazyLock<Schema> = LazyLock::new(|| Schema::parse(include_str!("options/weather.json")));

/// This type's options.json (the quick editor checks its edits against it).
pub(crate) fn schema() -> &'static Schema {
    &OPTS
}

const REFRESH: Duration = Duration::from_secs(600);
const RETRY: Duration = Duration::from_secs(60);
/// ureq has no overall timeout: a request that hangs is abandoned after this (its late result is dropped).
const TIMEOUT: Duration = Duration::from_secs(45);

pub fn new(_inst: &WidgetInstance) -> Option<Box<dyn Widget>> {
    Some(Box::new(WeatherW::blank()))
}

/// Settings' preview: 21° and partly cloudy in an invented "Springfield" (whatever city is saved),
/// with 12 hours of forecast from 13:00; it never fetches.
pub fn demo(_inst: &WidgetInstance) -> Box<dyn Widget> {
    let off = super::util::utc_offset_min() * 60;
    let at = |h: i64| ((20_000 * 24 + 13 + h) * 3600 - off) as f64 * 1000.0;
    const HOURS: [(f64, i32); 12] = [(22.0, 2), (22.0, 1), (23.0, 1), (22.0, 3), (21.0, 3), (19.0, 61), (18.0, 61), (17.0, 3), (16.0, 2), (15.0, 0), (14.0, 0), (14.0, 0)];
    let hourly = HOURS.iter().enumerate().map(|(i, &(t, code))| (at(i as i64), t, code)).collect();
    let wx = Weather { temp: 21.0, feels: 20.0, code: 2, is_day: true, high: 23.0, low: 13.0, hourly };
    Box::new(WeatherW { demo: true, wx: Some(wx), upd: Some((12, 40)), ..WeatherW::blank() })
}

impl WeatherW {
    fn blank() -> WeatherW {
        WeatherW {
            opts: Opts::default(),
            es: false,
            h12: false,
            icon: 24.0,
            slim: false,
            wx: None,
            failed: None,
            due: None,
            fetching: false,
            last: Instant::now(),
            upd: None,
            seq: 0,
            inbox: Inbox::new(),
            view: None,
            pop: None,
            demo: false,
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
struct Place {
    name: String,
    admin: String,
    lat: f64,
    lon: f64,
}

/// Card options (top level of `opts`).
#[derive(PartialEq, Debug)]
struct Opts {
    place: Option<Place>,
    fahrenheit: bool,
    decimals: u8,
    icon: bool,
    mono: bool,
    temp: bool,
    feels: bool,
    text: bool,
    hilo: bool,
    city: bool,
    hover: Hover,
}

/// Popover options (`opts.hover`).
#[derive(PartialEq, Debug)]
struct Hover {
    fahrenheit: bool,
    decimals: u8,
    city: bool,
    updated: bool,
    current: bool,
    icon: bool,
    mono: bool,
    cond: bool,
    feels: bool,
    hilo: bool,
    hourly: bool,
    hours: usize,
    hour_icons: bool,
}

impl Default for Hover {
    fn default() -> Self {
        Hover { fahrenheit: false, decimals: 0, city: true, updated: false, current: true, icon: true, mono: false, cond: true, feels: true, hilo: true, hourly: true, hours: 6, hour_icons: true }
    }
}

impl Hover {
    /// Every part of the panel is off: it doesn't open (the editor says so: quick/weather.rs
    /// `pop_empty`).
    fn empty(&self) -> bool {
        !self.city && !self.current && !self.hourly && !self.updated
    }
}

impl Default for Opts {
    fn default() -> Self {
        Opts { place: None, fahrenheit: false, decimals: 0, icon: true, mono: false, temp: true, feels: false, text: false, hilo: false, city: false, hover: Hover::default() }
    }
}

/// `migrate`: the saved options over the defaults; the old `format` ("icon" | "hl" | "temp") seeds
/// `icon` / `hiLo` when they are not saved, and the old shared `units` seeds `hover.units`.
fn parse(opts: &Value) -> Opts {
    let o = OPTS.read(opts);
    let h = o.obj("hover");
    let place = o.value("place");
    let place = (|| {
        let s = |k: &str| place.get(k).and_then(Value::as_str).unwrap_or("").to_owned();
        Some(Place { name: s("name"), admin: s("admin"), lat: place.get("lat")?.as_f64()?, lon: place.get("lon")?.as_f64()? })
    })();
    let fahrenheit = o.str("units") == "f";
    let format = opts.get("format").and_then(Value::as_str);
    let saved = |k: &str| opts.get(k).is_some_and(Value::is_boolean);
    let h_units = opts.get("hover").and_then(|h| h.get("units")).and_then(Value::as_str);
    Opts {
        place,
        fahrenheit,
        decimals: o.num64("decimals") as u8,
        icon: if saved("icon") { o.flag("icon") } else { format != Some("temp") },
        mono: o.str("iconStyle") == "mono",
        temp: o.flag("temp"),
        feels: o.flag("feels"),
        text: o.flag("text"),
        hilo: if saved("hiLo") { o.flag("hiLo") } else { format == Some("hl") },
        city: o.flag("city"),
        hover: Hover {
            fahrenheit: match h_units {
                Some("f") => true,
                Some("c") => false,
                _ => fahrenheit,
            },
            decimals: h.num64("decimals") as u8,
            city: h.flag("city"),
            updated: h.flag("updated"),
            current: h.flag("current"),
            icon: h.flag("icon"),
            mono: h.str("iconStyle") == "mono",
            cond: h.flag("cond"),
            feels: h.flag("feels"),
            hilo: h.flag("hiLo"),
            hourly: h.flag("hourly"),
            hours: h.num64("hours") as usize,
            hour_icons: h.flag("hourIcons"),
        },
    }
}

struct WeatherW {
    opts: Opts,
    es: bool,
    h12: bool,
    icon: f32,
    /// Two lines of text don't fit the bar ([`super::slim`]).
    slim: bool,
    wx: Option<Weather>,
    failed: Option<String>,
    /// The next refresh (idle), or the deadline of the request in flight.
    due: Option<Instant>,
    fetching: bool,
    /// When the last result (or failure) came in.
    last: Instant,
    /// Local (hour, minute) of the last good reading.
    upd: Option<(u16, u16)>,
    /// Bumped when the place changes or a request times out: older results are ignored.
    seq: u64,
    inbox: Inbox<(u64, Result<Weather, String>)>,
    view: Option<WData>,
    pop: Option<(WData, f32, f32)>,
    /// Settings' preview: the sample place and reading, never fetched.
    demo: bool,
}

impl Widget for WeatherW {
    fn configure(&mut self, inst: &WidgetInstance, s: &Settings) {
        let mut o = parse(&inst.opts);
        if self.demo {
            o.place = Some(Place { name: "Springfield".into(), admin: String::new(), lat: 0.0, lon: 0.0 });
        }
        let moved = o.place.as_ref().map(|p| (p.lat, p.lon)) != self.opts.place.as_ref().map(|p| (p.lat, p.lon));
        self.opts = o;
        (self.es, self.h12) = locale(&s.lang);
        self.icon = super::scale(s);
        self.slim = super::slim(s);
        if moved && !self.demo {
            self.seq += 1;
            self.wx = None;
            self.upd = None;
            self.failed = None;
            self.fetching = false;
            self.due = None;
            if self.opts.place.is_some() {
                self.start();
            }
        }
        self.build();
    }

    fn view(&self) -> WData {
        self.view.clone().unwrap_or_else(|| data(0.0, &[], &[]))
    }

    fn next_wake(&self) -> Option<Instant> {
        [self.inbox.due(), self.due].into_iter().flatten().min()
    }

    fn on_wake(&mut self) -> bool {
        let now = Instant::now();
        if let Some((g, r)) = self.inbox.take() {
            if g != self.seq {
                return false; // for a place we left, or a request we gave up on
            }
            self.fetching = false;
            self.last = now;
            match r {
                Ok(w) => {
                    (self.wx, self.failed) = (Some(w), None);
                    let t = unsafe { GetLocalTime() };
                    self.upd = Some((t.wHour, t.wMinute));
                    self.due = Some(now + REFRESH);
                }
                Err(e) => {
                    // The old reading stays on the bar; the popover says why.
                    self.failed = Some(e);
                    self.due = Some(now + RETRY);
                }
            }
            self.build();
            return true;
        }
        let Some(due) = self.due else { return false };
        if self.fetching {
            if now < due {
                return false;
            }
            self.seq += 1; // give up on the hung request
            self.fetching = false;
            self.last = now;
            self.failed = Some("request timed out".into());
            self.due = Some(now + RETRY);
            self.build();
            return true;
        }
        // Due, or woken out of hour (resume from sleep): refresh unless the data is fresh.
        if now >= due || self.last.elapsed() >= RETRY {
            self.start();
        }
        false
    }

    fn pop(&self, _room: &super::Room) -> Option<PopView> {
        if block().is_some() && self.pop.is_some() {
            let (mut d, w, h) = self.build_pop();
            let z = if d.w > 0.0 { zoom(NARROW, h) } else { 1.0 };
            d.w *= z;
            return Some(PopView { d, w, h: h * z });
        }
        self.pop.as_ref().map(|(d, w, h)| PopView { d: d.clone(), w: *w, h: *h })
    }
}

/// The panel's width: 280 px of box minus border and padding.
const NARROW: f32 = 254.0;

impl WeatherW {
    fn start(&mut self) {
        let Some(p) = &self.opts.place else { return };
        let (lat, lon, g, ib) = (p.lat, p.lon, self.seq, self.inbox.clone());
        self.fetching = true;
        self.due = Some(Instant::now() + TIMEOUT);
        std::thread::spawn(move || ib.put((g, zlagdock_core::sources::weather::weather(lat, lon))));
    }

    fn build(&mut self) {
        let o = &self.opts;
        let (f, dec, es) = (o.fahrenheit, o.decimals, self.es);
        let i = self.icon;
        let (tf, mut hf, sz) = (super::text_px(i), super::text_px(i), (super::glyph_px(i) * 1.25).round());
        let wx = self.wx.as_ref();
        let (kind, day) = wx.map_or((2, true), |w| (kind(w.code), w.is_day)); // code 3 while idle
        let temp = wx.map_or("—".to_owned(), |w| deg(w.temp, f, dec));
        // The column of small lines next to the temperature (dim: the low of high / low).
        let mut lines: Vec<(String, bool)> = vec![];
        if let (true, Some(p)) = (o.city, &o.place) {
            lines.push((p.name.clone(), false));
        }
        if let Some(w) = wx {
            if o.text {
                lines.push((kind_name(es, kind).to_owned(), false));
            }
            if o.feels {
                lines.push((tr(es, "feels").replace("{t}", &deg(w.feels, f, dec)), false));
            }
            if o.hilo {
                lines.extend([(deg(w.high, f, dec), false), (deg(w.low, f, dec), true)]);
            }
        }
        lines.truncate(if self.slim { 2 } else { 5 });
        if lines.len() > 1 {
            hf = hf.min(i * if lines.len() > 2 { 1.3 } else { 1.1 } / (1.2 * lines.len() as f32)).max(7.0);
        }
        let tw = if o.temp { text_w(&temp, tf, 600) } else { 0.0 };
        let lw = lines.iter().map(|(l, _)| text_w(l, hf, 400)).fold(0.0, f32::max);
        // Padding 6 + [icon] + [temperature] + [lines], 6 px between the parts, + padding 6.
        let parts = [if o.icon { sz } else { 0.0 }, tw, lw];
        let shown = parts.iter().filter(|&&p| p > 0.0).count();
        let w = if shown == 0 { 0.0 } else { 12.0 + parts.iter().sum::<f32>() + 6.0 * (shown - 1) as f32 };
        let mut s: Vec<&str> = vec![&temp];
        s.extend(lines.iter().map(|(l, _)| l.as_str()));
        let mut n = vec![o.icon as u8 as f32, sz, kind as f32, day as u8 as f32, tf, hf, tw, lw, wx.is_none() as u8 as f32, o.mono as u8 as f32, lines.len() as f32];
        n.extend(lines.iter().map(|(_, d)| *d as u8 as f32));
        self.view = Some(data(w, &s, &n));
        self.pop = (!self.opts.hover.empty()).then(|| self.build_pop());
    }

    fn build_pop(&self) -> (WData, f32, f32) {
        let (es, h) = (self.es, &self.opts.hover);
        let (f, dec) = (h.fahrenheit, h.decimals);
        let width = wide(NARROW);
        let Some(p) = &self.opts.place else {
            let msg = if es { "Elige una ciudad en la configuración del widget" } else { crate::lang::en("Choose a city in the widget's settings") };
            return (data(0.0, &["", msg], &[0.0]), width, 16.0);
        };
        let place = if !h.city { String::new() } else if p.admin.is_empty() { p.name.clone() } else { format!("{}, {}", p.name, p.admin) };
        let y0 = if h.city { 22.0 } else { 0.0 };
        let Some(w) = &self.wx else {
            let mut n = vec![0.0; 8];
            n[7] = y0;
            return match &self.failed {
                Some(e) => {
                    // ~47 chars of 11 px text per line, 14.85 px a line.
                    let lines = e.chars().count().div_ceil(47).max(1) as f32;
                    n[0] = 2.0;
                    (data(0.0, &[&place, e], &n), width, y0 + lines * 14.85)
                }
                None => {
                    n[0] = 1.0;
                    (data(0.0, &[&place, if es { "Cargando…" } else { crate::lang::en("Loading…") }], &n), width, y0 + 16.0)
                }
            };
        };
        let k = kind(w.code);
        // Info lines next to the big temperature, packed (the condition first when on).
        let mut info: Vec<String> = vec![];
        if h.cond {
            info.push(kind_name(es, k).to_owned());
        }
        if h.feels {
            info.push(tr(es, "feels").replace("{t}", &deg(w.feels, f, dec)));
        }
        if h.hilo {
            info.push(tr(es, "hiLo").replace("{h}", &deg(w.high, f, dec)).replace("{l}", &deg(w.low, f, dec)));
        }
        let k_info = info.len();
        info.resize(3, String::new());
        let big = deg(w.temp, f, dec);
        let off = super::util::utc_offset_min() * 60;
        let hours: Vec<(String, String, f32, f32)> = if h.hourly {
            w.hourly.iter().take(h.hours).map(|&(ms, c, code)| (hour_label(ms, off, self.h12), deg(c, f, 0), kind(code) as f32, is_day_at(ms, off) as u8 as f32)).collect()
        } else {
            vec![]
        };
        let hc = hours.len();
        let per = (width / 70.0).max(6.0) as usize;
        let (cols, rh) = (hc.clamp(1, per), if h.hour_icons { 54.0 } else { 34.0 });
        let ch = if h.current { 47.0 } else { 0.0 };
        let hair = h.current && hc > 0;
        let yh = y0 + ch + if hair { 19.0 } else { 0.0 };
        let mut bottom = if hc > 0 { yh + hc.div_ceil(per) as f32 * rh } else if h.current { y0 + ch } else if h.city { 16.0 } else { 0.0 };
        let upd = match (h.updated, self.upd) {
            (true, Some((hh, mm))) => {
                let t = if self.h12 { format!("{}:{mm:02} {}", if hh % 12 == 0 { 12 } else { hh % 12 }, if hh < 12 { "AM" } else { "PM" }) } else { format!("{hh}:{mm:02}") };
                Some(tr(es, "updated").replace("{t}", &t))
            }
            _ => None,
        };
        let yu = if upd.is_some() {
            let y = if bottom > 0.0 { bottom + 6.0 } else { 0.0 };
            bottom = y + 15.0;
            y
        } else {
            0.0
        };
        let mut s: Vec<&str> = vec![&place, "", &info[0], &big, &info[1], &info[2], upd.as_deref().unwrap_or("")];
        let mut n = vec![3.0, k as f32, w.is_day as u8 as f32, hc as f32, h.mono as u8 as f32, h.current as u8 as f32, h.icon as u8 as f32, y0, yh, cols as f32, hair as u8 as f32, h.hour_icons as u8 as f32, k_info as f32, h.cond as u8 as f32, yu];
        for (label, t, hk, hd) in &hours {
            s.extend([label.as_str(), t.as_str()]);
            n.extend([*hk, *hd]);
        }
        // (`w`: how many times its size it's drawn.)
        (data(1.0, &s, &n), width, bottom.max(16.0))
    }
}

/// `Math.round(v)°` (or one decimal), with °C → °F when asked.
fn deg(c: f64, fahrenheit: bool, decimals: u8) -> String {
    let v = if fahrenheit { c * 9.0 / 5.0 + 32.0 } else { c };
    if decimals == 0 {
        return format!("{}°", (v + 0.5).floor() as i64); // as i64: no "-0"
    }
    let r = (v * 10.0 + 0.5).floor() as i64;
    format!("{}{}.{}°", if r < 0 { "-" } else { "" }, r.abs() / 10, r.abs() % 10)
}

/// The icon for a WMO code: 0 clear, 1 partly, 2 cloudy, 3 fog, 4 drizzle, 5 rain, 6 snow, 7 storm.
fn kind(code: i32) -> u8 {
    match code {
        0 => 0,
        1 | 2 => 1,
        3 => 2,
        45 | 48 => 3,
        51..=57 => 4,
        71..=77 | 85 | 86 => 6,
        95.. => 7,
        _ => 5,
    }
}

fn kind_name(es: bool, k: u8) -> &'static str {
    const EN: [&str; 8] = ["Clear", "Partly cloudy", "Cloudy", "Fog", "Drizzle", "Rain", "Snow", "Thunderstorm"];
    const ES: [&str; 8] = ["Despejado", "Parcialmente nublado", "Nublado", "Niebla", "Llovizna", "Lluvia", "Nieve", "Tormenta"];
    (if es { ES } else { EN })[k as usize & 7]
}

fn tr(es: bool, key: &str) -> &'static str {
    match (key, es) {
        ("feels", false) => "Feels like {t}",
        ("feels", true) => "Sensación de {t}",
        ("updated", false) => "Updated {t}",
        ("updated", true) => "Actualizado {t}",
        (_, false) => "H {h} · L {l}",
        (_, true) => "Máx {h} · Mín {l}",
    }
}

fn local_hour(ms: f64, off: i64) -> i64 {
    ((ms / 1000.0) as i64 + off).div_euclid(3600).rem_euclid(24)
}

/// `Intl {hour: "numeric"}`: "15" or "3 PM".
fn hour_label(ms: f64, off: i64, h12: bool) -> String {
    let h = local_hour(ms, off);
    if !h12 {
        return h.to_string();
    }
    format!("{} {}", if h % 12 == 0 { 12 } else { h % 12 }, if h < 12 { "AM" } else { "PM" })
}

/// ponytail: day / night guessed from the hour (7:00–19:59).
fn is_day_at(ms: f64, off: i64) -> bool {
    (7..20).contains(&local_hour(ms, off))
}

/// (UI language is Spanish, lang.rs `locale` uses a 12 h clock).
fn locale(lang: &str) -> (bool, bool) {
    let es = crate::lang::is_es(lang);
    let w: Vec<u16> = crate::lang::locale(es).encode_utf16().chain([0]).collect();
    let mut fmt = [0u16; 80];
    let n = unsafe { GetLocaleInfoEx(PCWSTR(w.as_ptr()), LOCALE_STIMEFORMAT | LOCALE_NOUSEROVERRIDE, Some(&mut fmt)) }.max(1) as usize - 1;
    (es, String::from_utf16_lossy(&fmt[..n]).contains('h'))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn schema_defaults() {
        let o = OPTS.read(&json!({}));
        assert!(o.value("place").is_null());
        assert_eq!((o.str("units"), o.pick("units"), o.num64("decimals"), o.str("iconStyle"), o.pick("iconStyle")), ("c", 0, 0.0, "color", 0));
        assert!(o.flag("icon") && o.flag("temp") && !o.flag("feels") && !o.flag("text") && !o.flag("hiLo") && !o.flag("city"));
        let h = o.obj("hover");
        assert_eq!((h.str("units"), h.num64("decimals"), h.str("iconStyle"), h.num64("hours")), ("c", 0.0, "color", 6.0));
        assert!(h.flag("city") && h.flag("current") && h.flag("icon") && h.flag("cond") && h.flag("feels") && h.flag("hiLo") && h.flag("hourly") && h.flag("hourIcons"));
        assert!(!h.flag("updated"));
    }

    #[test]
    fn logic() {
        // Opts over the defaults; a bad type keeps the default.
        assert_eq!(parse(&json!({})), Opts::default());
        let o = parse(&json!({"place": {"name": "Madrid", "admin": null, "country": "ES", "lat": 40.4, "lon": -3.7}, "units": "f", "format": "hl"}));
        assert_eq!(o.place, Some(Place { name: "Madrid".into(), admin: "".into(), lat: 40.4, lon: -3.7 }));
        // Old format "hl" -> icon + high/low; the old shared units seed the hover's.
        assert!(o.fahrenheit && o.icon && o.hilo && o.hover.fahrenheit);
        assert!(!parse(&json!({"format": "temp"})).icon);
        // The saved flag wins over the old format.
        let o = parse(&json!({"format": "temp", "icon": true, "hiLo": false}));
        assert!(o.icon && !o.hilo);
        assert!(!parse(&json!({"format": "hl", "hiLo": false})).hilo);
        // Decimals: 0 or 1.
        assert_eq!((parse(&json!({"decimals": 1})).decimals, parse(&json!({"decimals": 0, "hover": {"decimals": 1}})).hover.decimals), (1, 1));
        assert_eq!(parse(&json!({"place": {"name": "x"}, "units": 3, "format": "nope", "icon": "x", "hover": 5})), Opts::default());
        // Nested hover over its defaults, independent of the card.
        let o = parse(&json!({"units": "f", "hover": {"units": "c", "hours": 99, "hourly": false, "iconStyle": "mono", "city": 1}}));
        assert!(o.fahrenheit && !o.hover.fahrenheit && o.hover.hours == 12 && !o.hover.hourly && o.hover.mono && o.hover.city);
        assert_eq!(parse(&json!({"hover": {"hours": 0}})).hover.hours, 1);
        assert_eq!(parse(&json!({"hover": {"hours": 5.6}})).hover.hours, 6);
        // Hover units: its own when valid, else the card's.
        assert!(parse(&json!({"units": "f", "hover": {"units": "x"}})).hover.fahrenheit);
        assert!(parse(&json!({"hover": {"units": "f"}})).hover.fahrenheit);
        // Every part of the panel off: no panel.
        assert!(!Hover::default().empty());
        assert!(parse(&json!({"hover": {"city": false, "current": false, "hourly": false, "updated": false}})).hover.empty());
        assert!(!parse(&json!({"hover": {"city": false, "current": false, "hourly": false, "updated": true}})).hover.empty());
        // The icon kinds.
        let k: Vec<u8> = [0, 1, 2, 3, 45, 53, 61, 66, 73, 80, 85, 95, 99].map(kind).into();
        assert_eq!(k, [0, 1, 1, 2, 3, 4, 5, 5, 6, 5, 6, 7, 7]);
        // Math.round, no "-0".
        assert_eq!((deg(-0.4, false, 0), deg(-0.5, false, 0), deg(-0.6, false, 0), deg(20.5, false, 0), deg(0.0, true, 0)), ("0°".into(), "0°".into(), "-1°".into(), "21°".into(), "32°".into()));
        assert_eq!((deg(20.46, false, 1), deg(-0.04, false, 1), deg(-3.25, false, 1)), ("20.5°".into(), "0.0°".into(), "-3.2°".into()));
        // 2026-11-28 14:00 UTC, UTC+1 and UTC-5.
        let ms = 1_795_874_400_000.0;
        assert_eq!((hour_label(ms, 3600, false), hour_label(ms, 3600, true), hour_label(ms, -5 * 3600, true)), ("15".into(), "3 PM".into(), "9 AM".into()));
        assert!(is_day_at(ms, 0) && !is_day_at(ms, 8 * 3600));
    }
}
