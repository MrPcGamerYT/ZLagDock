//! "Meetings" in the quick editor (ui/quick/agenda.slint): its options into `AgendaData`, old saves
//! brought up to date (`migrate`), and what is its own: which
//! calendars are on, the calendar link (a secret: Windows' Credential Manager), the
//! Microsoft 365 sign-in (a code to enter at Microsoft's page; a thread waits for
//! it and saves it), "Check" (the calendars read now, as the
//! widget will) and the automatic sizes. The rest goes through the editor's generic setters,
//! checked against its options.json (widgets/agenda.rs).
use super::Port;
use crate::ui::{AgendaData, QuickSheet};
use crate::widgets::Inbox;
use crate::widgets::schema::Opts;
use zlagdock_core::secrets::{secret_has, secret_set};
use zlagdock_core::sources::agenda::{self as cal, DeviceCode};
use serde_json::{Map, Value, json};
use std::any::Any;
use std::time::{Duration, Instant};

pub(super) const PORT: Port = Port {
    kind: "agenda",
    schema: crate::widgets::schemas::agenda,
    migrate,
    state,
    fill,
    act,
    tick,
    pop_empty: super::never,
    pop_opts: true,
};

/// Where meetings come from.
const SOURCES: [&str; 3] = ["outlook", "ics", "graph"];
/// The secrets: the calendar link(s), the Microsoft 365 sign-in.
const ICS: &str = "agenda_ics";
const GRAPH: &str = "agenda_graph";
/// How long a sign-in is waited for, and how often it's looked for meanwhile.
const SIGN_IN_FOR: Duration = Duration::from_secs(15 * 60);
const POLL: Duration = Duration::from_secs(2);
/// An own size starts here when "Automatic" is turned off.
const ICON_SIZE: i32 = 30;
const TEXT_SIZE: i32 = 13;

fn tr(es: bool, en: &'static str, sp: &'static str) -> &'static str {
    if es { sp } else { crate::lang::en(en) }
}

/// A core error code (`ics_http:404`…) in words.
fn err_text(code: &str, es: bool) -> String {
    let (key, n) = code.split_once(':').unwrap_or((code, ""));
    let s = match key {
        "outlook_closed" => tr(es, "Outlook isn't running", "Outlook está cerrado"),
        "outlook_missing" => tr(es, "Classic Outlook isn't installed", "Outlook clásico no está instalado"),
        "outlook_new" => tr(
            es,
            "The new Outlook isn't keeping an offline copy: turn it on in Outlook › Settings › General › Offline",
            "El Outlook nuevo no guarda copia sin conexión: actívala en Outlook › Configuración › General › Sin conexión",
        ),
        "ics_none" => tr(es, "No calendar link saved", "Falta el enlace del calendario"),
        "ics_net" => tr(es, "Couldn't download the calendar", "No se pudo descargar el calendario"),
        "ics_http" => tr(es, "The calendar link failed ({n})", "El enlace del calendario falló ({n})"),
        "ics_parse" => tr(es, "The link isn't a calendar", "El enlace no es un calendario"),
        "graph_client" => tr(es, "Microsoft 365 needs a client ID", "Falta el Id. de aplicación de Microsoft 365"),
        "graph_signin" => tr(es, "Sign in to Microsoft 365", "Inicia sesión en Microsoft 365"),
        "graph_net" => tr(es, "Couldn't reach Microsoft 365", "Sin conexión con Microsoft 365"),
        "graph_http" => tr(es, "Microsoft 365 error {n}", "Error de Microsoft 365 {n}"),
        "graph_error" => tr(es, "Microsoft 365 error", "Error de Microsoft 365"),
        "graph_timeout" => tr(es, "The sign-in code expired", "El código de inicio de sesión caducó"),
        _ => return code.to_owned(),
    };
    s.replace("{n}", n)
}

