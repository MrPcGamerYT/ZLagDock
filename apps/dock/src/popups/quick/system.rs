//! The system widget in the quick editor (ui/quick/system.slint): its options into `SystemData`,
//! old saves brought up to date (`migrate`), and what is its own: the lists with an
//! order (the card's metrics, the panel's blocks and footer lines), each
//! metric's own format, the normal colour's switch. The rest goes through the editor's generic
//! setters, checked against its options.json (widgets/system.rs).
//!
//! A metric this PC can't read is greyed out with why: what
//! it has is probed once per editor on a worker thread (zlagdock_core's `sensors`, which leaves the
//! dock's sampler alone).
use super::{Port, sync};
use super::kit::parse_hex;
use crate::ui::{QuickSheet, SysLook, KitItem, KitOrderRow, SysStyle, SystemData};
use crate::widgets::Inbox;
use crate::widgets::schema::Opts;
use zlagdock_core::sources::system::{Sensors, sensors};
use serde_json::{Map, Value, json};
use slint::{Color, ModelRc, VecModel};
use std::any::Any;
use std::rc::Rc;
use std::time::Instant;

pub(super) const PORT: Port =
    Port { kind: "system", schema: crate::widgets::schemas::system, migrate, state, fill, act, tick, pop_empty, pop_opts: true };

/// Everything the widget can show, in the default display order.
const METRICS: [&str; 11] = ["cpu", "cores", "cpuTemp", "ram", "gpu", "gpuTemp", "gpuMem", "disk", "diskSpace", "net", "battery"];
/// The panel's lines at the bottom.
const FOOTER: [&str; 5] = ["gpuName", "uptime", "ram", "disk", "net"];
/// `format`'s values, and a metric's own.
const FORMATS: [&str; 6] = ["rings", "bars", "text", "graph", "columns", "dots"];

/// What metric `k` can look like: the last two, only the processors.
fn formats(k: &str) -> &'static [&'static str] {
    &FORMATS[..if k == "cores" { 6 } else { 4 }]
}
/// What the card shows out of the box (options.json `show`).
const DEFAULT_SHOW: [&str; 4] = ["cpu", "ram", "gpu", "battery"];
/// The v1 hover list (`cards`): blocks and the two footer lines in one.
const CARDS: [&str; 9] = ["cpu", "gpu", "ram", "gpuMem", "disk", "net", "battery", "gpuName", "uptime"];
/// The normal colour a switched-on "Normal color" starts with.
const OK: &str = "#4cd277";

fn tr(es: bool, en: &'static str, sp: &'static str) -> &'static str {
    if es { sp } else { crate::lang::en(en) }
}

/// A metric's name.
fn metric(k: &str, es: bool) -> &'static str {
    match k {
        "cpu" => tr(es, "CPU usage", "Uso de CPU"),
        "cores" => tr(es, "CPU usage per core", "Uso de CPU por núcleo"),
        "cpuTemp" => tr(es, "CPU temperature", "Temperatura de CPU"),
        "ram" => tr(es, "Memory", "Memoria"),
        "gpu" => tr(es, "GPU usage", "Uso de GPU"),
        "gpuTemp" => tr(es, "GPU temperature", "Temperatura de GPU"),
        "gpuMem" => tr(es, "GPU memory (VRAM)", "Memoria de GPU (VRAM)"),
        "disk" => tr(es, "Disk activity", "Actividad del disco"),
        "diskSpace" => tr(es, "Disk space (every drive)", "Espacio en disco (todas las unidades)"),
        "net" => tr(es, "Network (download)", "Red (descarga)"),
        "battery" => tr(es, "Battery", "Batería"),
        _ => "",
    }
}

/// A footer line's name.
fn foot(k: &str, es: bool) -> &'static str {
    match k {
        "gpuName" => tr(es, "Graphics card name", "Nombre de la gráfica"),
        "uptime" => tr(es, "Uptime", "Tiempo encendido"),
        "ram" => tr(es, "Memory used", "Memoria usada"),
        "disk" => tr(es, "Free disk space", "Espacio libre en disco"),
        "net" => tr(es, "Network speeds", "Velocidades de red"),
        _ => "",
    }
}

