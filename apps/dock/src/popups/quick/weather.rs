//! The weather in the quick editor (ui/quick/weather.slint): its options into `WeatherData`, old
//! saves brought up to date (`migrate`), and what is its own: the city search
//! and pick. The rest goes through the editor's generic setters, checked
//! against its options.json (widgets/weather.rs `schema`).
//!
//! The search runs as Settings' does: 350 ms after the last key, two characters at least, Open-Meteo's
//! geocoding (`zlagdock_core::sources::weather::geocode`, the function behind Settings' `geocode`
//! command) on a worker thread, in the UI's language. An answer to an older text is dropped.
use super::Port;
use crate::ui::{QuickSheet, WeatherData, WeatherPlace};
use crate::widgets::Inbox;
use crate::widgets::schema::Opts;
use zlagdock_core::sources::weather::geocode;
use serde_json::{Value, json};
use slint::{Model, ModelRc, VecModel};
use std::any::Any;
use std::rc::Rc;
use std::time::{Duration, Instant};

pub(super) const PORT: Port =
    Port { kind: "weather", schema: crate::widgets::schemas::weather, migrate, state, fill, act, tick, pop_empty, pop_opts: true };

/// The wait after the last key before searching.
const WAIT: Duration = Duration::from_millis(350);

/// What the weather keeps while its editor is open.
struct State {
    /// A text to search (2 characters at least, trimmed) and when it goes.
    query: Option<(String, Instant)>,
    /// Bumped by each key and each pick: an answer carries the one it was asked with, and is
    /// dropped if it changed since.
    seq: u64,
    inbox: Inbox<(u64, Vec<Value>)>,
    /// The results listed (None: no list), as `place` saves them.
    found: Option<Vec<Value>>,
    /// Their rows, updated in place (the list doesn't rebuild under the pointer).
    rows: Rc<VecModel<WeatherPlace>>,
    set: bool,
    es: bool,
}

fn state() -> Box<dyn Any> {
    Box::new(State { query: None, seq: 0, inbox: Inbox::new(), found: None, rows: Rc::new(VecModel::default()), set: false, es: true })
}

/// Old saves: the old `format` ("icon" | "hl" | "temp") seeds `icon` / `hiLo`
/// when they aren't saved and goes; the panel gets its own `units`, from the old shared one.
fn migrate(v: &mut Value) {
    if !v.is_object() {
        *v = json!({});
    }
    let Some(o) = v.as_object_mut() else { return };
    if let Some(f) = o.remove("format")
        && let Some(f) = f.as_str().filter(|f| !f.is_empty())
    {
        if !o.contains_key("icon") {
            o.insert("icon".into(), json!(f != "temp"));
        }
        if !o.contains_key("hiLo") {
            o.insert("hiLo".into(), json!(f == "hl"));
        }
    }
    let shared = if o.get("units").and_then(Value::as_str) == Some("f") { "f" } else { "c" };
    let hover = o.entry("hover").or_insert_with(|| json!({}));
    if !hover.is_object() {
        *hover = json!({});
    }
    if !matches!(hover.get("units").and_then(Value::as_str), Some("c" | "f")) {
        hover["units"] = json!(shared);
    }
}

/// Where a place is: its region and country, those it has.
fn region(p: &Value) -> String {
    ["admin", "country"].iter().filter_map(|k| p.get(k).and_then(Value::as_str)).filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", ")
}

/// The place picked, as the City row's hint says it ("" none).
fn place_line(p: &Value) -> String {
    if !p.is_object() {
        return String::new();
    }
    let name = p.get("name").and_then(Value::as_str).unwrap_or("");
    [name.to_owned(), region(p)].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", ")
}

fn fill(ui: &QuickSheet, o: &Opts, _raw: &Value, es: bool, st: &mut dyn Any) {
    let Some(st) = st.downcast_mut::<State>() else { return };
    st.es = es;
    if !st.set {
        st.set = true;
        ui.set_places(ModelRc::from(st.rows.clone()));
    }
    let rows: Vec<WeatherPlace> = st
        .found
        .iter()
        .flatten()
        .map(|p| WeatherPlace { name: p.get("name").and_then(Value::as_str).unwrap_or("").into(), region: region(p).into() })
        .collect();
    if st.rows.iter().ne(rows.iter().cloned()) {
        st.rows.set_vec(rows);
    }
    let h = o.obj("hover");
    ui.set_weather(WeatherData {
        place: place_line(o.value("place")).into(),
        found: st.found.is_some(),
        units: o.pick("units") as i32,
        decimals: o.num("decimals") as i32,
        icon: o.flag("icon"),
        icon_style: o.pick("iconStyle") as i32,
        temp: o.flag("temp"),
        feels: o.flag("feels"),
        text: o.flag("text"),
        hi_lo: o.flag("hiLo"),
        city: o.flag("city"),
        pop_city: h.flag("city"),
        pop_units: h.pick("units") as i32,
        pop_icon_style: h.pick("iconStyle") as i32,
        updated: h.flag("updated"),
        pop_decimals: h.num("decimals") as i32,
        current: h.flag("current"),
        pop_icon: h.flag("icon"),
        cond: h.flag("cond"),
        pop_feels: h.flag("feels"),
        pop_hi_lo: h.flag("hiLo"),
        hourly: h.flag("hourly"),
        hours: h.num("hours"),
        hour_icons: h.flag("hourIcons"),
    });
}

