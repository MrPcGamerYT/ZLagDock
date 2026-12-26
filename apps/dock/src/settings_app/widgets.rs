//! The Widgets page's own (ui/settings/widgets.slint): the list laid out line by line the way
//! the bar groups the widgets, the map of its bubbles, what a drag or an arrow does to them, the
//! gallery and a type's detail, adding one (its options.json's defaults), removing one (with
//! Undo), and a widget's editor: the bar's quick editor's own [`Session`] on these settings
//! ([`Kept`]), so both edit a widget the same way. A tray icon taken out onto the bar opens the
//! Tray page's editor. The dock's "Customize widget…" for a type without pages of its own, and
//! `--settings widgets <id>`, open on the widget ([`WidgetsPage::focus`]).
//!
//! Everything shown follows the store (`Cfg.rev`): the bar's menu, another page or a template
//! changing the widgets shows here at once, and an editor whose widget went closes.
use super::cfg::Store;
use super::search::fold;
use crate::bar::layout::laid_out;
use crate::lang::is_es;
use crate::popups::menu::Edit;
use crate::popups::quick::{self, Book, Session, kit};
use crate::ui::{Cfg, KitPop, Nav, Quick, QuickSheet, SettingsUi, Tray, WBubble, WCat, WChip, WData, WLine, WSection, WType, WidgetsOpts};
use super::samples::{Samples, as_shown};
use crate::widgets::{card_key, widget_type};
use zlagdock_core::settings::{self, Place, Settings, WidgetInstance};
use serde_json::{Map, Value};
use slint::{Color, ComponentHandle, Model, ModelRc, SharedString, VecModel, Weak};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The list's search shows from this many widgets on.
const SEARCH_FROM: usize = 6;
/// How long "<name> removed" and its Undo stay.
const UNDO_FOR: Duration = Duration::from_secs(6);
/// "Placement"'s items, in widgets.slint's order (and the quick editor's).
const PLACES: [Place; 4] = [Place::BeforeStart, Place::Dock, Place::Bubble, Place::Tray];
/// Room above a section's title (after the one before), and between two bubbles' boxes.
const SECTION_GAP: f32 = 16.0;
const BOX_GAP: f32 = 8.0;
/// The previews' icons, px (their bar is 14 more, widgets::scale): a row's card, a gallery card's,
/// and the detail's and editor's (widgets.slint's `icon`s).
const ROW_ICON: f32 = 24.0;
const TYPE_ICON: f32 = 28.0;
const BIG_ICON: f32 = 34.0;

/// A type of the gallery (every type but Windows' tray icons, which are taken
/// out of the tray instead) and its category.
struct Gal {
    kind: &'static str,
    cat: &'static str,
}

/// The gallery's order.
const GALLERY: [Gal; 12] = [
    Gal { kind: "ai", cat: "ai" },
    Gal { kind: "clock", cat: "time" },
    Gal { kind: "media", cat: "media" },
    Gal { kind: "weather", cat: "time" },
    Gal { kind: "system", cat: "system" },
    Gal { kind: "display", cat: "system" },
    Gal { kind: "agenda", cat: "time" },
    Gal { kind: "peripherals", cat: "system" },
    Gal { kind: "desktop", cat: "system" },
    Gal { kind: "privacy", cat: "system" },
    Gal { kind: "clipboard", cat: "tools" },
    Gal { kind: "command", cat: "tools" },
];

/// The categories: id, name (English, Spanish), tint.
const CATS: [(&str, &str, &str, u32); 5] = [
    ("time", "Date & weather", "Fecha y tiempo", 0x4ea8ff),
    ("media", "Media", "Multimedia", 0xff5f8f),
    ("system", "System", "Sistema", 0x38c98a),
    ("ai", "AI", "IA", 0xa77bff),
    ("tools", "Tools", "Herramientas", 0xf5a524),
];

/// A type's line under its name, English and Spanish.
fn desc(kind: &str) -> Option<(&'static str, &'static str)> {
    Some(match kind {
        "ai" => ("Plan limits, spend and balance of more than 40 AI providers", "Límites, gasto y saldo de más de 40 proveedores de IA"),
        "clock" => ("Time and date, with an optional second time zone", "Hora y fecha, con una segunda zona horaria opcional"),
        "media" => ("What's playing in Spotify, your browser or any media app, with controls", "Lo que suena en Spotify, el navegador o cualquier app, con controles"),
        "weather" => ("Current weather and the next hours (Open-Meteo)", "El tiempo actual y las próximas horas (Open-Meteo)"),
        "system" => ("CPU, GPU, temperatures, memory, disk, network and battery at a glance", "CPU, GPU, temperaturas, memoria, disco, red y batería de un vistazo"),
        "display" => ("Brightness, contrast, input, refresh rate and HDR of every monitor", "Brillo, contraste, entrada, frecuencia y HDR de cada monitor"),
        "agenda" => (
            "Your next meeting with a countdown, today's agenda and one-click Join (Outlook, Microsoft 365, Google...)",
            "Tu próxima reunión con cuenta atrás, la agenda del día y Unirse con un clic (Outlook, Microsoft 365, Google...)",
        ),
        "peripherals" => (
            "The battery of your mouse, keyboard, headset or controller: Bluetooth, USB or its wireless receiver",
            "La batería de tu ratón, teclado, auriculares o mando: por Bluetooth, USB o su receptor inalámbrico",
        ),
        "desktop" => ("Windows' button to show the desktop, wherever you want it", "El botón de Windows para ver el escritorio, donde quieras"),
        "awake" => ("Keeps the PC from sleeping for a while, until a time or until you turn it off", "Evita que el PC se suspenda un rato, hasta una hora concreta o hasta que lo desactives"),
        "privacy" => ("Shows when an app uses your microphone or camera, and mutes the microphone in one click", "Avisa cuando una app usa el micrófono o la cámara, y silencia el micrófono con un clic"),
        "clipboard" => ("What you've copied, to pin it and paste it again, also as plain text", "Lo que has copiado, para anclarlo y volver a pegarlo, también como texto sin formato"),
        "command" => ("The output of a command or script of yours, refreshed every few seconds", "La salida de un comando o script tuyo, actualizada cada pocos segundos"),
        "sound" => ("Volume, output device, per-app mixer and microphone", "Volumen, dispositivo de salida, mezclador por aplicación y micrófono"),
        "battery" => ("Charge, time left, Windows' power mode and, if you want, what drains it", "Carga, tiempo restante, modo de energía de Windows y, si quieres, lo que más gasta"),
        "network" => (
            "Your connection: the Wi-Fi and its signal, the address and the speed, with Wi-Fi buttons",
            "Tu conexión: el Wi-Fi y su señal, la dirección y la velocidad, con botones de Wi-Fi",
        ),
        "bluetooth" => ("Whether it's on, the connected devices and their battery", "Si está activado, los dispositivos conectados y su batería"),
        "notifications" => ("Windows 11's bell: how many notifications wait, and Do not disturb", "La campana de Windows 11: cuántas notificaciones hay y No molestar"),
        "keyboard" => ("The language of the layout in use, and the list to switch to another", "El idioma de la distribución en uso y la lista para cambiar a otra"),
        _ => return None,
    })
}

/// English or Spanish.
fn tr(es: bool, en: &str, sp: &str) -> SharedString {
    (if es { sp } else { crate::lang::en(en) }).into()
}