/// Why metric `k` can't show on this PC, "" if it can.
fn why(k: &str, s: &Sensors, es: bool) -> &'static str {
    match k {
        "battery" if !s.battery => tr(es, "This PC has no battery", "Este PC no tiene batería"),
        "cpuTemp" if !s.cpu_temp => tr(es, "Windows doesn't expose a CPU sensor on this PC", "Windows no da un sensor de CPU en este PC"),
        "gpuTemp" if !s.gpu_temp => tr(es, "Your GPU driver doesn't report it", "El driver de tu gráfica no la informa"),
        "gpu" | "gpuMem" if !s.gpu => tr(es, "No dedicated GPU found", "No se encontró una gráfica dedicada"),
        _ => "",
    }
}

/// What the system widget keeps while its editor is open.
struct State {
    /// What this PC can read (None: not known yet: nothing greyed out).
    sensors: Option<Sensors>,
    asked: bool,
    inbox: Inbox<Sensors>,
    /// The lists' rows, updated in place (a switch slides, a row moves, without rebuilding them).
    show: Rc<VecModel<KitOrderRow>>,
    styles: Rc<VecModel<SysStyle>>,
    plain: Rc<VecModel<KitItem>>,
    metrics: Rc<VecModel<KitOrderRow>>,
    footer: Rc<VecModel<KitOrderRow>>,
}

fn state() -> Box<dyn Any> {
    Box::new(State {
        sensors: None,
        asked: false,
        inbox: Inbox::new(),
        show: Rc::new(VecModel::default()),
        styles: Rc::new(VecModel::default()),
        plain: Rc::new(VecModel::default()),
        metrics: Rc::new(VecModel::default()),
        footer: Rc::new(VecModel::default()),
    })
}

/// Metric `k`'s own style (its index in [`formats`]), if it has one.
fn own_style(o: &Opts, k: &str) -> Option<usize> {
    let f = o.value("styles").get(k)?.as_str()?.to_owned();
    formats(k).iter().position(|x| *x == f)
}

/// The metrics on the bar without a style of their own.
fn plain(o: &Opts) -> Vec<&'static str> {
    let show = o.strings("show");
    show.iter().filter_map(|s| METRICS.into_iter().find(|k| k == s)).filter(|k| own_style(o, k).is_none()).collect()
}

/// An ordered list's rows: the items of `list` in its order, then the others of `all`.
fn rows(list: &[&str], all: &[&str], label: &dyn Fn(&str) -> &'static str, why: &dyn Fn(&str) -> &'static str) -> Vec<KitOrderRow> {
    super::kit::order_rows(list, all, &|k| label(k).to_owned(), &|k| why(k).to_owned())
}

/// A colour option, or `def` (0xrrggbb) if it isn't one.
fn colour(s: &str, def: u32) -> Color {
    parse_hex(s).unwrap_or(Color::from_rgb_u8((def >> 16) as u8, (def >> 8) as u8, def as u8))
}

/// The look's options (warnings, normal colour).
fn look(o: &Opts) -> SysLook {
    let ok = o.str("okColor");
    SysLook {
        colors: o.pick("colors") as i32,
        ok: !ok.is_empty(),
        ok_color: colour(ok, 0x4cd277),
        warn_use: o.num("warnUse"),
        crit_use: o.num("critUse"),
        warn_temp: o.num("warnTemp"),
        crit_temp: o.num("critTemp"),
        warn_bat: o.num("warnBat"),
        crit_bat: o.num("critBat"),
        warn_color: colour(o.str("warnColor"), 0xf5b301),
        crit_color: colour(o.str("critColor"), 0xff5a5f),
    }
}