/// A calendar's short name in the check's result.
fn name(src: &str) -> &str {
    match src {
        "outlook" => "Outlook",
        "ics" => "iCal",
        "graph" => "Microsoft 365",
        s => s,
    }
}

/// "Check"'s result: meetings today and tomorrow, and (calendar, error code) for those that failed.
type Found = (usize, Vec<(String, String)>);

/// What the meetings widget keeps while its editor is open.
struct State {
    es: bool,
    /// Whether the calendar link and the sign-in are saved, asked once (and after each change).
    ics: Option<bool>,
    graph: Option<bool>,
    /// A sign-in under way: its code, until when it's waited for, when to look again.
    device: Option<(DeviceCode, Instant)>,
    poll: Option<Instant>,
    /// Why a sign-in couldn't start, in words.
    sign_err: String,
    starting: Inbox<(String, String, Result<DeviceCode, String>)>,
    testing: bool,
    found: Option<Found>,
    tests: Inbox<Found>,
}

fn state() -> Box<dyn Any> {
    Box::new(State {
        es: true,
        ics: None,
        graph: None,
        device: None,
        poll: None,
        sign_err: String::new(),
        starting: Inbox::new(),
        testing: false,
        found: None,
        tests: Inbox::new(),
    })
}

fn fill(ui: &QuickSheet, o: &Opts, raw: &Value, es: bool, st: &mut dyn Any) {
    let Some(st) = st.downcast_mut::<State>() else { return };
    st.es = es;
    let sources = o.strings("sources");
    let on = |s: &str| sources.contains(&s);
    let ics = *st.ics.get_or_insert_with(|| secret_has(ICS.into()));
    let graph = *st.graph.get_or_insert_with(|| secret_has(GRAPH.into()));
    let (code, url) = st.device.as_ref().map_or((String::new(), String::new()), |(d, _)| (d.user_code.clone(), d.url.clone()));
    let test_hint = match &st.found {
        Some((n, errors)) => std::iter::once(tr(es, "{n} meetings today and tomorrow", "{n} reuniones hoy y mañana").replace("{n}", &n.to_string()))
            .chain(errors.iter().map(|(s, e)| format!("{}: {}", name(s), err_text(e, es))))
            .collect::<Vec<_>>()
            .join(" · "),
        None => tr(es, "Reads the calendars now, as the widget will", "Lee los calendarios ahora, como lo hará el widget").to_owned(),
    };
    let h = o.obj("hover");
    ui.set_agenda(AgendaData {
        outlook: on("outlook"),
        ics: on("ics"),
        graph: on("graph"),
        ics_saved: ics,
        client: o.str("graphClient").into(),
        tenant: o.str("graphTenant").into(),
        client_ok: !o.str("graphClient").trim().is_empty(),
        signed_in: graph,
        code: code.into(),
        url: url.into(),
        sign_err: st.sign_err.as_str().into(),
        testing: st.testing,
        test_hint: test_hint.into(),
        test_warn: st.found.as_ref().is_some_and(|f| !f.1.is_empty()),
        can_test: !sources.is_empty(),
        ahead: o.num("ahead"),
        soon: o.num("soon"),
        idle: o.pick("idle") as i32,
        titles: o.flag("titles"),
        clean_titles: o.flag("cleanTitles"),
        max_title: o.num("maxTitle"),
        show_free: o.flag("showFree"),
        layout: o.pick("layout") as i32,
        show_icon: o.flag("showIcon"),
        icon_size: o.num("iconSize"),
        text_size: o.num("textSize"),
        progress: o.flag("progress"),
        click_join: o.flag("clickJoin"),
        pop_click: raw.get("popClick").and_then(Value::as_bool) == Some(true),
        tomorrow: h.flag("tomorrow"),
        past: h.flag("past"),
        location: h.flag("location"),
    });
}