/// A type's name (its type when it's unknown: a newer Z LAG Dock's).
fn type_name(kind: &str, es: bool) -> String {
    widget_type(kind).map_or(kind.to_owned(), |t| (if es { t.es } else { crate::lang::en(t.en) }).to_owned())
}

/// A type's line, "" when it has none.
fn type_desc(kind: &str, es: bool) -> &'static str {
    desc(kind).map_or("", |(en, sp)| if es { sp } else { crate::lang::en(en) })
}

fn glyph(kind: &str) -> SharedString {
    widget_type(kind).map_or("", |t| t.icon).into()
}


/// A category's name ("all" and "unused" too); an unknown one by its id.
fn cat_name(c: &str, es: bool) -> String {
    match c {
        "all" => tr(es, "All", "Todos").into(),
        "unused" => tr(es, "Not added", "Sin añadir").into(),
        _ => CATS.iter().find(|x| x.0 == c).map_or(c.to_owned(), |x| (if es { x.2 } else { crate::lang::en(x.1) }).to_owned()),
    }
}

/// A category's tint (a new one: Z LAG Dock's blue, as the accent by default).
fn tint(c: &str) -> Color {
    let v = CATS.iter().find(|x| x.0 == c).map_or(0x4f9dff, |x| x.3);
    Color::from_rgb_u8((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

/// A place's name in settings.json (drop targets are "place:<it>").
fn place_key(p: Place) -> &'static str {
    match p {
        Place::BeforeStart => "beforeStart",
        Place::Dock => "dock",
        Place::Bubble => "bubble",
        Place::Tray => "tray",
    }
}

fn place_of(k: &str) -> Option<Place> {
    PLACES.iter().copied().find(|&p| place_key(p) == k)
}

/// A bubble's key that's a card of widgets ("w:<id>", "g:<group>"), not Start's, the apps' or the tray's.
fn is_card(k: &str) -> bool {
    k.starts_with("w:") || k.starts_with("g:")
}

/// The widgets sharing card `k` (bubble widgets only), in the list's order.
fn in_card<'a>(s: &'a Settings, k: &str) -> Vec<&'a WidgetInstance> {
    s.widgets.iter().filter(|w| w.place == Place::Bubble && card_key(w) == k).collect()
}

/// Every bubble on the bar in the order it draws them (as the bar's
/// layout.rs `bubble_order` places them): the saved `bubbleOrder` first, then a new Start bubble on
/// the left, each new card right after the main bar, the rest at the end.
fn bubble_keys(s: &Settings) -> Vec<String> {
    let mut present: Vec<String> = vec!["main".into()];
    if s.split_start {
        present.push("start".into());
    }
    if s.split_tray {
        present.push("tray".into());
    }
    for w in s.widgets.iter().filter(|w| w.place == Place::Bubble) {
        let k = card_key(w);
        if !present.contains(&k) {
            present.push(k);
        }
    }
    let mut out: Vec<String> = Vec::new();
    for k in &s.bubble_order {
        if present.contains(k) && !out.contains(k) {
            out.push(k.clone());
        }
    }
    for k in present {
        if out.contains(&k) {
            continue;
        }
        if k == "start" {
            out.insert(0, k);
        } else if is_card(&k) {
            let at = out.iter().position(|x| x == "main").map_or(out.len(), |m| m + 1);
            out.insert(at, k);
        } else {
            out.push(k);
        }
    }
    out
}

/// Bubble `key` one place left (`by` -1) or right (1) on the bar; the whole order is saved.
/// False: it's at that end already.
fn move_bubble(s: &mut Settings, key: &str, by: i32) -> bool {
    let mut keys = bubble_keys(&laid_out(s));
    let Some(i) = keys.iter().position(|k| k == key) else { return false };
    let j = i as i64 + by as i64;
    if j < 0 || j >= keys.len() as i64 {
        return false;
    }
    keys.swap(i, j as usize);
    s.bubble_order = keys;
    true
}

/// What the list's search looks in: the type's name and line (its type, unknown).
fn search_text(w: &WidgetInstance, es: bool) -> String {
    match widget_type(&w.kind) {
        Some(_) => format!("{} {}", type_name(&w.kind, es), type_desc(&w.kind, es)),
        None => w.kind.clone(),
    }
}

/// A widget's row: its name, icon and line (failed; a tray icon taken out, or hidden; else its
/// type's line).
fn row(s: &Settings, w: &WidgetInstance, es: bool) -> WLine {
    let known = widget_type(&w.kind).is_some();
    let line = match settings::icon_of(&w.kind) {
        _ if !known => tr(es, "This widget failed", "Este widget ha fallado"),
        Some(icon) if s.tray_system.get(icon).is_some_and(|i| !i.show) => tr(es, "Hidden", "Oculto"),
        Some(_) => tr(es, "Tray icon taken out onto the bar", "Icono de la bandeja sacado a la barra"),
        None => type_desc(&w.kind, es).into(),
    };
    WLine {
        kind: 2,
        id: w.id.as_str().into(),
        title: type_name(&w.kind, es).into(),
        glyph: glyph(&w.kind),
        bad: !known,
        line,
        ..Default::default()
    }
}

/// A section's title ("In bubbles · 3"): room above it unless it's the first line.
fn head(out: &mut Vec<WLine>, title: SharedString, n: usize) {
    let gap = if out.is_empty() { 0.0 } else { SECTION_GAP };
    out.push(WLine { kind: 0, title, count: format!("· {n}").into(), gap, ..Default::default() });
}

/// Widgets `ws` in box `home`, a rule between two; `opens`: the first one opens the box (no
/// header above it).
fn rows(out: &mut Vec<WLine>, s: &Settings, ws: &[&WidgetInstance], home: &str, opens: bool, es: bool) {
    for (n, w) in ws.iter().enumerate() {
        out.push(WLine { home: home.into(), first: opens && n == 0, last: n + 1 == ws.len(), sep: n > 0, ..row(s, w, es) });
    }
}

/// A place to drop on (an empty section, a bubble of its own).
fn hint(out: &mut Vec<WLine>, home: &str, text: SharedString, gap: f32) {
    out.push(WLine { kind: 3, id: home.into(), home: home.into(), title: text, gap, ..Default::default() });
}

