//! The clock in the quick editor (ui/quick/clock.slint): its options into `ClockData`, and what is
//! its own (the second zone, today's colour, the panel's zones). The rest goes through the editor's
//! generic setters, checked against its options.json (widgets/clock.rs `schema`).
use super::Port;
use crate::ui::{ClockData, ClockZone, QuickSheet};
use crate::widgets::schema::Opts;
use serde_json::{Value, json};
use slint::{Color, ModelRc, SharedString, VecModel};
use std::any::Any;
use std::rc::Rc;

pub(super) const PORT: Port = Port { kind: "clock", schema: crate::widgets::schemas::clock, migrate: super::as_is, state, fill, act, tick: super::idle, pop_empty, pop_opts: true };

/// The IANA zones the pickers offer.
const ZONES: &[&str] = &[
    "America/Los_Angeles",
    "America/Denver",
    "America/Chicago",
    "America/New_York",
    "America/Mexico_City",
    "America/Bogota",
    "America/Lima",
    "America/Santiago",
    "America/Argentina/Buenos_Aires",
    "America/Sao_Paulo",
    "Europe/London",
    "Europe/Madrid",
    "Europe/Paris",
    "Europe/Berlin",
    "Europe/Moscow",
    "Africa/Cairo",
    "Asia/Dubai",
    "Asia/Kolkata",
    "Asia/Shanghai",
    "Asia/Singapore",
    "Asia/Tokyo",
    "Australia/Sydney",
    "Pacific/Auckland",
    "UTC",
];

/// A zone's city ("America/New_York" → "New York").
fn city(z: &str) -> String {
    z.rsplit('/').next().unwrap_or(z).replace('_', " ")
}

fn zone_index(tz: &str) -> i32 {
    ZONES.iter().position(|z| *z == tz).map_or(-1, |i| i as i32)
}

/// The default of a new zone and of today's custom colour.
const NEW_ZONE: &str = "America/New_York";
const CUSTOM: &str = "#4f9dff";

/// What the clock keeps while its editor is open.
struct State {
    /// Today's custom colour, kept while "Accent" is picked.
    color: String,
    /// The panel's zones, updated in place: a new model would rebuild their rows (a label being
    /// typed would lose the focus).
    zones: Rc<VecModel<ClockZone>>,
    /// The pickers' lists are set (they don't change).
    lists: bool,
}

fn state() -> Box<dyn Any> {
    Box::new(State { color: CUSTOM.into(), zones: Rc::new(VecModel::default()), lists: false })
}