fn fill(ui: &QuickSheet, o: &Opts, raw: &Value, es: bool, st: &mut dyn Any) {
    let Some(st) = st.downcast_mut::<State>() else { return };
    let sensors = st.sensors;
    let missing = move |k: &str| sensors.as_ref().map_or("", |s| why(k, s, es));
    let h = o.obj("hover");
    let show = o.strings("show");
    sync(&st.show, rows(&show, &METRICS, &|k| metric(k, es), &missing));
    sync(&st.metrics, rows(&h.strings("metrics"), &METRICS, &|k| metric(k, es), &missing));
    sync(&st.footer, rows(&h.strings("footer"), &FOOTER, &|k| foot(k, es), &|_| ""));
    let styles = o.value("styles");
    let own = |k: &str| styles.get(k).and_then(Value::as_str);
    sync(
        &st.styles,
        show.iter().filter(|k| METRICS.contains(*k)).filter_map(|k| Some(SysStyle { key: (*k).into(), label: metric(k, es).into(), style: own_style(o, k)? as i32 })).collect(),
    );
    sync(&st.plain, plain(o).into_iter().map(|k| KitItem { label: metric(k, es).into(), ..Default::default() }).collect());
    let format = o.pick("format");
    ui.set_system(SystemData {
        show: ModelRc::from(st.show.clone()),
        format: format as i32,
        labels: o.flag("labels"),
        // Bars and text stack, or go on one line; what a ring or a graph says goes with it, or beside it.
        stacks: o.flag("labels") && !show.is_empty() || show.iter().filter(|k| **k != "cores" && matches!(own(k).filter(|f| FORMATS.contains(f)).unwrap_or(FORMATS[format.min(3)]), "bars" | "text")).count() > 1,
        layout: o.pick("layout") as i32,
        spacing: o.pick("spacing") as i32,
        graph: FORMATS[format.min(3)] == "graph" || METRICS.iter().any(|k| own(k) == Some("graph")),
        history: o.num("history"),
        styles: ModelRc::from(st.styles.clone()),
        plain: ModelRc::from(st.plain.clone()),
        units: o.flag("units"),
        temp_unit: o.pick("tempUnit") as i32,
        net_unit: o.pick("netUnit") as i32,
        net_dir: o.pick("netDir") as i32,
        look: look(o),
        metrics: ModelRc::from(st.metrics.clone()),
        pop_style: h.pick("style") as i32,
        pop_labels: h.flag("labels"),
        pop_history: h.num("history"),
        columns: h.num("columns") as i32,
        precision: h.num("precision") as i32,
        det_temp: h.flag("detTemp"),
        det_used: h.flag("detUsed"),
        det_disk: h.pick("detDisk") as i32,
        det_net_up: h.flag("detNetUp"),
        det_charging: h.flag("detCharging"),
        footer: ModelRc::from(st.footer.clone()),
        pop_units: h.flag("units"),
        pop_temp_unit: h.pick("tempUnit") as i32,
        pop_net_unit: h.pick("netUnit") as i32,
        pop_look: look(&h),
        pop_click: raw.get("popClick").and_then(Value::as_bool) == Some(true),
    });
}