/// The list, line by line, for search `q`, while widget `drag` is
/// dragged (the boxes it can go to show, empty ones too). In bubbles: a box per card in the bar's
/// order, each with its header (its number, which side of the apps, its arrows); then "a bubble of
/// its own" while one could get it. Before Start and in the tray: when something's there or being
/// dragged; after the apps: always, unless the search hides it. Nothing matching: says so.
fn lines(s: &Settings, q: &str, drag: Option<&str>, es: bool) -> Vec<WLine> {
    let needle = fold(q.trim());
    let matches = |w: &WidgetInstance| needle.is_empty() || fold(&search_text(w, es)).contains(&needle);
    let at = |p: Place| s.widgets.iter().filter(|w| w.place == p).collect::<Vec<_>>();
    let keys = bubble_keys(s);
    let cards: Vec<&String> = keys.iter().filter(|k| is_card(k)).collect();
    let main = keys.iter().position(|k| k == "main");
    let dragged = drag.and_then(|id| s.widgets.iter().find(|w| w.id == id));
    let mut out = Vec::new();

    if cards.iter().any(|k| in_card(s, k).into_iter().any(matches)) {
        head(&mut out, tr(es, "In bubbles", "En burbujas"), cards.len());
        let mut boxes = 0;
        for (n, k) in cards.iter().enumerate() {
            let ws: Vec<&WidgetInstance> = in_card(s, k).into_iter().filter(|w| matches(w)).collect();
            if ws.is_empty() {
                continue;
            }
            let i = keys.iter().position(|x| x == *k).unwrap_or(0);
            let side = if main.is_some_and(|m| i < m) { tr(es, "left of the apps", "a la izquierda de las apps") } else { tr(es, "right of the apps", "a la derecha de las apps") };
            let home = format!("card:{k}");
            out.push(WLine {
                kind: 1,
                id: k.as_str().into(),
                home: home.as_str().into(),
                title: format!("{} {} · {side}", tr(es, "Bubble", "Burbuja"), n + 1).into(),
                first: true,
                gap: if boxes > 0 { BOX_GAP } else { 0.0 },
                left: i > 0,
                right: i + 1 < keys.len(),
                ..Default::default()
            });
            boxes += 1;
            rows(&mut out, s, &ws, &home, false, es);
        }
        // It could have a bubble of its own: it's elsewhere, or shares its card.
        if dragged.is_some_and(|d| d.place != Place::Bubble || in_card(s, &card_key(d)).len() > 1) {
            hint(&mut out, "own", tr(es, "Drop it here for a bubble of its own.", "Suéltalo aquí para darle su propia burbuja."), BOX_GAP);
        }
    }

    let places = [
        (Place::BeforeStart, ("Before Start", "Antes de Inicio"), ("Drag a widget here to place it to the left of Start.", "Arrastra aquí un widget para colocarlo a la izquierda de Inicio.")),
        (Place::Dock, ("After the apps", "Después de las apps"), ("Drag a widget here to place it after the apps.", "Arrastra aquí un widget para colocarlo después de las apps.")),
        (Place::Tray, ("In the tray", "En la bandeja"), ("Drop it here to put it in the tray.", "Suéltalo aquí para ponerlo en la bandeja.")),
    ];
    // In the Islands design (`laid_out`) every widget is in one.
    for (p, title, empty) in places.into_iter().filter(|_| !s.islands()) {
        let all = at(p);
        let ws: Vec<&WidgetInstance> = all.iter().copied().filter(|w| matches(w)).collect();
        let shown = if p == Place::Dock { needle.is_empty() || !ws.is_empty() } else { !ws.is_empty() || dragged.is_some_and(|d| d.place != p) };
        if !shown {
            continue;
        }
        head(&mut out, tr(es, title.0, title.1), all.len());
        let home = format!("place:{}", place_key(p));
        if ws.is_empty() {
            hint(&mut out, &home, tr(es, empty.0, empty.1), 0.0);
        } else {
            rows(&mut out, s, &ws, &home, true, es);
        }
    }

    if !s.widgets.iter().any(matches) {
        let q = q.trim();
        let text = if es { format!("Nada coincide con «{q}».") } else { format!("Nothing matches “{q}”.") };
        let gap = if out.is_empty() { 0.0 } else { SECTION_GAP };
        out.push(WLine { kind: 4, title: text.into(), gap, ..Default::default() });
    }
    out
}

/// A widget on the map.
fn chip(w: &WidgetInstance, es: bool) -> WChip {
    WChip { kind: 0, id: w.id.as_str().into(), text: type_name(&w.kind, es).into(), glyph: glyph(&w.kind), n: 0 }
}

/// Start's or an app's tile (`n`: which), a dim label, a separator.
fn piece(kind: i32, text: SharedString, n: i32) -> WChip {
    WChip { kind, text, n, ..Default::default() }
}

/// The map: the bar's bubbles in its order with what's in each. A bar that isn't
/// a floating pill has one bubble: everything is in it.
fn map(s: &Settings, es: bool) -> Vec<WBubble> {
    let merged = !s.floating || s.full_width;
    let keys = if merged { vec!["main".to_owned()] } else { bubble_keys(s) };
    let chips = |f: &dyn Fn(&WidgetInstance) -> bool| s.widgets.iter().filter(|w| f(w)).map(|w| chip(w, es)).collect::<Vec<_>>();
    let before = chips(&|w: &WidgetInstance| w.place == Place::BeforeStart);
    let dock = chips(&|w: &WidgetInstance| w.place == Place::Dock || (merged && w.place == Place::Bubble));
    let tray = chips(&|w: &WidgetInstance| w.place == Place::Tray);
    let sep = || piece(4, SharedString::new(), 0);
    // Start: the widgets before it, a separator, its tile.
    let start = |v: &mut Vec<WChip>| {
        if !before.is_empty() {
            v.extend(before.iter().cloned());
            v.push(sep());
        }
        v.push(piece(1, SharedString::new(), 0));
    };
    keys.iter()
        .map(|k| {
            let mut v = Vec::new();
            match k.as_str() {
                "start" => {
                    start(&mut v);
                    v.push(piece(3, tr(es, "Start", "Inicio"), 0));
                }
                "tray" if tray.is_empty() => v.push(piece(3, tr(es, "Tray", "Bandeja"), 0)),
                "tray" => v.extend(tray.iter().cloned()),
                "main" => {
                    if merged || !s.split_start {
                        start(&mut v);
                    }
                    v.extend((0..3).map(|n| piece(2, SharedString::new(), n)));
                    v.push(piece(3, tr(es, "Apps", "Apps"), 0));
                    if !dock.is_empty() {
                        v.push(sep());
                        v.extend(dock.iter().cloned());
                    }
                    if (merged || !s.split_tray) && !tray.is_empty() {
                        v.push(sep());
                        v.extend(tray.iter().cloned());
                    }
                }
                k => v.extend(in_card(s, k).into_iter().map(|w| chip(w, es))),
            }
            WBubble { key: k.as_str().into(), items: ModelRc::new(VecModel::from(v)) }
        })
        .collect()
}

/// The bubbles a new widget can join: one per card in the
/// list's order, by the widgets in it ("Clock + Weather"), with the widget it joins (the card's
/// last: the new one goes after it).
fn joinable(s: &Settings, es: bool) -> Vec<(String, String)> {
    let mut keys: Vec<String> = Vec::new();
    let mut ids: Vec<String> = Vec::new();
    for w in s.widgets.iter().filter(|w| w.place == Place::Bubble) {
        let k = card_key(w);
        match keys.iter().position(|x| *x == k) {
            Some(i) => ids[i] = w.id.clone(),
            None => {
                keys.push(k);
                ids.push(w.id.clone());
            }
        }
    }
    keys.iter()
        .zip(ids)
        .map(|(k, id)| (in_card(s, k).into_iter().map(|w| type_name(&w.kind, es)).collect::<Vec<_>>().join(" + "), id))
        .collect()
}

/// A widget of type `kind` with its type's defaults: the gallery's and the detail's previews.
fn fresh(kind: &str) -> WidgetInstance {
    WidgetInstance { id: format!("type:{kind}"), kind: kind.into(), place: Place::Bubble, group: None, opts: quick::defaults(kind).unwrap_or(Value::Null) }
}