fn fill(ui: &QuickSheet, o: &Opts, raw: &Value, es: bool, st: &mut dyn Any) {
    let Some(st) = st.downcast_mut::<State>() else { return };
    if !st.lists {
        st.lists = true;
        let names: Vec<SharedString> = ZONES.iter().map(|z| city(z).into()).collect();
        let none: SharedString = (if es { "Ninguna" } else { crate::lang::en("None") }).into();
        ui.set_tz2_zones(ModelRc::new(VecModel::from(std::iter::once(none).chain(names.iter().cloned()).collect::<Vec<_>>())));
        ui.set_zones(ModelRc::new(VecModel::from(names)));
    }
    let h = o.obj("hover");
    let today = h.str("todayColor");
    if !today.is_empty() {
        st.color = today.to_owned();
    }
    let zones: Vec<ClockZone> = h
        .list("zones")
        .iter()
        .map(|z| {
            let tz = z.get("tz").and_then(Value::as_str).unwrap_or("");
            ClockZone { tz: zone_index(tz), label: z.get("label").and_then(Value::as_str).unwrap_or("").into(), city: city(tz).into() }
        })
        .collect();
    super::sync(&st.zones, zones);
    let tz2 = o.str("tz2");
    ui.set_clock(ClockData {
        show: o.pick("show") as i32,
        hours: o.pick("hours") as i32,
        seconds: o.flag("seconds"),
        blink: o.flag("blink"),
        date_style: o.pick("dateStyle") as i32,
        weekday: o.flag("weekday"),
        layout: o.pick("layout") as i32,
        align: o.pick("align") as i32,
        weight: o.pick("weight") as i32,
        scale: o.num("scale"),
        highlight: o.flag("highlight"),
        click: o.flag("click"),
        // Not one of the picker's zones (written by hand): none shows, as in Settings.
        tz2: match (tz2.is_empty(), zone_index(tz2)) {
            (true, _) => 0,
            (false, -1) => -1,
            (false, i) => i + 1,
        },
        tz2_label: o.str("tz2Label").into(),
        pop_click: raw.get("popClick").and_then(Value::as_bool) == Some(true),
        calendar: h.flag("calendar"),
        title: h.flag("title"),
        week_numbers: h.flag("weekNumbers"),
        first_day: h.pick("firstDay") as i32,
        highlight_today: h.flag("highlightToday"),
        today_custom: !today.is_empty(),
        today_color: super::kit::parse_hex(&st.color).unwrap_or(Color::from_rgb_u8(0x4f, 0x9d, 0xff)),
        dim_weekends: h.flag("dimWeekends"),
        date_line: h.pick("dateLine") as i32,
        time: h.flag("time"),
        pop_hours: h.pick("hours") as i32,
        pop_seconds: h.flag("seconds"),
        zones: ModelRc::from(st.zones.clone()),
        week_number: h.flag("weekNumber"),
        day_of_year: h.flag("dayOfYear"),
        progress: h.flag("progress"),
        pop_scale: h.num("scale"),
    });
}

/// `Quick.act` (clock.slint): Some(now) when `opts` changed (now: write at once, else with the
/// next write: a label being typed).
fn act(opts: &mut Value, o: &Opts, name: &str, i: i32, v: i32, text: &str, st: &mut dyn Any) -> Option<bool> {
    let st = st.downcast_mut::<State>()?;
    match name {
        // The second zone: 0 none, else 1 + its index.
        "tz2" => {
            let tz = if v <= 0 { "" } else { *ZONES.get(usize::try_from(v - 1).ok()?)? };
            super::set_path(opts, "tz2", json!(tz));
            Some(true)
        }
        // Today's colour: the accent (0) or the custom one (1), which is kept meanwhile.
        "today" => {
            let c = if v == 1 { st.color.clone() } else { String::new() };
            super::set_path(opts, "hover.todayColor", json!(c));
            Some(true)
        }
        "zone-tz" | "zone-label" | "zone-remove" | "zone-add" => {
            let mut zones: Vec<Value> = o.obj("hover").list("zones").to_vec();
            let at = usize::try_from(i).ok();
            match name {
                "zone-add" if zones.len() < 5 => zones.push(json!({ "tz": NEW_ZONE, "label": "" })),
                "zone-remove" => {
                    let at = at.filter(|&k| k < zones.len())?;
                    zones.remove(at);
                }
                "zone-tz" => {
                    let tz = ZONES.get(usize::try_from(v).ok()?)?;
                    set_zone(zones.get_mut(at?)?, "tz", tz);
                }
                "zone-label" => set_zone(zones.get_mut(at?)?, "label", text),
                _ => return None,
            }
            super::set_path(opts, "hover.zones", Value::Array(zones));
            Some(name != "zone-label")
        }
        _ => None,
    }
}

/// One field of a zone (an element that isn't one becomes one).
fn set_zone(z: &mut Value, k: &str, v: &str) {
    if !z.is_object() {
        *z = json!({ "tz": NEW_ZONE, "label": "" });
    }
    if let Some(m) = z.as_object_mut() {
        m.insert(k.to_owned(), json!(v));
    }
}