/// `Quick.act` (system.slint):
/// - "show" | "hover.metrics" | "hover.footer" (a list's path) with the item `text` and `i`: 0 off,
///   1 on (to the end), 2 up, 3 down;
/// - "style" with the metric `text` and `i`: its own style, or -1: the one of the rest; "style-add":
///   the `i`th of [`plain`] gets its own, for now the one of the rest;
/// - "ok" with the prefix `text` ("" the card's, "hover." the panel's) and `i`: the normal colour
///   on (`OK`'s green) or off ("").
fn act(opts: &mut Value, o: &Opts, name: &str, i: i32, _v: i32, text: &str, _st: &mut dyn Any) -> Option<bool> {
    match name {
        "show" | "hover.metrics" | "hover.footer" => {
            let all: &[&str] = if name == "hover.footer" { &FOOTER } else { &METRICS };
            if !all.contains(&text) {
                return None;
            }
            let now = match name.strip_prefix("hover.") {
                Some(k) => o.obj("hover").strings(k).into_iter().map(str::to_owned).collect::<Vec<_>>(),
                None => o.strings(name).into_iter().map(str::to_owned).collect(),
            };
            let list = super::kit::order_act(&now, text, i)?;
            super::set_path(opts, name, json!(list));
            Some(true)
        }
        "style" => {
            if !METRICS.contains(&text) {
                return None;
            }
            let mut styles = o.value("styles").as_object().cloned().unwrap_or_default();
            match usize::try_from(i) {
                Err(_) => _ = styles.remove(text),
                Ok(f) => _ = styles.insert(text.to_owned(), json!(formats(text).get(f)?)),
            }
            super::set_path(opts, "styles", Value::Object(styles));
            Some(true)
        }
        "style-add" => {
            let k = *plain(o).get(usize::try_from(i).ok()?)?;
            act(opts, o, "style", o.pick("format") as i32, 0, k, _st)
        }
        "ok" if text.is_empty() || text == "hover." => {
            super::set_path(opts, &format!("{text}okColor"), json!(if i == 1 { OK } else { "" }));
            Some(true)
        }
        _ => None,
    }
}

/// Ask once what this PC can read; show it when it comes.
fn tick(st: &mut dyn Any, _now: Instant) -> (bool, Option<Instant>) {
    let Some(st) = st.downcast_mut::<State>() else { return (false, None) };
    if !st.asked {
        st.asked = true;
        let inbox = st.inbox.clone();
        std::thread::spawn(move || inbox.put(sensors()));
    }
    match st.inbox.take() {
        Some(s) => {
            st.sensors = Some(s);
            (true, None)
        }
        None => (false, None),
    }
}

/// No blocks and no lines at the bottom: no panel (widgets/system.rs `pop`).
fn pop_empty(o: &Opts) -> bool {
    let h = o.obj("hover");
    h.list("metrics").is_empty() && h.list("footer").is_empty()
}

/// JavaScript's truthiness of a JSON value.
fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0 && !f.is_nan()),
        Value::String(s) => !s.is_empty(),
        Value::Array(_) | Value::Object(_) => true,
    }
}

/// `v`'s strings that are in `all`, each once, in their order. None: `v`
/// isn't a list.
fn pick(v: Option<&Value>, all: &[&str]) -> Option<Vec<String>> {
    let mut out: Vec<String> = Vec::new();
    for s in v?.as_array()?.iter().filter_map(Value::as_str) {
        if all.contains(&s) && !out.iter().any(|x| x == s) {
            out.push(s.to_owned());
        }
    }
    Some(out)
}