/// Widget `id`'s card for icons of `icon` px, as the bar draws it on sample data (nothing for a
/// hidden tray icon or a type this Z LAG Dock doesn't know).
fn card_of(samples: &Samples, s: &Settings, id: &str, icon: f32) -> WData {
    s.widgets.iter().find(|w| w.id == id).and_then(|w| as_shown(s, w)).and_then(|w| samples.show(&w.id, &w, s, icon)).map(|x| x.card).unwrap_or_default()
}

/// A type of the gallery as its card and detail show it.
fn card(s: &Settings, g: &Gal, es: bool) -> WType {
    let opts = quick::defaults(g.kind).unwrap_or(Value::Null);
    WType {
        kind: g.kind.into(),
        name: type_name(g.kind, es).into(),
        desc: type_desc(g.kind, es).into(),
        glyph: glyph(g.kind),
        cat: cat_name(g.cat, es).into(),
        tint: tint(g.cat),
        used: s.widgets.iter().filter(|w| w.kind == g.kind).count() as i32,
        // Its panel, as the pointer shows it with its defaults (some are off until turned on).
        pops: quick::has_panel(g.kind) && opts.get("pop") != Some(&Value::Bool(false)),
        ..Default::default()
    }
}

/// The gallery for chip `cat` and search `q`: the chips (all, the categories
/// with types, not added) with their counts; the types shown, a section per category under "All"
/// without a search, else one grid; whether each card names its category.
fn gallery(s: &Settings, cat: usize, q: &str, es: bool) -> (Vec<WCat>, Vec<WSection>, bool) {
    let used = |kind: &str| s.widgets.iter().any(|w| w.kind == kind);
    let in_cat = |g: &Gal, c: &str| c == "all" || g.cat == c || (c == "unused" && !used(g.kind));
    let chips: Vec<&str> = std::iter::once("all").chain(CATS.iter().map(|c| c.0).filter(|c| GALLERY.iter().any(|g| g.cat == *c))).chain(std::iter::once("unused")).collect();
    let cats = chips.iter().map(|c| WCat { id: (*c).into(), name: cat_name(c, es).into(), n: GALLERY.iter().filter(|g| in_cat(g, c)).count() as i32 }).collect();
    let c = chips.get(cat).copied().unwrap_or("all");
    let needle = fold(q.trim());
    let shown: Vec<&Gal> = GALLERY
        .iter()
        .filter(|g| in_cat(g, c) && fold(&format!("{} {} {}", type_name(g.kind, es), type_desc(g.kind, es), cat_name(g.cat, es))).contains(&needle))
        .collect();
    let model = |gs: Vec<&&Gal>| ModelRc::new(VecModel::from(gs.into_iter().map(|g| card(s, g, es)).collect::<Vec<_>>()));
    let grouped = c == "all" && needle.is_empty();
    let sections = if shown.is_empty() {
        Vec::new()
    } else if grouped {
        CATS.iter()
            .filter_map(|(id, ..)| {
                let gs: Vec<&&Gal> = shown.iter().filter(|g| g.cat == *id).collect();
                (!gs.is_empty()).then(|| WSection { title: cat_name(id, es).into(), tint: tint(id), types: model(gs) })
            })
            .collect()
    } else {
        vec![WSection { title: SharedString::new(), tint: tint(""), types: model(shown.iter().collect()) }]
    };
    (cats, sections, !grouped && (c == "all" || c == "unused"))
}

/// A new widget of type `kind` at `place` with its type's defaults, in
/// `mate`'s bubble if one is given: its id.
fn add(s: &mut Settings, kind: &str, place: Place, mate: Option<&str>) -> String {
    let opts = quick::defaults(kind).unwrap_or_else(|| Value::Object(Map::new()));
    let id = settings::add_widget(s, kind, place, opts);
    if place == Place::Bubble
        && let Some(m) = mate
    {
        Edit::Join(id.clone(), m.to_owned()).apply(s);
    }
    id
}

/// Widget `id` dropped on `target`: another bubble joins it; "own" a
/// bubble of its own; a place, the end of it, out of any bubble. A tray icon taken out, dropped on
/// the tray, goes back in it (as on the bar: bar/arrange.rs).
fn drop_on(s: &mut Settings, id: &str, target: &str) {
    let Some(i) = s.widgets.iter().position(|w| w.id == id) else { return };
    let icon = settings::icon_of(&s.widgets[i].kind);
    if target == "place:tray"
        && let Some(name) = icon
    {
        settings::put_back(s, name);
    } else if let Some(k) = target.strip_prefix("card:") {
        let mate = in_card(&laid_out(s), k).first().map(|w| w.id.clone());
        if let Some(mate) = mate {
            Edit::Join(id.to_owned(), mate).apply(s);
        }
    } else if target == "own" {
        if s.widgets[i].place == Place::Bubble {
            Edit::Leave(id.to_owned()).apply(s);
        } else {
            (s.widgets[i].place, s.widgets[i].group) = (Place::Bubble, None);
        }
    } else if let Some(p) = target.strip_prefix("place:").and_then(place_of) {
        let mut w = s.widgets.remove(i);
        (w.place, w.group) = (p, None);
        s.widgets.push(w);
    }
}

/// Widgets `a` and `b` trade places in the list (a drag past a neighbour). False: one is gone.
fn swap(s: &mut Settings, a: &str, b: &str) -> bool {
    let (Some(i), Some(j)) = (s.widgets.iter().position(|w| w.id == a), s.widgets.iter().position(|w| w.id == b)) else { return false };
    s.widgets.swap(i, j);
    true
}

/// Settings' store as a widget editor's book: read as the pages read it, every change saved at
/// once (the bar follows), shown on every page.
struct Kept(Store);

impl Book for Kept {
    fn now(&self) -> Arc<Settings> {
        Arc::new(self.0.current())
    }

    fn update(&self, f: &mut dyn FnMut(&mut Settings)) {
        let mut s = self.0.current();
        f(&mut s);
        self.0.replace(s);
    }
}

/// The widget whose editor is open, its session (None: its type didn't load), and the options and
/// settings' revision its preview last showed.
struct Editing {
    id: String,
    session: Option<Session>,
    shown: Option<(Value, i32)>,
}

#[derive(Default)]
struct State {
    /// The list's search, and the row being dragged.
    mine: String,
    dragging: Option<String>,
    /// The widget just removed, where it was, until when Undo shows.
    removed: Option<(WidgetInstance, usize, Instant)>,
    /// The gallery's search and chip; the detail's "Group with" (the widget each item joins; ""
    /// its own bubble).
    query: String,
    cat: usize,
    mates: Vec<String>,
    edit: Option<Editing>,
    /// The store's revision last shown.
    rev: Option<i32>,
}

struct Page {
    ui: Weak<SettingsUi>,
    store: Store,
    st: RefCell<State>,
    lines: Rc<VecModel<WLine>>,
    bubbles: Rc<VecModel<WBubble>>,
    cats: Rc<VecModel<WCat>>,
    sections: Rc<VecModel<WSection>>,
    /// The previews (the bar's drawings on sample data): the rows', the gallery's, the detail's
    /// and the editor's.
    rows: Samples,
    types: Samples,
    detail: Samples,
    editor: Samples,
}

pub struct WidgetsPage(Rc<Page>);