/// `Quick.act` (weather.slint): "search" with the text typed (nothing saved: None), "place" with
/// the result picked (saved at once).
fn act(opts: &mut Value, _o: &Opts, name: &str, i: i32, _v: i32, text: &str, st: &mut dyn Any) -> Option<bool> {
    let st = st.downcast_mut::<State>()?;
    match name {
        "search" => {
            st.seq += 1;
            let q = text.trim();
            if q.chars().count() < 2 {
                st.query = None;
                st.found = None;
            } else {
                st.query = Some((q.to_owned(), Instant::now() + WAIT));
            }
            None
        }
        "place" => {
            let p = st.found.as_ref()?.get(usize::try_from(i).ok()?)?.clone();
            super::set_path(opts, "place", p);
            st.seq += 1;
            st.query = None;
            st.found = None;
            Some(true)
        }
        _ => None,
    }
}

/// Send the search once it's due; list the answer that came.
fn tick(st: &mut dyn Any, now: Instant) -> (bool, Option<Instant>) {
    let Some(st) = st.downcast_mut::<State>() else { return (false, None) };
    let mut refill = false;
    if let Some((seq, found)) = st.inbox.take()
        && seq == st.seq
    {
        st.found = Some(found);
        refill = true;
    }
    if let Some((q, at)) = st.query.take() {
        if now < at {
            st.query = Some((q, at));
        } else {
            let (seq, inbox, lang) = (st.seq, st.inbox.clone(), if st.es { "es" } else { "en" });
            std::thread::spawn(move || {
                // A failure lists nothing ("No results"), as Settings does.
                let found = geocode(q, lang.to_owned()).unwrap_or_default();
                inbox.put((seq, found.iter().filter_map(|p| serde_json::to_value(p).ok()).collect()));
            });
        }
    }
    (refill, st.query.as_ref().map(|q| q.1))
}

/// Every part of the panel is off (widgets/weather.rs `Hover::empty`): it won't show.
fn pop_empty(o: &Opts) -> bool {
    let h = o.obj("hover");
    !h.flag("city") && !h.flag("current") && !h.flag("hourly") && !h.flag("updated")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_panel() {
        let read = |v: Value| crate::widgets::schemas::weather().read(&v);
        assert!(!pop_empty(&read(json!({}))));
        assert!(pop_empty(&read(json!({ "hover": { "city": false, "current": false, "hourly": false } }))));
        assert!(!pop_empty(&read(json!({ "hover": { "city": false, "current": false, "hourly": false, "updated": true } }))));
    }

    #[test]
    fn old_saves_as_settings_migrates_them() {
        let mut v = json!({ "format": "hl", "units": "f" });
        migrate(&mut v);
        assert_eq!(v, json!({ "icon": true, "hiLo": true, "units": "f", "hover": { "units": "f" } }));
        let mut v = json!({ "format": "temp", "icon": true, "hover": { "units": "c", "city": false } });
        migrate(&mut v);
        assert_eq!(v, json!({ "icon": true, "hiLo": false, "hover": { "units": "c", "city": false } }));
        // Twice: the same.
        let once = v.clone();
        migrate(&mut v);
        assert_eq!(v, once);
        let mut n = Value::Null;
        migrate(&mut n);
        assert_eq!(n, json!({ "hover": { "units": "c" } }));
    }

    #[test]
    fn places_read_as_settings() {
        let p = json!({ "name": "Springfield", "admin": "Oregon", "country": "United States", "lat": 44.05, "lon": -123.02 });
        assert_eq!(place_line(&p), "Springfield, Oregon, United States");
        assert_eq!(region(&json!({ "name": "Monaco", "admin": null, "country": "Monaco" })), "Monaco");
        assert_eq!(place_line(&Value::Null), "");
    }

    #[test]
    fn search_waits_and_drops_stale_answers() {
        let mut st = state();
        let mut opts = json!({});
        let schema = crate::widgets::schemas::weather();
        let o = schema.read(&opts);
        // One character: nothing to search, no list.
        assert_eq!(act(&mut opts, &o, "search", 0, 0, "s", st.as_mut()), None);
        let s = st.downcast_mut::<State>().unwrap();
        assert!(s.query.is_none() && s.found.is_none());
        // Two: it waits, then goes.
        act(&mut opts, &o, "search", 0, 0, " sp ", st.as_mut());
        let s = st.downcast_mut::<State>().unwrap();
        let (q, at) = s.query.clone().unwrap();
        assert_eq!(q, "sp");
        assert_eq!(tick(st.as_mut(), at - Duration::from_millis(1)), (false, Some(at)));
        // An answer to an older text: dropped; to this one: listed.
        let s = st.downcast_mut::<State>().unwrap();
        s.query = None; // not sent in a test
        s.inbox.put((s.seq - 1, vec![json!({ "name": "Old" })]));
        assert_eq!(tick(st.as_mut(), Instant::now()), (false, None));
        let s = st.downcast_mut::<State>().unwrap();
        let place = json!({ "name": "Springfield", "admin": "Oregon", "country": "United States", "lat": 44.05, "lon": -123.02 });
        s.inbox.put((s.seq, vec![place.clone()]));
        assert_eq!(tick(st.as_mut(), Instant::now()), (true, None));
        // Picked: saved, the list goes.
        assert_eq!(act(&mut opts, &o, "place", 0, 0, "", st.as_mut()), Some(true));
        assert_eq!(opts["place"], place);
        assert!(st.downcast_mut::<State>().unwrap().found.is_none());
        assert_eq!(act(&mut opts, &o, "place", 0, 0, "", st.as_mut()), None);
    }
}