/// Old saves: the keys saved before the card / hover split (`cards`, `cardStyle`,
/// one switch per metric) become today's, and the lists and `styles` are cut to what is known.
fn migrate(v: &mut Value) {
    let src = v.as_object().cloned().unwrap_or_default();
    let mut raw = src.clone();
    let fresh = !src.get("hover").is_some_and(Value::is_object); // saved before the split
    // The card. The first version had one switch per metric.
    let show = pick(src.get("show"), &METRICS).unwrap_or_else(|| {
        let old = ["cpu", "ram", "battery"];
        if !src.contains_key("show") && old.iter().any(|k| src.contains_key(*k)) {
            old.iter().filter(|k| src.get(**k).is_none_or(|x| x.is_null() || truthy(x))).map(|k| k.to_string()).collect()
        } else {
            DEFAULT_SHOW.iter().map(|k| k.to_string()).collect()
        }
    });
    // Used to be shown in METRICS' order whatever the list said.
    let show: Vec<String> = if fresh { METRICS.iter().filter(|k| show.iter().any(|s| s == *k)).map(|k| k.to_string()).collect() } else { show };
    raw.insert("show".into(), json!(show));
    let mut styles = Map::new();
    if let Some(old) = src.get("styles").and_then(Value::as_object) {
        for k in METRICS {
            if let Some(f) = old.get(k).and_then(Value::as_str)
                && formats(k).contains(&f)
            {
                styles.insert(k.into(), json!(f));
            }
        }
    }
    raw.insert("styles".into(), Value::Object(styles));
    // The panel: its own keys, or what the old top-level ones meant.
    let mut h = Map::new();
    if fresh {
        if let Some(cards) = pick(src.get("cards"), &CARDS) {
            let line = |k: &String| k == "gpuName" || k == "uptime";
            h.insert("metrics".into(), json!(cards.iter().filter(|k| !line(*k)).collect::<Vec<_>>()));
            h.insert("footer".into(), json!(cards.iter().filter(|k| line(*k)).collect::<Vec<_>>()));
            // An empty list used to mean "no panel".
            if cards.is_empty() && !src.contains_key("pop") {
                raw.insert("pop".into(), json!(false));
            }
        }
        if src.get("cardStyle").and_then(Value::as_str) == Some("bar") {
            h.insert("style".into(), json!("bar"));
        }
    } else if let Some(old) = src.get("hover").and_then(Value::as_object) {
        h = old.clone();
        // Not a list: the default (Settings writes null, which reads the same).
        for (k, all) in [("metrics", &METRICS[..]), ("footer", &FOOTER[..])] {
            match pick(old.get(k), all) {
                Some(l) => _ = h.insert(k.into(), json!(l)),
                None => _ = h.remove(k),
            }
        }
    }
    raw.insert("hover".into(), Value::Object(h));
    for k in ["cards", "cardStyle", "cpu", "ram", "battery"] {
        raw.remove(k);
    }
    *v = Value::Object(raw);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn migrated(v: Value) -> Value {
        let mut v = v;
        migrate(&mut v);
        let once = v.clone();
        migrate(&mut v);
        assert_eq!(v, once, "migrate twice: the same");
        v
    }

    #[test]
    fn old_saves_as_settings_migrates_them() {
        // Nothing saved: the defaults.
        assert_eq!(migrated(json!({})), json!({ "show": ["cpu", "ram", "gpu", "battery"], "styles": {}, "hover": {} }));
        // One switch per metric (v0).
        let v = migrated(json!({ "cpu": true, "ram": false }));
        assert_eq!(v["show"], json!(["cpu", "battery"]));
        assert!(v.get("cpu").is_none() && v.get("ram").is_none());
        // v1: `cards` / `cardStyle`; `show` in METRICS' order, unknown ones dropped.
        let v = migrated(json!({ "show": ["net", "cpu", "nope", "cpu"], "format": "bars", "cards": ["gpu", "uptime"], "cardStyle": "bar", "styles": { "cpu": "graph", "net": "pie" } }));
        assert_eq!(v["show"], json!(["cpu", "net"]));
        assert_eq!(v["styles"], json!({ "cpu": "graph" }));
        assert_eq!(v["hover"], json!({ "metrics": ["gpu"], "footer": ["uptime"], "style": "bar" }));
        assert!(v.get("cards").is_none() && v.get("cardStyle").is_none());
        // An empty v1 list: no panel.
        assert_eq!(migrated(json!({ "cards": [] }))["pop"], json!(false));
        // Today's: kept as saved, lists cut to what's known.
        let v = migrated(json!({ "show": ["net", "cpu"], "hover": { "metrics": ["disk", "x"], "footer": 3, "labels": false } }));
        assert_eq!(v["show"], json!(["net", "cpu"]));
        assert_eq!(v["hover"], json!({ "metrics": ["disk"], "labels": false }));
    }

    #[test]
    fn lists_as_metric_list() {
        let schema = crate::widgets::schemas::system();
        let mut st = state();
        let mut opts = migrated(json!({ "show": ["cpu", "ram"] }));
        let mut run = |opts: &mut Value, name: &str, i: i32, k: &str| {
            let o = schema.read(opts);
            let mut d = opts.clone();
            let r = act(&mut d, &o, name, i, 0, k, st.as_mut());
            *opts = d;
            r
        };
        assert_eq!(run(&mut opts, "show", 1, "net"), Some(true));
        assert_eq!(opts["show"], json!(["cpu", "ram", "net"]));
        assert_eq!(run(&mut opts, "show", 2, "net"), Some(true));
        assert_eq!(opts["show"], json!(["cpu", "net", "ram"]));
        assert_eq!(run(&mut opts, "show", 2, "cpu"), None); // the first can't go up
        assert_eq!(run(&mut opts, "show", 3, "ram"), None); // the last can't go down
        assert_eq!(run(&mut opts, "show", 0, "cpu"), Some(true));
        assert_eq!(opts["show"], json!(["net", "ram"]));
        assert_eq!(run(&mut opts, "show", 1, "nope"), None);
        assert_eq!(run(&mut opts, "hover.footer", 1, "net"), Some(true));
        assert_eq!(opts["hover"]["footer"], json!(["gpuName", "uptime", "net"]));
        assert_eq!(run(&mut opts, "hover.footer", 1, "cpu"), None); // not a footer line
        assert_eq!(run(&mut opts, "style", 3, "net"), Some(true));
        assert_eq!(opts["styles"], json!({ "net": "graph" }));
        assert_eq!(plain(&schema.read(&opts)), ["ram"]);
        assert_eq!(run(&mut opts, "style-add", 1, ""), None);
        assert_eq!(run(&mut opts, "style-add", 0, ""), Some(true));
        assert_eq!(opts["styles"], json!({ "net": "graph", "ram": "rings" }));
        assert_eq!(run(&mut opts, "style", -1, "ram"), Some(true));
        assert_eq!(run(&mut opts, "style", -1, "net"), Some(true));
        assert_eq!(opts["styles"], json!({}));
        assert_eq!(run(&mut opts, "style", 4, "net"), None);
        assert_eq!(run(&mut opts, "ok", 1, "hover."), Some(true));
        assert_eq!(opts["hover"]["okColor"], json!(OK));
        assert_eq!(run(&mut opts, "ok", 0, "hover."), Some(true));
        assert_eq!(opts["hover"]["okColor"], json!(""));
        assert_eq!(run(&mut opts, "ok", 1, "other."), None);
    }

    #[test]
    fn rows_on_first_then_off() {
        let r = rows(&["ram", "cpu"], &METRICS, &|k| metric(k, true), &|k| if k == "battery" { "x" } else { "" });
        assert_eq!(r.len(), METRICS.len());
        assert_eq!((r[0].key.as_str(), r[0].on, r[0].first, r[0].last), ("ram", true, true, false));
        assert_eq!((r[1].key.as_str(), r[1].on, r[1].first, r[1].last), ("cpu", true, false, true));
        assert_eq!((r[2].key.as_str(), r[2].on, r[2].first, r[2].last), ("cores", false, false, false));
        assert_eq!(r.last().map(|x| x.why.as_str()), Some("x"));
        let none = rows(&[], &FOOTER, &|k| foot(k, false), &|_| "");
        assert!(none.iter().all(|x| !x.on && !x.first && !x.last));
    }

    #[test]
    fn why_as_settings() {
        let none = Sensors::default();
        assert_eq!(why("battery", &none, true), "Este PC no tiene batería");
        assert_eq!(why("gpuMem", &none, false), "No dedicated GPU found");
        assert_eq!(why("cpu", &none, true), "");
        let all = Sensors { battery: true, cpu_temp: true, gpu: true, gpu_temp: true };
        assert!(METRICS.iter().all(|k| why(k, &all, true).is_empty()));
    }

    #[test]
    fn empty_panel() {
        let schema = crate::widgets::schemas::system();
        assert!(!pop_empty(&schema.read(&json!({}))));
        assert!(pop_empty(&schema.read(&json!({ "hover": { "metrics": [], "footer": [] } }))));
    }
}