impl WidgetsPage {
    pub fn new(ui: &SettingsUi, store: &Store) -> Self {
        let p = Rc::new(Page {
            ui: ui.as_weak(),
            store: store.clone(),
            st: Default::default(),
            lines: Default::default(),
            bubbles: Default::default(),
            cats: Default::default(),
            sections: Default::default(),
            rows: Default::default(),
            types: Default::default(),
            detail: Default::default(),
            editor: Default::default(),
        });
        let o = ui.global::<WidgetsOpts>();
        o.set_lines(ModelRc::from(p.lines.clone()));
        o.set_bubbles(ModelRc::from(p.bubbles.clone()));
        o.set_cats(ModelRc::from(p.cats.clone()));
        o.set_sections(ModelRc::from(p.sections.clone()));
        let me = p.clone();
        o.on_search(move |t| {
            me.st.borrow_mut().mine = t.into();
            me.list();
        });
        let me = p.clone();
        o.on_gallery(move || me.gallery());
        let me = p.clone();
        o.on_open(move |id| {
            me.open(&id);
        });
        let me = p.clone();
        o.on_move_bubble(move |key, by| me.move_bubble(&key, by));
        let me = p.clone();
        o.on_swap(move |a, b| {
            me.write(|s| swap(s, &a, &b));
            me.list();
        });
        let me = p.clone();
        o.on_grabbed(move |id| {
            me.st.borrow_mut().dragging = Some(id.into());
            me.list();
        });
        let me = p.clone();
        o.on_dropped(move |id, target| {
            me.st.borrow_mut().dragging = None;
            if !target.is_empty() {
                me.write(|s| drop_on(s, &id, &target));
            }
            me.list();
        });
        let me = p.clone();
        o.on_undo(move || me.undo());
        let me = p.clone();
        o.on_find(move |t| {
            me.st.borrow_mut().query = t.into();
            me.list();
        });
        let me = p.clone();
        o.on_pick_cat(move |i| {
            me.st.borrow_mut().cat = usize::try_from(i).unwrap_or(0);
            me.list();
        });
        let me = p.clone();
        o.on_detail(move |kind| me.detail(&kind));
        let me = p.clone();
        o.on_add(move |kind, place, mate| me.add(&kind, place, mate));
        let me = p.clone();
        o.on_remove(move || me.remove());
        p.list();
        WidgetsPage(p)
    }

    /// "page\titem" for this page (`--settings widgets <id>`, "Customize widget…" of a type
    /// without pages of its own): widget `id`'s editor.
    pub fn focus(&self, id: &str) {
        self.0.open(id);
    }

    /// Write what the editor has pending (leaving the window, closing Settings), before the
    /// store's own flush.
    pub fn flush(&self) {
        let Some(ui) = self.0.ui.upgrade() else { return };
        if let Some(x) = self.0.st.borrow_mut().edit.as_mut().and_then(|e| e.session.as_mut()) {
            x.flush(&ui.global::<QuickSheet>(), true);
        }
    }

    /// Each frame: the eyedropper's pick, the editor's queued changes and its writes that came
    /// due, an editor closed (what's pending written), Undo's time running out, the settings
    /// shown again when they changed.
    pub fn frame(&self) {
        self.0.frame();
    }

    /// When the editor wants the next frame (a write due, a search's answer), or Undo goes.
    pub fn due(&self) -> Option<Instant> {
        let st = self.0.st.borrow();
        let wake = st.edit.as_ref().and_then(|e| e.session.as_ref()).and_then(Session::next_wake);
        [wake, st.removed.as_ref().map(|r| r.2)].into_iter().flatten().min()
    }
}

impl Page {
    /// Change the settings (saved at once).
    fn write<R>(&self, f: impl FnOnce(&mut Settings) -> R) -> R {
        let mut s = self.store.current();
        let r = f(&mut s);
        self.store.replace(s);
        r
    }

    /// Show the settings as they are now: the list (rows changed in place, so a row being dragged
    /// keeps the pointer), the map, the gallery.
    fn list(&self) {
        let Some(ui) = self.ui.upgrade() else { return };
        let s = self.store.current();
        let s = laid_out(&s); // as the bar shows them
        let es = is_es(&s.lang);
        let o = ui.global::<WidgetsOpts>();
        let mut st = self.st.borrow_mut();
        let mut rows = lines(&s, &st.mine, st.dragging.as_deref(), es);
        for l in rows.iter_mut().filter(|l| l.kind == 2) {
            l.card = card_of(&self.rows, &s, &l.id, ROW_ICON);
        }
        self.rows.prune();
        quick::sync(&self.lines, rows);
        quick::sync(&self.bubbles, map(&s, es));
        o.set_count(s.widgets.len() as i32);
        o.set_searchable(s.widgets.len() >= SEARCH_FROM);
        if let Some(id) = &st.dragging
            && let Some(i) = self.lines.iter().position(|l| l.kind == 2 && l.id.as_str() == id)
        {
            o.set_drag_i(i as i32);
        }
        let (cats, sections, show_cat) = gallery(&s, st.cat, &st.query, es);
        for sec in &sections {
            for i in 0..sec.types.row_count() {
                let Some(mut t) = sec.types.row_data(i) else { continue };
                let w = fresh(&t.kind);
                t.card = self.types.show(&w.id, &w, &s, TYPE_ICON).map(|x| x.card).unwrap_or_default();
                sec.types.set_row_data(i, t);
            }
        }
        self.types.prune();
        st.cat = st.cat.min(cats.len().saturating_sub(1));
        o.set_cat(st.cat as i32);
        quick::sync(&self.cats, cats);
        quick::sync(&self.sections, sections);
        o.set_show_cat(show_cat);
        o.set_query(st.query.as_str().into());
        st.rev = Some(ui.global::<Cfg>().get_rev());
    }

    /// "Add widget": the gallery, from the top of its list.
    fn gallery(&self) {
        let Some(ui) = self.ui.upgrade() else { return };
        {
            let mut st = self.st.borrow_mut();
            st.query.clear();
            st.cat = 0;
        }
        self.list();
        ui.global::<Nav>().set_view("gallery".into());
    }

    /// Widget `id`'s editor (a tray icon taken out: the Tray page's). The one open before writes
    /// what's pending first.
    /// False: there's no such widget.
    fn open(&self, id: &str) -> bool {
        let Some(ui) = self.ui.upgrade() else { return false };
        let s = self.store.current();
        let Some(w) = s.widgets.iter().find(|w| w.id == id) else { return false };
        let nav = ui.global::<Nav>();
        if let Some(name) = settings::icon_of(&w.kind) {
            if let Some(i) = nav.get_pages().iter().position(|p| p.id.as_str() == "tray") {
                nav.invoke_go(i as i32);
                ui.global::<Tray>().invoke_open(name.into());
            }
            return true;
        }
        let es = is_es(&s.lang);
        let q = ui.global::<QuickSheet>();
        let mut st = self.st.borrow_mut();
        if let Some(Editing { session: Some(mut old), .. }) = st.edit.take() {
            old.flush(&q, true);
        }
        let mut session = Session::new(id, &s, &ui.global::<Quick>(), Box::new(Kept(self.store.clone())));
        if let Some(x) = session.as_mut() {
            x.fill(&q, &s);
        }
        let o = ui.global::<WidgetsOpts>();
        o.set_failed(session.is_none());
        o.set_failed_name(type_name(&w.kind, es).into());
        let why = if widget_type(&w.kind).is_some() { format!("widget type \"{}\" has no settings here", w.kind) } else { format!("unknown widget type \"{}\"", w.kind) };
        o.set_error(why.into());
        o.set_desc(type_desc(&w.kind, es).into());
        o.set_tab(0);
        st.edit = Some(Editing { id: id.to_owned(), session, shown: None });
        drop(st);
        self.preview_editor();
        nav.set_view(format!("widget:{id}").into());
        true
    }