/// `Quick.act` (agenda.slint):
/// - "src": calendar `text` on (`i` 1, to the end of `sources`) or off;
/// - "ics": the calendar link saved (`v` 1, the link in `text`) or removed (`v` 0);
/// - "signin": a Microsoft 365 sign-in started; "copy": its code copied and its page opened;
///   "signout": the sign-in forgotten;
/// - "test": the calendars read now;
/// - "iconAuto" / "textAuto": the icon's / text's size automatic (`i` 1: 0) or its own.
///
/// Secrets go to Windows' Credential Manager, never into the options.
fn act(opts: &mut Value, o: &Opts, name: &str, i: i32, v: i32, text: &str, st: &mut dyn Any) -> Option<bool> {
    let st = st.downcast_mut::<State>()?;
    match name {
        "src" => {
            if !SOURCES.contains(&text) {
                return None;
            }
            let mut sources: Vec<&str> = o.strings("sources").into_iter().filter(|s| *s != text).collect();
            if i == 1 {
                sources.push(text);
            }
            super::set_path(opts, "sources", json!(sources));
            Some(true)
        }
        "iconAuto" => {
            super::set_path(opts, "iconSize", json!(if i == 1 { 0 } else { ICON_SIZE }));
            Some(true)
        }
        "textAuto" => {
            super::set_path(opts, "textSize", json!(if i == 1 { 0 } else { TEXT_SIZE }));
            Some(true)
        }
        "ics" => {
            let link = (v == 1).then(|| text.trim().to_owned()).filter(|l| !l.is_empty());
            if v == 1 && link.is_none() {
                return None;
            }
            if let Err(e) = secret_set(ICS.into(), link) {
                eprintln!("quick editor: the calendar link couldn't be saved: {e}");
            }
            st.ics = Some(secret_has(ICS.into()));
            None
        }
        "signin" if st.device.is_none() => {
            st.sign_err.clear();
            let (client, tenant, inbox) = (o.str("graphClient").to_owned(), o.str("graphTenant").to_owned(), st.starting.clone());
            std::thread::spawn(move || {
                let r = cal::graph_device_start(&client, &tenant);
                inbox.put((client, tenant, r));
            });
            None
        }
        "copy" => {
            let (d, _) = st.device.as_ref()?;
            crate::platform::clipboard_set(&d.user_code);
            if d.url.starts_with("https://") {
                zlagdock_core::shell::apps::launch(d.url.clone());
            }
            None
        }
        "signout" => {
            if let Err(e) = secret_set(GRAPH.into(), None) {
                eprintln!("quick editor: the Microsoft 365 sign-in couldn't be removed: {e}");
            }
            st.graph = Some(secret_has(GRAPH.into()));
            None
        }
        "test" if !st.testing => {
            st.testing = true;
            st.found = None;
            let sources: Vec<String> = o.strings("sources").into_iter().map(str::to_owned).collect();
            let (client, tenant, inbox) = (o.str("graphClient").to_owned(), o.str("graphTenant").to_owned(), st.tests.clone());
            // Today and tomorrow, as the dock asks.
            std::thread::spawn(move || {
                let now = cal::now();
                let today = cal::Tz::local().map_or(now - now.rem_euclid(86_400), |z| z.day_start(now));
                let a = cal::agenda(&sources, today, today + 2 * 86_400, &client, &tenant);
                inbox.put((a.meetings.len(), a.errors));
            });
            None
        }
        _ => None,
    }
}