/// Every part of the panel off: no panel (widgets/clock.rs `pop`).
fn pop_empty(o: &Opts) -> bool {
    let h = o.obj("hover");
    h.str("dateLine") == "none" && !h.flag("time") && !h.flag("calendar") && h.list("zones").is_empty() && !h.flag("weekNumber") && !h.flag("dayOfYear") && !h.flag("progress")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zones() {
        assert_eq!(ZONES.first(), Some(&"America/Los_Angeles"));
        assert_eq!(ZONES.last(), Some(&"UTC"));
        assert!(ZONES.len() > 20 && ZONES.contains(&NEW_ZONE));
        assert!(ZONES.iter().all(|z| !z.is_empty() && !z.contains(' ')));
        assert_eq!(city("America/Argentina/Buenos_Aires"), "Buenos Aires");
        assert_eq!(city("UTC"), "UTC");
    }

    #[test]
    fn zone_edits() {
        let schema = crate::widgets::schemas::clock();
        let mut st = state();
        let mut opts = json!({});
        let read = |o: &Value| schema.read(o);
        assert_eq!(act(&mut opts, &read(&json!({})), "zone-add", 0, 0, "", st.as_mut()), Some(true));
        assert_eq!(opts["hover"]["zones"], json!([{ "tz": NEW_ZONE, "label": "" }]));
        let tokyo = zone_index("Asia/Tokyo");
        let o = read(&opts);
        assert_eq!(act(&mut opts, &o, "zone-tz", 0, tokyo, "", st.as_mut()), Some(true));
        let o = read(&opts);
        assert_eq!(act(&mut opts, &o, "zone-label", 0, 0, "Office", st.as_mut()), Some(false));
        assert_eq!(opts["hover"]["zones"], json!([{ "tz": "Asia/Tokyo", "label": "Office" }]));
        let o = read(&opts);
        assert_eq!(act(&mut opts, &o, "zone-remove", 3, 0, "", st.as_mut()), None);
        assert_eq!(act(&mut opts, &o, "zone-remove", 0, 0, "", st.as_mut()), Some(true));
        assert_eq!(opts["hover"]["zones"], json!([]));
        // Five at most.
        for _ in 0..7 {
            let o = read(&opts);
            act(&mut opts, &o, "zone-add", 0, 0, "", st.as_mut());
        }
        assert_eq!(opts["hover"]["zones"].as_array().map(Vec::len), Some(5));
    }

    #[test]
    fn second_zone_and_today() {
        let schema = crate::widgets::schemas::clock();
        let mut st = state();
        let mut opts = json!({ "hover": { "todayColor": "#ff8a50" } });
        let o = schema.read(&opts);
        assert_eq!(act(&mut opts, &o, "tz2", 0, 1, "", st.as_mut()), Some(true));
        assert_eq!(opts["tz2"], json!(ZONES[0]));
        assert_eq!(act(&mut opts, &o, "tz2", 0, 0, "", st.as_mut()), Some(true));
        assert_eq!(opts["tz2"], json!(""));
        // The custom colour is kept while the accent is picked.
        st.downcast_mut::<State>().unwrap().color = "#ff8a50".into();
        act(&mut opts, &o, "today", 0, 0, "", st.as_mut());
        assert_eq!(opts["hover"]["todayColor"], json!(""));
        act(&mut opts, &o, "today", 0, 1, "", st.as_mut());
        assert_eq!(opts["hover"]["todayColor"], json!("#ff8a50"));
    }

    #[test]
    fn empty_panel() {
        let schema = crate::widgets::schemas::clock();
        assert!(!pop_empty(&schema.read(&json!({}))));
        let off = json!({ "hover": { "calendar": false, "dateLine": "none", "time": false, "weekNumber": false, "dayOfYear": false } });
        assert!(pop_empty(&schema.read(&off)));
        let zone = json!({ "hover": { "calendar": false, "dateLine": "none", "time": false, "weekNumber": false, "dayOfYear": false, "zones": [{ "tz": "UTC", "label": "" }] } });
        assert!(!pop_empty(&schema.read(&zone)));
    }
}