    /// Bubble `key` one place left or right; a bubble being dragged on the map follows its place.
    fn move_bubble(&self, key: &str, by: i32) {
        let Some(ui) = self.ui.upgrade() else { return };
        self.write(|s| move_bubble(s, key, by));
        self.list();
        let o = ui.global::<WidgetsOpts>();
        if o.get_map_drag().as_str() == key
            && let Some(i) = self.bubbles.iter().position(|b| b.key.as_str() == key)
        {
            o.set_map_i(i as i32);
        }
    }

    /// A type's detail: its card bigger, and the bubbles it can join.
    fn detail(&self, kind: &str) {
        let Some(ui) = self.ui.upgrade() else { return };
        let Some(g) = GALLERY.iter().find(|g| g.kind == kind) else { return };
        let s = self.store.current();
        let es = is_es(&s.lang);
        let o = ui.global::<WidgetsOpts>();
        let mut sel = card(&s, g, es);
        let w = fresh(g.kind);
        let shown = self.detail.show(&w.id, &w, &s, BIG_ICON).unwrap_or_default();
        sel.big = shown.card;
        sel.pops &= shown.panel.is_some();
        if let Some((d, pw, ph)) = shown.panel {
            (sel.panel, sel.panel_w, sel.panel_h) = (d, pw, ph);
        }
        self.detail.prune();
        o.set_sel(sel);
        let bubbles = joinable(&laid_out(&s), es);
        let labels: Vec<SharedString> = std::iter::once(tr(es, "Nothing (alone)", "Ninguno (solo)")).chain(bubbles.iter().map(|b| b.0.as_str().into())).collect();
        o.set_mates(ModelRc::new(VecModel::from(labels)));
        self.st.borrow_mut().mates = std::iter::once(String::new()).chain(bubbles.into_iter().map(|b| b.1)).collect();
    }

    /// A widget of type `kind` at place `place` (PLACES), in the bubble of "Group with"'s item
    /// `mate` (0: its own); its editor opens in the gallery's place (back goes to the list).
    fn add(&self, kind: &str, place: i32, mate: i32) {
        let Some(&p) = usize::try_from(place).ok().and_then(|i| PLACES.get(i)) else { return };
        let mate = {
            let st = self.st.borrow();
            usize::try_from(mate).ok().and_then(|i| st.mates.get(i)).filter(|m| !m.is_empty()).cloned()
        };
        let id = self.write(|s| add(s, kind, p, mate.as_deref()));
        self.st.borrow_mut().mine.clear();
        if let Some(ui) = self.ui.upgrade() {
            ui.global::<WidgetsOpts>().set_mine(SharedString::new());
        }
        self.list();
        self.open(&id);
    }

    /// "Remove widget": the editor closes (what's pending written first), the widget goes, and
    /// "<name> removed" offers Undo for a while.
    fn remove(&self) {
        let Some(ui) = self.ui.upgrade() else { return };
        let mut st = self.st.borrow_mut();
        let Some(mut e) = st.edit.take() else { return };
        if let Some(x) = e.session.as_mut() {
            x.flush(&ui.global::<QuickSheet>(), true);
        }
        let gone = self.write(|s| {
            let i = s.widgets.iter().position(|w| w.id == e.id)?;
            Some((s.widgets.remove(i), i))
        });
        if let Some((w, at)) = gone {
            let es = is_es(&self.store.current().lang);
            ui.global::<WidgetsOpts>().set_removed(type_name(&w.kind, es).into());
            st.removed = Some((w, at, Instant::now() + UNDO_FOR));
        }
        drop(st);
        ui.global::<Nav>().set_view(SharedString::new());
        self.list();
    }

    /// Undo: the widget removed last back where it was.
    fn undo(&self) {
        let removed = self.st.borrow_mut().removed.take();
        if let Some((w, at, _)) = removed {
            self.write(|s| {
                let at = at.min(s.widgets.len());
                s.widgets.insert(at, w);
            });
        }
        if let Some(ui) = self.ui.upgrade() {
            ui.global::<WidgetsOpts>().set_removed(SharedString::new());
        }
        self.list();
    }

    /// The editor's preview: its widget's card and panel on sample data, with its options as
    /// edited (the session's draft before it's written: a slider's drag shows as it goes). Only
    /// when they or the settings changed since it last showed.
    fn preview_editor(&self) {
        let Some(ui) = self.ui.upgrade() else { return };
        let rev = ui.global::<Cfg>().get_rev();
        let mut st = self.st.borrow_mut();
        let Some(e) = st.edit.as_mut() else { return };
        let Some(x) = e.session.as_ref() else { return };
        let opts = x.opts();
        let key = (opts, rev);
        if e.shown.as_ref() == Some(&key) {
            return;
        }
        let s = self.store.current();
        let s = laid_out(&s);
        let Some(w) = s.widgets.iter().find(|w| w.id == e.id) else { return };
        let w = WidgetInstance { opts: key.0.clone(), ..w.clone() };
        e.shown = Some(key);
        drop(st);
        let shown = self.editor.show(&w.id, &w, &s, BIG_ICON).unwrap_or_default();
        self.editor.prune();
        let o = ui.global::<WidgetsOpts>();
        o.set_card(shown.card);
        o.set_pops(shown.panel.is_some());
        if let Some((d, pw, ph)) = shown.panel {
            o.set_panel(d);
            o.set_panel_w(pw);
            o.set_panel_h(ph);
        }
    }