/// A sign-in that started (or couldn't), "Check"'s result, and, while signing in, whether it's done.
fn tick(st: &mut dyn Any, now: Instant) -> (bool, Option<Instant>) {
    let Some(st) = st.downcast_mut::<State>() else { return (false, None) };
    let mut refill = false;
    if let Some((client, tenant, r)) = st.starting.take() {
        match r {
            Ok(d) => {
                // Microsoft is waited for on its own thread, which saves the sign-in (even if the
                // editor closes meanwhile, as Settings').
                let wait = d.clone();
                std::thread::spawn(move || {
                    if let Err(e) = cal::graph_device_wait(&client, &tenant, &wait) {
                        eprintln!("agenda: Microsoft 365 sign-in: {e}");
                    }
                });
                st.device = Some((d, now + SIGN_IN_FOR));
                st.poll = Some(now + POLL);
            }
            Err(e) => {
                st.sign_err = tr(st.es, "Couldn't start signing in: {e}", "No se pudo empezar a iniciar sesión: {e}").replace("{e}", &err_text(&e, st.es));
            }
        }
        refill = true;
    }
    if let Some(found) = st.tests.take() {
        st.testing = false;
        st.found = Some(found);
        refill = true;
    }
    if let (Some(until), Some(at)) = (st.device.as_ref().map(|d| d.1), st.poll)
        && now >= at
    {
        let saved = secret_has(GRAPH.into());
        if saved || now >= until {
            st.graph = Some(saved);
            st.device = None;
            st.poll = None;
            refill = true;
        } else {
            st.poll = Some(now + POLL);
        }
    }
    (refill, st.poll)
}

/// Old saves: an older separate "Highlight" switch (`alert`) off meant never (`soon`
/// 0 now); `sources` keeps the known calendars, once each.
fn migrate(v: &mut Value) {
    if !v.is_object() {
        *v = Value::Object(Map::new());
    }
    let Some(o) = v.as_object_mut() else { return };
    if o.remove("alert") == Some(Value::Bool(false)) {
        o.insert("soon".into(), json!(0));
    }
    if let Some(list) = o.get("sources").and_then(Value::as_array) {
        let mut out: Vec<&str> = Vec::new();
        for s in list.iter().filter_map(Value::as_str) {
            if SOURCES.contains(&s) && !out.contains(&s) {
                out.push(s);
            }
        }
        let out = json!(out);
        o.insert("sources".into(), out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn migrated(mut v: Value) -> Value {
        migrate(&mut v);
        let once = v.clone();
        migrate(&mut v);
        assert_eq!(v, once, "a second pass changes nothing");
        v
    }

    #[test]
    fn old_saves() {
        let v = migrated(json!({"alert": false, "soon": 15, "sources": ["ics", "x", "ics", 3, "outlook"]}));
        assert_eq!((&v["soon"], &v["sources"]), (&json!(0), &json!(["ics", "outlook"])));
        assert!(v.get("alert").is_none());
        assert_eq!(migrated(json!({"alert": true, "soon": 15}))["soon"], json!(15));
        let o = crate::widgets::schemas::agenda().read(&migrated(json!(null)));
        assert_eq!(o.strings("sources"), ["outlook"]);
    }

    #[test]
    fn errors_in_words() {
        assert_eq!(err_text("ics_http:404", true), "El enlace del calendario falló (404)");
        assert_eq!(err_text("graph_signin", false), "Sign in to Microsoft 365");
        // Unknown: the code itself, as Settings.
        assert_eq!(err_text("weird:1", false), "weird:1");
    }

    #[test]
    fn calendars_on_and_off() {
        let mut v = json!({"sources": ["outlook"]});
        let run = |v: &mut Value, name: &str, i: i32, text: &str| {
            let o = crate::widgets::schemas::agenda().read(&v.clone());
            act(v, &o, name, i, 0, text, state().as_mut())
        };
        run(&mut v, "src", 1, "graph");
        run(&mut v, "src", 1, "outlook");
        assert_eq!(v["sources"], json!(["graph", "outlook"]));
        run(&mut v, "src", 0, "graph");
        assert_eq!(v["sources"], json!(["outlook"]));
        assert_eq!(run(&mut v, "src", 1, "nope"), None);
        run(&mut v, "iconAuto", 0, "");
        run(&mut v, "textAuto", 1, "");
        assert_eq!((&v["iconSize"], &v["textSize"]), (&json!(30), &json!(0)));
    }
}