    fn frame(&self) {
        let Some(ui) = self.ui.upgrade() else { return };
        // The colour picker's eyedropper (this page's pages, Appearance's, Start's: one window).
        if let Some(pick) = kit::take_pick() {
            let p = ui.global::<KitPop>();
            p.set_dropping(false);
            if let Some(c) = pick {
                p.invoke_take_color(c);
                // Its swatch hears it through a change callback: run it now, not a frame later.
                slint::platform::update_timers_and_animations();
            }
        }
        let now = Instant::now();
        let nav = ui.global::<Nav>();
        let view = nav.get_view();
        let on = nav.get_current().id.as_str() == "widgets";
        let editing = view.as_str().strip_prefix("widget:").filter(|_| on);
        let q = ui.global::<QuickSheet>();
        let o = ui.global::<WidgetsOpts>();
        let mut st = self.st.borrow_mut();
        if st.removed.as_ref().is_some_and(|r| now >= r.2) {
            st.removed = None;
            o.set_removed(SharedString::new());
        }
        // Its editor closed (Back, Escape, another page): what's pending is written, and back on
        // the list its row is in view.
        if st.edit.as_ref().is_some_and(|e| Some(e.id.as_str()) != editing)
            && let Some(mut e) = st.edit.take()
        {
            if let Some(x) = e.session.as_mut() {
                x.flush(&q, true);
            }
            if on {
                o.set_last(e.id.as_str().into());
            }
        }
        let rev = ui.global::<Cfg>().get_rev();
        let changed = st.rev != Some(rev);
        // Its widget went (the bar's menu, another page): back to the list.
        let s = if changed { Some(self.store.current()) } else { None };
        let gone = s.as_ref().is_some_and(|s| st.edit.as_ref().is_some_and(|e| !s.widgets.iter().any(|w| w.id == e.id)));
        if gone {
            st.edit = None;
        }
        if let Some(x) = st.edit.as_mut().and_then(|e| e.session.as_mut()) {
            x.run(&q);
            x.tick(&q, now);
            if let Some(s) = &s {
                x.fill(&q, s);
            }
        }
        // A view of this page with no editor yet (`Nav.view` set elsewhere): open it.
        let reopen = editing.filter(|id| st.edit.is_none() && !id.is_empty()).map(str::to_owned);
        drop(st);
        // Its preview follows what's being edited.
        self.preview_editor();
        if gone || reopen.is_some_and(|id| !self.open(&id)) {
            nav.set_view(SharedString::new());
        }
        if changed {
            self.list();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn w(id: &str, kind: &str, place: Place, group: Option<&str>) -> WidgetInstance {
        WidgetInstance { id: id.into(), kind: kind.into(), place, group: group.map(Into::into), opts: json!({}) }
    }

    fn ids(s: &Settings) -> Vec<&str> {
        s.widgets.iter().map(|w| w.id.as_str()).collect()
    }

    fn kinds(l: &[WLine]) -> Vec<(i32, String)> {
        l.iter().map(|l| (l.kind, l.title.to_string())).collect()
    }

    #[test]
    fn bubbles_in_the_bars_order() {
        let mut s = Settings {
            widgets: vec![w("c", "clock", Place::Bubble, Some("g1")), w("t", "weather", Place::Bubble, Some("g1")), w("m", "media", Place::Bubble, None), w("d", "display", Place::Dock, None)],
            bubble_order: vec!["g:g1".into(), "main".into(), "gone".into(), "main".into()],
            ..Default::default()
        };
        // Saved ones first (unknown and repeated left out), new cards right after the main bar.
        assert_eq!(bubble_keys(&s), ["g:g1", "main", "w:m"]);
        s.split_start = true;
        s.split_tray = true;
        assert_eq!(bubble_keys(&s), ["start", "g:g1", "main", "w:m", "tray"]);
        // Two new cards: each right after the bar (the later one first, as the bar does).
        s.bubble_order.clear();
        s.widgets.push(w("a", "ai", Place::Bubble, None));
        assert_eq!(bubble_keys(&s), ["start", "main", "w:a", "w:m", "g:g1", "tray"]);
    }

    #[test]
    fn a_bubble_moves_and_the_order_is_kept() {
        let mut s = Settings { widgets: vec![w("c", "clock", Place::Bubble, None), w("m", "media", Place::Bubble, None)], bubble_order: vec!["w:c".into(), "main".into(), "w:m".into()], ..Default::default() };
        assert!(move_bubble(&mut s, "w:c", 1));
        assert_eq!(s.bubble_order, ["main", "w:c", "w:m"]);
        assert!(!move_bubble(&mut s, "w:m", 1));
        assert!(!move_bubble(&mut s, "main", -1));
        assert!(!move_bubble(&mut s, "w:x", 1));
    }

    #[test]
    fn the_list_as_the_bar_groups_it() {
        let s = Settings {
            widgets: vec![
                w("c", "clock", Place::Bubble, Some("g1")),
                w("t", "weather", Place::Bubble, Some("g1")),
                w("m", "media", Place::Bubble, None),
                w("d", "display", Place::Dock, None),
                w("x", "fromthefuture", Place::Tray, None),
            ],
            bubble_order: vec!["g:g1".into(), "main".into(), "w:m".into()],
            ..Default::default()
        };
        let l = lines(&s, "", None, true);
        assert_eq!(
            kinds(&l),
            [
                (0, "En burbujas".into()),
                (1, "Burbuja 1 · a la izquierda de las apps".into()),
                (2, "Reloj".into()),
                (2, "Tiempo".into()),
                (1, "Burbuja 2 · a la derecha de las apps".into()),
                (2, "Reproduciendo".into()),
                (0, "Después de las apps".into()),
                (2, "Pantalla".into()),
                (0, "En la bandeja".into()),
                (2, "fromthefuture".into()),
            ]
        );
        assert_eq!((l[0].title.as_str(), l[0].count.as_str()), ("En burbujas", "· 2"));
        // A box: its header first, a rule between two widgets, the last closes it.
        assert!(l[1].first && !l[2].first && !l[2].sep && l[3].sep && l[3].last);
        assert_eq!((l[1].left, l[1].right, l[4].left, l[4].right), (false, true, true, false));
        assert_eq!(l[2].home.as_str(), "card:g:g1");
        assert_eq!(l[7].home.as_str(), "place:dock");
        assert!(l[7].first && l[7].last);
        // A type this Z LAG Dock doesn't know: listed all the same, as failed.
        assert!(l[9].bad);
        assert_eq!(l[9].line.as_str(), "Este widget ha fallado");
        assert_eq!(l[6].gap, SECTION_GAP);
        assert_eq!(l[4].gap, BOX_GAP);
    }

    #[test]
    fn a_drag_shows_where_it_can_go() {
        let s = Settings { widgets: vec![w("c", "clock", Place::Bubble, Some("g1")), w("t", "weather", Place::Bubble, Some("g1"))], ..Default::default() };
        let homes = |l: &[WLine]| l.iter().filter(|l| l.kind == 3).map(|l| l.home.to_string()).collect::<Vec<_>>();
        assert_eq!(homes(&lines(&s, "", None, false)), ["place:dock"]);
        // The Islands design has no places, and shows one kept inside the bar as its bubble.
        let mut apart = Settings { expand_widgets: true, ..s.clone() };
        apart.widgets.push(w("d", "display", Place::Tray, None));
        let l = lines(&laid_out(&apart), "", Some("c"), false);
        assert_eq!(homes(&l), ["own"]);
        assert_eq!(l.iter().filter(|l| l.kind == 1).map(|l| l.id.as_str()).collect::<Vec<_>>(), ["g:g1", "w:d"]);
        // It shares its bubble: one of its own, and every place.
        assert_eq!(homes(&lines(&s, "", Some("c"), false)), ["own", "place:beforeStart", "place:dock", "place:tray"]);
        // Alone in its bubble: no "own".
        let alone = Settings { widgets: vec![w("c", "clock", Place::Bubble, None)], ..Default::default() };
        assert_eq!(homes(&lines(&alone, "", Some("c"), false)), ["place:beforeStart", "place:dock", "place:tray"]);
    }

    #[test]
    fn the_search_filters_and_says_when_nothing_matches() {
        let s = Settings { widgets: vec![w("c", "clock", Place::Bubble, None), w("d", "display", Place::Dock, None)], ..Default::default() };
        // By name or line, accents and case aside.
        let l = lines(&s, "  BRILLO ", None, true);
        assert_eq!(kinds(&l), [(0, "Después de las apps".into()), (2, "Pantalla".into())]);
        let l = lines(&s, "zzz", None, false);
        assert_eq!(kinds(&l), [(4, "Nothing matches “zzz”.".into())]);
        assert_eq!(l[0].gap, 0.0);
    }

    #[test]
    fn taken_out_tray_icons_say_so() {
        let mut s = Settings { widgets: vec![w("v", "sound", Place::Bubble, None)], ..Default::default() };
        assert_eq!(lines(&s, "", None, true)[2].line.as_str(), "Icono de la bandeja sacado a la barra");
        s.tray_system.insert("volume".into(), settings::SysIcon { show: false, ..Default::default() });
        assert_eq!(lines(&s, "", None, true)[2].line.as_str(), "Oculto");
    }

    #[test]
    fn drops_as_settings() {
        let base = Settings {
            widgets: vec![w("c", "clock", Place::Bubble, Some("g1")), w("t", "weather", Place::Bubble, Some("g1")), w("m", "media", Place::Bubble, None), w("d", "display", Place::Dock, None)],
            bubble_order: vec!["main".into(), "g:g1".into(), "w:m".into()],
            ..Default::default()
        };
        // Onto another bubble: it joins it, at its end.
        let mut s = base.clone();
        drop_on(&mut s, "d", "card:g:g1");
        assert_eq!(ids(&s), ["c", "t", "d", "m"]);
        assert!(s.widgets[2].place == Place::Bubble && s.widgets[2].group.as_deref() == Some("g1"));
        // A bubble of its own, right after the one it leaves.
        let mut s = base.clone();
        drop_on(&mut s, "c", "own");
        assert_eq!(s.widgets[0].group, None);
        assert_eq!(s.bubble_order, ["main", "g:g1", "w:c", "w:m"]);
        let mut s = base.clone();
        drop_on(&mut s, "d", "own");
        assert!(s.widgets[3].place == Place::Bubble && s.widgets[3].group.is_none());
        // A place: its end, out of any bubble.
        let mut s = base.clone();
        drop_on(&mut s, "c", "place:tray");
        assert_eq!(ids(&s), ["t", "m", "d", "c"]);
        assert!(s.widgets[3].place == Place::Tray && s.widgets[3].group.is_none());
        // A tray icon taken out, dropped on the tray: back in it.
        let mut s = Settings { widgets: vec![w("v", "sound", Place::Bubble, None)], bubble_order: vec!["main".into(), "w:v".into()], ..Default::default() };
        drop_on(&mut s, "v", "place:tray");
        assert!(s.widgets.is_empty());
    }

    #[test]
    fn rows_swap_by_id() {
        let mut s = Settings { widgets: vec![w("a", "clock", Place::Dock, None), w("b", "media", Place::Bubble, None), w("c", "ai", Place::Dock, None)], ..Default::default() };
        assert!(swap(&mut s, "c", "a"));
        assert_eq!(ids(&s), ["c", "b", "a"]);
        assert!(!swap(&mut s, "c", "zz"));
    }

    #[test]
    fn added_with_the_types_defaults_and_its_bubble() {
        let mut s = Settings { widgets: vec![w("m", "media", Place::Bubble, None)], ..Default::default() };
        let id = add(&mut s, "clock", Place::Bubble, Some("m"));
        let new = s.widgets.iter().find(|w| w.id == id).unwrap();
        assert_eq!(new.opts.get("seconds"), Some(&json!(false)));
        assert!(new.group.is_some() && new.group == s.widgets[0].group);
        let id = add(&mut s, "weather", Place::Tray, Some("m"));
        assert!(s.widgets.iter().any(|w| w.id == id && w.place == Place::Tray && w.group.is_none()));
    }

    #[test]
    fn the_map_follows_the_bars_shape() {
        let mut s = Settings { widgets: vec![w("b", "clock", Place::BeforeStart, None), w("m", "media", Place::Bubble, None), w("t", "ai", Place::Tray, None)], ..Default::default() };
        let pieces = |b: &WBubble| b.items.iter().map(|c| c.kind).collect::<Vec<_>>();
        // Attached: one bubble with everything.
        s.floating = false;
        let m = map(&s, false);
        assert_eq!(m.len(), 1);
        assert_eq!(pieces(&m[0]), [0, 4, 1, 2, 2, 2, 3, 4, 0, 4, 0]);
        // A floating pill with Start and the tray on their own.
        (s.floating, s.full_width, s.split_start, s.split_tray) = (true, false, true, true);
        let m = map(&s, false);
        let keys: Vec<String> = m.iter().map(|b| b.key.to_string()).collect();
        assert_eq!(keys, ["start", "main", "w:m", "tray"]);
        assert_eq!(pieces(&m[0]), [0, 4, 1, 3]);
        assert_eq!(pieces(&m[1]), [2, 2, 2, 3]);
        assert_eq!(pieces(&m[3]), [0]);
    }

    #[test]
    fn the_gallery_by_category() {
        let s = Settings { widgets: vec![w("c", "clock", Place::Bubble, None), w("c2", "clock", Place::Tray, None)], ..Default::default() };
        let (cats, sections, show) = gallery(&s, 0, "", true);
        let chips: Vec<(String, i32)> = cats.iter().map(|c| (c.id.to_string(), c.n)).collect();
        assert_eq!(chips, [("all".into(), 12), ("time".into(), 3), ("media".into(), 1), ("system".into(), 5), ("ai".into(), 1), ("tools".into(), 2), ("unused".into(), 11)]);
        let titles: Vec<String> = sections.iter().map(|s| s.title.to_string()).collect();
        assert_eq!(titles, ["Fecha y tiempo", "Multimedia", "Sistema", "IA", "Herramientas"]);
        assert!(!show);
        let time: Vec<WType> = sections[0].types.iter().collect();
        assert_eq!(time.iter().map(|t| t.kind.to_string()).collect::<Vec<_>>(), ["clock", "weather", "agenda"]);
        assert_eq!(time[0].used, 2);
        // The clock's panel is off by default; the weather's isn't; Show desktop has none.
        assert!(!time[0].pops && time[1].pops);
        assert!(!card(&s, &GALLERY[8], true).pops);
        // Not added: one grid naming the category.
        let (_, sections, show) = gallery(&s, 6, "", true);
        assert_eq!((sections.len(), sections[0].types.row_count(), show), (1, 11, true));
        // A search, by name, line or category.
        let (_, sections, _) = gallery(&s, 0, "multimedia", true);
        assert_eq!(sections[0].types.iter().map(|t| t.kind.to_string()).collect::<Vec<_>>(), ["media"]);
        assert!(gallery(&s, 0, "zzz", true).1.is_empty());
    }

    #[test]
    fn bubbles_to_join_name_their_widgets() {
        let s = Settings {
            widgets: vec![w("c", "clock", Place::Bubble, Some("g1")), w("m", "media", Place::Bubble, None), w("t", "weather", Place::Bubble, Some("g1")), w("d", "display", Place::Dock, None)],
            ..Default::default()
        };
        // The card's last widget is the one a new one joins.
        assert_eq!(joinable(&s, true), [("Reloj + Tiempo".to_owned(), "t".to_owned()), ("Reproduciendo".to_owned(), "m".to_owned())]);
    }

    #[test]
    fn every_gallery_type_is_known_and_ported() {
        for g in &GALLERY {
            assert!(widget_type(g.kind).is_some() && quick::ported(g.kind) && desc(g.kind).is_some(), "{}", g.kind);
            assert!(CATS.iter().any(|c| c.0 == g.cat), "{}", g.kind);
        }
        for (_, kind) in settings::TRAY_ICONS {
            assert!(desc(kind).is_some() && !GALLERY.iter().any(|g| g.kind == *kind), "{kind}");
        }
    }
}
