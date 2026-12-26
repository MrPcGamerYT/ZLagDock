//! The bar's designs ([`TEMPLATES`], Settings' Bar page), each one
//! fixed set of settings. Z LAG Dock's own set the layout only (never the glass or the accent); the
//! Windows natives (`native`) also the style, to look like that Windows. The design in use is
//! whichever's `matches` keys equal the settings: nothing extra is stored, and tweaking the icon
//! size or the corners keeps it picked.
//!
//! The full templates ([`THEMES`], Settings' Templates page) set how Z LAG Dock looks at once: a design,
//! then their own glass, icon look, Start, notifications and widgets, keeping what is the user's
//! ([`kept`]). Each is one entry in presets/catalog.rs.
use crate::settings::{self, AppLook, Glass, Place, Settings, WidgetInstance};
use serde_json::{Map, Value, json};
use std::path::PathBuf;
use std::sync::LazyLock;

mod catalog;

pub struct Template {
    pub id: &'static str,
    /// Imitates a Windows version's bar, its style included.
    pub native: bool,
    /// The few shape keys that identify it.
    pub matches: Map<String, Value>,
    /// What it sets (settings.json's keys).
    pub set: Map<String, Value>,
    /// Over the options of the clock next to the tray.
    pub clock: Map<String, Value>,
}

/// The parts' keys, each over the ones before (as `{ ...a, ...b }` in JavaScript).
fn merge(parts: &[&Value]) -> Map<String, Value> {
    let mut m = Map::new();
    for p in parts {
        if let Value::Object(o) = p {
            m.extend(o.clone());
        }
    }
    m
}

/// Style `style`'s glass (`Glass::preset`) with `over`'s knobs changed.
fn glass(style: &str, over: Value) -> Value {
    let mut g = serde_json::to_value(Glass::preset(style)).unwrap_or_default();
    if let (Some(g), Value::Object(o)) = (g.as_object_mut(), over) {
        g.extend(o);
    }
    g
}

fn obj(v: Value) -> Map<String, Value> {
    match v {
        Value::Object(m) => m,
        _ => Map::new(),
    }
}

/// In the order Settings shows them: the natives (oldest first), then Z LAG Dock's.
pub static TEMPLATES: LazyLock<Vec<Template>> = LazyLock::new(|| {
    // Every template: no bubbles apart, Start where its menu puts it, the bar as thick as its icons.
    let solo = json!({ "spread": false, "splitStart": false, "splitTray": false, "expandWidgets": false, "startPosition": "", "barSize": 0 });
    // How tiles react and show open apps: Z LAG Dock's own, or Windows 7's taskbar buttons.
    let modern = json!({ "hoverLabel": true, "hoverStyle": "slide", "indicator": "dots", "showDesktop": false, "trayStyle": "modern" });
    let aero = json!({ "hoverLabel": false, "hoverStyle": "button", "indicator": "button", "showDesktop": true, "trayStyle": "win7", "previews": true, "previewDelay": 400 });
    // Windows 8.1's taskbar buttons: a flat box on open apps (no Aero glow), the button lit when
    // pointed at, no hover labels (it shows thumbnails instead), "show desktop" a click zone only.
    let metro = json!({ "hoverLabel": false, "hoverStyle": "button", "indicator": "flat", "showDesktop": true, "trayStyle": "win8", "previews": true, "previewDelay": 400 });
    // The Windows bars: attached, at the bottom, square, no magnifier.
    let flat = Value::Object(merge(&[
        &json!({ "position": "bottom", "floating": false, "fullWidth": true }),
        &solo,
        &json!({ "magnify": false, "iconSize": 24, "radius": 0, "startSeparator": false }),
    ]));
    // Z LAG Dock's: centred, floating (a pill) or attached.
    let dock_layout = |floating: bool| json!({ "position": "bottom", "align": "center", "floating": floating, "fullWidth": !floating });
    // The clock as two lines: the time over the short numeric date.
    let stacked = |align: &str, scale: f64| {
        json!({ "show": "both", "dateStyle": "numeric", "weekday": false, "layout": "stack", "align": align, "weight": "normal", "scale": scale })
    };
    let both = json!({ "show": "both" });
    let t = |id: &'static str, native: bool, matches: Value, set: Map<String, Value>, clock: Value| Template { id, native, matches: obj(matches), set, clock: obj(clock) };
    vec![
        t(
            "win7",
            true,
            json!({ "align": "left", "floating": false, "indicator": "button", "startMenu": "classic" }),
            // Aero: translucent blue-grey glass.
            merge(&[
                &flat,
                &aero,
                &json!({ "iconSize": 26, "align": "left", "startIcon": "orb", "startMenu": "classic", "style": "custom",
                         "glass": glass("frosted", json!({ "tint": "#4a6a8f", "tintAlpha": 0.45 })) }),
            ]),
            // Time over the date, centred, plain weight.
            Value::Object(merge(&[&stacked("center", 1.0), &json!({ "highlight": true })])),
        ),
        t(
            "win81",
            true,
            // Its flat box on open apps and its own Start screen tell it from 7 (button) and 10 (line).
            json!({ "align": "left", "floating": false, "indicator": "flat", "startMenu": "win8" }),
            // A 40 px bar (32 px icons), flat and square, the accent tinted at ~61% over the
            // wallpaper with no blur, no sheen and no top glow; the flat white Start logo.
            merge(&[
                &flat,
                &metro,
                &json!({ "iconSize": 32, "align": "left", "startIcon": "win8", "startMenu": "win8", "style": "custom",
                         "glass": glass("clear", json!({ "tint": "#4617b4", "tintAlpha": 0.61, "blur": 0, "sat": 1, "glow": 0, "edge": 0 })) }),
            ]),
            stacked("center", 1.1),
        ),
        t(
            "win10",
            true,
            json!({ "align": "left", "floating": false, "indicator": "line", "startMenu": "win10" }),
            merge(&[
                &flat,
                &modern,
                &json!({ "trayStyle": "win10", "showDesktop": true, "align": "left", "startIcon": "win10", "startMenu": "win10", "indicator": "line",
                         "hoverLabel": false, "previews": true, "previewDelay": 400, "style": "black", "glass": glass("black", json!({})) }),
            ]),
            stacked("right", 1.0),
        ),
        t(
            "win11",
            true,
            json!({ "align": "center", "floating": false, "startIcon": "win11", "startMenu": "windows" }),
            merge(&[
                &flat,
                &modern,
                &json!({ "align": "center", "spread": true, "startIcon": "win11", "startMenu": "windows", "style": "midnight", "glass": glass("midnight", json!({})) }),
            ]),
            both.clone(),
        ),
        t(
            "bar",
            false,
            json!({ "align": "center", "floating": false, "fullWidth": true }),
            merge(&[
                &modern,
                &dock_layout(false),
                &solo,
                &json!({ "magnify": false, "iconSize": 20, "radius": 4, "startIcon": "orb", "startSeparator": true, "startMenu": "classic" }),
            ]),
            stacked("right", 1.0),
        ),
        t(
            "dock",
            false,
            json!({ "align": "center", "floating": true, "fullWidth": false, "startSeparator": true, "expandWidgets": false }),
            merge(&[
                &modern,
                &dock_layout(true),
                &solo,
                &json!({ "magnify": true, "iconSize": 28, "radius": 22, "startIcon": "grid", "startSeparator": true, "startMenu": "windows" }),
            ]),
            both.clone(),
        ),
        t(
            "minimal",
            false,
            json!({ "align": "center", "floating": true, "fullWidth": false, "startSeparator": false, "expandWidgets": false }),
            merge(&[
                &modern,
                &dock_layout(true),
                &solo,
                &json!({ "magnify": false, "iconSize": 22, "radius": 14, "startIcon": "dots", "startSeparator": false, "startMenu": "windows" }),
            ]),
            both.clone(),
        ),
        t(
            "islands",
            false,
            json!({ "floating": true, "fullWidth": false, "expandWidgets": true }),
            merge(&[
                &modern,
                &dock_layout(true),
                &solo,
                &json!({ "magnify": false, "iconSize": 28, "radius": 22, "startIcon": "grid", "startSeparator": true, "startMenu": "windows",
                         "splitStart": true, "splitTray": true, "expandWidgets": true }),
            ]),
            both.clone(),
        ),
        // Not offered ([`offered`]): the full templates on an attached bar with square corners start from it.
        t(
            "grid",
            false,
            json!({ "align": "center", "floating": false, "fullWidth": true }),
            merge(&[
                &modern,
                &dock_layout(false),
                &solo,
                &json!({ "magnify": false, "iconSize": 24, "radius": 0, "startIcon": "grid", "startSeparator": true, "startMenu": "grid" }),
            ]),
            both,
        ),
    ]
});

/// The designs Settings offers: the Windows natives, or Z LAG Dock's.
pub fn offered(native: bool) -> impl Iterator<Item = &'static Template> {
    TEMPLATES.iter().filter(move |t| t.native == native && t.id != "grid")
}

/// The template by its id.
pub fn template(id: &str) -> Option<&'static Template> {
    TEMPLATES.iter().find(|t| t.id == id)
}

/// The design `s` is in (None: none of them, the user's own).
pub fn active(s: &Settings) -> Option<&'static Template> {
    let v = serde_json::to_value(s).ok()?;
    TEMPLATES.iter().find(|t| t.matches.iter().all(|(k, x)| v.get(k) == Some(x)))
}

/// The settings after applying `tp` (`s` is untouched).
pub fn apply(s: &Settings, tp: &Template) -> Settings {
    let mut v = serde_json::to_value(s).unwrap_or_default();
    if let Some(o) = v.as_object_mut() {
        o.extend(tp.set.clone());
    }
    let Ok(mut out) = serde_json::from_value::<Settings>(v) else { return s.clone() };
    // The user's own Start image survives a design (e.g. a Windows 7 orb picture they chose).
    if s.start_icon == "custom" && !s.start_image.is_empty() {
        out.start_icon = "custom".into();
    }
    for w in out.widgets.iter_mut().filter(|w| w.kind == "clock" && w.place == Place::Tray) {
        let mut o = w.opts.as_object().cloned().unwrap_or_default();
        o.extend(tp.clock.clone());
        w.opts = Value::Object(o);
    }
    // A "show desktop" widget placed by the user stays the one: no strip at the bar's end as well.
    if out.widgets.iter().any(|w| w.kind == "desktop") {
        out.show_desktop = false;
    }
    out
}

/// A widget a full template adds: its type, the card it shares with the template's others of the
/// same `group`, and its options over the type's defaults.
pub struct ThemeWidget {
    pub kind: &'static str,
    pub group: Option<&'static str>,
    pub opts: Value,
}

/// A template's texts: its name in English and in Spanish, then what it is in one line, the same.
/// The dock translates the English ones to its other languages (lang.rs).
pub struct Words(pub &'static str, pub &'static str, pub &'static str, pub &'static str);

/// What the Templates page files a template under.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Section {
    Windows,
    Islands,
    Systems,
    Uses,
    Gaming,
    Minimal,
    Palettes,
    Glassy,
}

impl Section {
    /// In the order the page offers them.
    pub const ALL: [Section; 8] = [Section::Windows, Section::Islands, Section::Systems, Section::Uses, Section::Gaming, Section::Minimal, Section::Palettes, Section::Glassy];
}

/// A full template (one of [`THEMES`]).
pub struct Theme {
    pub id: &'static str,
    pub section: Section,
    pub words: Words,
    /// The neon colours its card offers (the first is the default): the one picked becomes the
    /// accent, which lights the bar's neon, the icons and the widgets set to it.
    pub colors: &'static [&'static str],
    /// The design it starts from ([`TEMPLATES`]).
    pub base: &'static str,
    pub set: Map<String, Value>,
    /// The look of every app's icon (`appLooks["*"]`; None: the apps' own).
    pub icons: Option<Value>,
    /// Over every clock's options (None: the design's stay).
    pub clock: Option<Map<String, Value>>,
    pub widgets: Vec<ThemeWidget>,
    /// Its bubbles in order, each the types of its widgets joined by "+" (the clock too) and "main"
    /// the apps'. Empty: the clock stays by the tray and the widgets go where new ones do.
    pub bubbles: &'static [&'static str],
}

impl Theme {
    fn new(id: &'static str, section: Section, base: &'static str, words: Words) -> Theme {
        Theme { id, section, words, colors: &[], base, set: Map::new(), icons: None, clock: None, widgets: Vec::new(), bubbles: &[] }
    }

    /// More of its settings, over those it already sets.
    fn set(mut self, v: Value) -> Theme {
        self.set.extend(obj(v));
        self
    }

    fn colors(mut self, colors: &'static [&'static str]) -> Theme {
        self.colors = colors;
        self
    }

    fn icons(mut self, look: Value) -> Theme {
        self.icons = Some(look);
        self
    }

    fn clock(mut self, v: Value) -> Theme {
        self.clock = Some(obj(v));
        self
    }

    fn widgets(mut self, widgets: Vec<ThemeWidget>) -> Theme {
        self.widgets = widgets;
        self
    }

    fn bubbles(mut self, bubbles: &'static [&'static str]) -> Theme {
        self.bubbles = bubbles;
        self
    }
}

/// Section by section, as Settings lists them.
pub static THEMES: LazyLock<Vec<Theme>> = LazyLock::new(catalog::all);

/// The ones the page opens on: well known, legible and each of its own kind (no side bars nor
/// colours to pick, which make a section's cards taller).
pub const RECOMMENDED: [&str; 6] = ["win11", "win10", "mac-dock", "island", "liquid", "focus"];

/// The full template by its id.
pub fn theme(id: &str) -> Option<&'static Theme> {
    THEMES.iter().find(|t| t.id == id)
}

/// What every full template starts from: a fresh install's looks, with everything of `s` that is
/// the user's function, content or state rather than design. Written without `..`: a new setting
/// doesn't compile until it's put on one side or the other.
pub fn kept(s: &Settings) -> Settings {
    let d = settings::parse(None);
    // Their own Start picture, in use, is content: it stays, as with the designs.
    let own_start = s.start_icon == "custom" && !s.start_image.is_empty();
    Settings {
        // Looks: the template's (a fresh install's where it says nothing).
        style: d.style,
        glass: d.glass,
        icon_size: d.icon_size,
        bar_size: d.bar_size,
        magnify: d.magnify,
        magnify_scale: d.magnify_scale,
        position: d.position,
        full_width: d.full_width,
        align: d.align,
        spread: d.spread,
        expand_widgets: d.expand_widgets,
        previews: d.previews,
        preview_delay: d.preview_delay,
        peek: d.peek,
        hover_label: d.hover_label,
        hover_style: d.hover_style,
        indicator: d.indicator,
        show_desktop: d.show_desktop,
        folder_look: d.folder_look,
        folder_count: d.folder_count,
        tray_style: d.tray_style,
        tray_icon_size: d.tray_icon_size,
        tray_cols: d.tray_cols,
        tray_hover: d.tray_hover,
        split_start: d.split_start,
        start_separator: d.start_separator,
        split_tray: d.split_tray,
        floating: d.floating,
        start_icon: if own_start { s.start_icon.clone() } else { d.start_icon },
        start_color: d.start_color,
        start_menu: d.start_menu,
        start_position: d.start_position,
        notify_panel: d.notify_panel,
        notify_calendar: d.notify_calendar,
        notify_side: d.notify_side,
        notify_from: d.notify_from,
        notify_style: d.notify_style,
        notify_banner_style: d.notify_banner_style,
        notify_template: d.notify_template,
        banner_template: d.banner_template,
        panel_opacity: d.panel_opacity,
        shell_transparency: d.shell_transparency,
        widgets: d.widgets,
        bubble_order: d.bubble_order,
        radius: d.radius,
        accent: d.accent,
        // The user's: how it behaves, what they put in it and what it remembers.
        // Each app's own name, picture and effects; the look for all apps is the template's.
        app_looks: s.app_looks.iter().filter(|(k, _)| *k != settings::ALL_APPS).map(|(k, v)| (k.clone(), v.clone())).collect(),
        per_monitor: s.per_monitor,
        monitors: s.monitors.clone(),
        preview_media: s.preview_media,
        preview_volume: s.preview_volume,
        menu_end_task: s.menu_end_task,
        menu_properties: s.menu_properties,
        folders: s.folders.clone(),
        folder_open: s.folder_open.clone(),
        folder_hover: s.folder_hover,
        folder_single: s.folder_single,
        folder_close_on_launch: s.folder_close_on_launch,
        folder_running: s.folder_running.clone(),
        media_space: s.media_space,
        media_wheel: s.media_wheel,
        tray_movable: s.tray_movable,
        tray_system: s.tray_system.clone(),
        widget_panels_on_click: s.widget_panels_on_click,
        lock_bar: s.lock_bar,
        auto_hide: s.auto_hide,
        auto_hide_full: s.auto_hide_full,
        hide_mode: s.hide_mode.clone(),
        win_numbers: s.win_numbers,
        start_frequent: s.start_frequent,
        start_recent: s.start_recent,
        start_files: s.start_files,
        start_blocks: s.start_blocks.clone(),
        search_index: s.search_index,
        search_folders: s.search_folders.clone(),
        search_exclude: s.search_exclude.clone(),
        search_hidden: s.search_hidden,
        search_content: s.search_content,
        search_prefix: s.search_prefix.clone(),
        search_content_mb: s.search_content_mb,
        debloat_start: s.debloat_start,
        debloat_notify: s.debloat_notify,
        debloat_search: s.debloat_search,
        debloat_widgets: s.debloat_widgets,
        debloat_copilot: s.debloat_copilot,
        debloat_bing: s.debloat_bing,
        onboarded: s.onboarded,
        news_seen: s.news_seen.clone(),
        savings_told: s.savings_told,
        update_told: s.update_told.clone(),
        start_image: s.start_image.clone(),
        notify_actions: s.notify_actions.clone(),
        // These rewrite Windows' own per-app settings: previewing mustn't flip them.
        notify_banners: s.notify_banners.clone(),
        notify_corner: s.notify_corner.clone(),
        notify_sound: s.notify_sound.clone(),
        charms: s.charms,
        charms_items: s.charms_items.clone(),
        alt_tab: s.alt_tab,
        alt_tab_view: s.alt_tab_view.clone(),
        alt_tab_size: s.alt_tab_size.clone(),
        alt_tab_place: s.alt_tab_place.clone(),
        alt_tab_behind: s.alt_tab_behind.clone(),
        alt_tab_search: s.alt_tab_search,
        alt_tab_minimized: s.alt_tab_minimized,
        alt_tab_here: s.alt_tab_here,
        alt_tab_apps: s.alt_tab_apps,
        alt_tab_same: s.alt_tab_same,
        alt_tab_keys: s.alt_tab_keys,
        osd_volume: s.osd_volume,
        osd_mic: s.osd_mic,
        osd_toggles: s.osd_toggles,
        lang: s.lang.clone(),
        updates: s.updates.clone(),
        schema: s.schema,
    }
}

/// Widget options that are the user's content (a place, their accounts, time zones, a command) or
/// their units, not the template's design: (widget type, option paths).
const CONTENT: &[(&str, &[&str])] = &[
    ("agenda", &["sources", "graphClient", "graphTenant"]),
    ("ai", &["sources", "hide", "hover.hide"]),
    ("clipboard", &["keep", "remember", "itemClick"]),
    ("clock", &["tz2", "tz2Label", "click", "hover.zones", "hover.firstDay"]),
    ("command", &["command", "shell", "trust", "open", "interval", "timeout", "click"]),
    ("system", &["tempUnit", "netUnit", "hover.tempUnit", "hover.netUnit"]),
    ("weather", &["place", "units", "hover.units"]),
];

/// The user's content options (`CONTENT`) from their widgets `from` into the new ones of the same
/// type: the first that has each, the one next to the tray before the others.
fn carry_content(from: &[WidgetInstance], to: &mut [WidgetInstance]) {
    for w in to {
        let Some((_, paths)) = CONTENT.iter().find(|(k, _)| *k == w.kind) else { continue };
        for path in *paths {
            let at = |u: &WidgetInstance| {
                let v = path.split('.').try_fold(&u.opts, |v, k| v.get(k))?;
                let empty = v.is_null() || v.as_str() == Some("") || v.as_array().is_some_and(Vec::is_empty);
                (!empty).then(|| v.clone())
            };
            let same = || from.iter().filter(|u| u.kind == w.kind);
            let found = same().filter(|u| u.place == Place::Tray).find_map(at).or_else(|| same().find_map(at));
            if let Some(v) = found {
                let nested = path.rsplit('.').fold(v, |v, k| Value::Object(Map::from_iter([(k.to_owned(), v)])));
                w.opts = deep(&w.opts, &nested);
            }
        }
    }
}

/// The settings after full template `th`: [`kept`]'s, its design, then its own keys, icon look and
/// widgets (which replace the user's, their content options kept); `color` (one of its `colors`,
/// or any; None: its first) as the accent. `defaults`: a widget type's default options (its
/// options.json), under the template's.
pub fn apply_theme(s: &Settings, th: &Theme, color: Option<&str>, defaults: &dyn Fn(&str) -> Value) -> Settings {
    let mut out = kept(s);
    // The status icons' bubbles out of the tray are layout, not content: a template places
    // them (or leaves them in the tray, their traySystem options untouched).
    let gone: Vec<String> = out
        .widgets
        .iter()
        .filter(|w| settings::TRAY_ICONS.iter().any(|&(_, k)| k == w.kind))
        .map(|w| format!("w:{}", w.id))
        .collect();
    out.widgets.retain(|w| !settings::TRAY_ICONS.iter().any(|&(_, k)| k == w.kind));
    out.bubble_order.retain(|k| !gone.contains(k));
    // The kept order is a fresh install's (kept() takes it from the defaults): its
    // structural spots (main/tray/start) are not the user's to keep through a template —
    // the template's own list, or the dock's defaults, place them.
    out.bubble_order.retain(|k| !matches!(k.as_str(), "main" | "tray" | "start"));
    let own_start = out.start_icon == "custom";
    if let Some(tp) = template(th.base) {
        out = apply(&out, tp);
    }
    let mut v = serde_json::to_value(&out).unwrap_or_default();
    if let Some(o) = v.as_object_mut() {
        o.extend(th.set.clone());
        // A preset style brings its glass; a custom one, the template's own.
        if !th.set.contains_key("glass")
            && let Some(style) = th.set.get("style").and_then(Value::as_str).filter(|st| *st != "custom")
        {
            o.insert("glass".into(), serde_json::to_value(Glass::preset(style)).unwrap_or_default());
        }
    }
    if let Ok(x) = serde_json::from_value::<Settings>(v) {
        out = x;
    }
    if own_start {
        out.start_icon = "custom".into();
    }
    if let Some(look) = th.icons.as_ref().and_then(|l| serde_json::from_value::<AppLook>(l.clone()).ok()) {
        out.app_looks.insert(settings::ALL_APPS.into(), look);
    }
    if let Some(c) = color.or(th.colors.first().copied()) {
        out.accent = c.to_owned();
    }
    if let Some(clock) = &th.clock {
        for w in out.widgets.iter_mut().filter(|w| w.kind == "clock") {
            let mut o = w.opts.as_object().cloned().unwrap_or_default();
            o.extend(clock.clone());
            w.opts = Value::Object(o);
        }
    }
    // Fixed ids: the same template gives the same widgets (no new bubble each time it's previewed).
    for tw in &th.widgets {
        out.widgets.push(WidgetInstance {
            id: format!("{}-{}", tw.kind, th.id),
            kind: tw.kind.into(),
            place: Place::Bubble,
            group: tw.group.map(|g| format!("{g}-{}", th.id)),
            opts: deep(&defaults(tw.kind), &tw.opts),
        });
    }
    for b in th.bubbles {
        let kinds: Vec<&str> = b.split('+').collect();
        let group = (kinds.len() > 1).then(|| format!("{}-{}", kinds[0], th.id));
        for w in out.widgets.iter_mut().filter(|w| kinds.contains(&w.kind.as_str())) {
            (w.place, w.group) = (Place::Bubble, group.clone());
        }
        let alone = || out.widgets.iter().find(|w| w.kind == *b).map(|w| format!("w:{}", w.id));
        out.bubble_order.extend(group.map(|g| format!("g:{g}")).or_else(alone).or_else(|| (*b == "main").then(|| (*b).into())));
    }
    carry_content(&s.widgets, &mut out.widgets);
    out
}

/* ---- a template held on the bar ---- */

// Holding a card's eye writes the template to settings.json (the bar follows that file). Should
// Settings die meanwhile, this note beside it says what to put back.

fn peek_file() -> PathBuf {
    settings::dir().join("template-peek.json")
}

/// A template is held on the bar: only its look, what it changes in Windows can wait for Apply.
pub fn peeking() -> bool {
    peek_file().exists()
}

/// Before `peeked` is written over `before`: note both.
pub fn hold_peek(before: &Settings, peeked: &Settings) -> std::io::Result<()> {
    std::fs::create_dir_all(settings::dir())?;
    std::fs::write(peek_file(), serde_json::to_vec(&json!({ "before": before, "peeked": peeked }))?)
}

/// A template left on the bar (the eye was held when Settings closed or died): put the user's back.
/// Nothing without the note. Also the normal end of a peek, once theirs is written, which clears it.
pub fn recover_peek() {
    let Ok(note) = std::fs::read_to_string(peek_file()) else { return };
    // Unreadable for now: the note stays for next time.
    let Ok(now) = std::fs::read_to_string(settings::path()) else { return };
    if let Some(s) = to_restore(&note, &settings::parse(Some(&now)))
        && let Err(e) = settings::save(&s)
    {
        eprintln!("settings: couldn't put the setup back after a preview: {e}");
        return;
    }
    _ = std::fs::remove_file(peek_file());
}

/// The settings to write: the note's "before", when `now` is still the template it put on the bar
/// (what the bar itself notes down meanwhile aside, which is kept). None: theirs are back already,
/// or they've changed something since and that stays.
fn to_restore(note: &str, now: &Settings) -> Option<Settings> {
    let note: Value = serde_json::from_str(note).ok()?;
    let read = |k: &str| note.get(k).map(|v| settings::parse(Some(&v.to_string())));
    let (mut before, mut peeked) = (read("before")?, read("peeked")?);
    for s in [&mut before, &mut peeked] {
        s.news_seen.clone_from(&now.news_seen);
        s.update_told.clone_from(&now.update_told);
        (s.savings_told, s.onboarded) = (now.savings_told, now.onboarded);
    }
    (*now == peeked && *now != before).then_some(before)
}

/// `b` over `a`, objects merged key by key (a widget's nested options keep their other defaults).
fn deep(a: &Value, b: &Value) -> Value {
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            let mut m = x.clone();
            for (k, v) in y {
                let merged = x.get(k).map_or_else(|| v.clone(), |old| deep(old, v));
                m.insert(k.clone(), merged);
            }
            Value::Object(m)
        }
        _ => b.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{WidgetInstance, parse};

    /// The same, numbers as the settings keep them (f32).
    fn same(a: &Value, b: &Value) -> bool {
        match (a, b) {
            (Value::Number(x), Value::Number(y)) => x.as_f64().map(|x| x as f32) == y.as_f64().map(|y| y as f32),
            (Value::Object(x), Value::Object(y)) => x.iter().all(|(k, v)| y.get(k).is_some_and(|w| same(v, w))),
            _ => a == b,
        }
    }

    #[test]
    fn each_design_is_recognized_once_applied() {
        let fresh = parse(None);
        // A fresh install is the Dock design (the default settings are its layout, without its magnifier).
        assert_eq!(active(&fresh).map(|t| t.id), Some("dock"));
        for tp in TEMPLATES.iter() {
            let s = apply(&fresh, tp);
            assert_eq!(active(&s).map(|t| t.id), Some(if tp.id == "grid" { "bar" } else { tp.id }), "{}", tp.id);
            // Every key it sets is one the settings have (a typo would be lost on the way).
            let v = serde_json::to_value(&s).unwrap();
            for (k, x) in &tp.set {
                assert!(v.get(k).is_some_and(|y| same(x, y)), "{}: {k}", tp.id);
            }
        }
        assert_eq!(offered(false).map(|t| t.id).collect::<Vec<_>>(), ["bar", "dock", "minimal", "islands"]);
        // Tweaking the size keeps it.
        let mut s = apply(&fresh, template("win10").unwrap());
        s.icon_size = 30.0;
        assert_eq!(active(&s).map(|t| t.id), Some("win10"));
        s.align = "center".into();
        assert_eq!(active(&s).map(|t| t.id), Some("bar")); // attached and centred, whatever it opens
        s.align = "right".into();
        assert!(active(&s).is_none());
    }

    #[test]
    fn islands_leave_nothing_behind() {
        let mut s = parse(Some(
            r#"{"schema":3,"widgets":[{"id":"c","type":"clock","place":"tray","opts":{}},{"id":"m","type":"media","place":"dock","opts":{"popClick":false}},{"id":"w","type":"weather","place":"bubble","group":"g1","opts":{}}],"bubbleOrder":["main","g:g1"]}"#,
        ));
        s = apply(&s, template("dock").unwrap());
        let b = apply(&s, template("islands").unwrap());
        assert!(b.islands() && b.panels_on_click() && !b.widget_panels_on_click);
        assert_eq!((&b.widgets, &b.bubble_order), (&s.widgets, &s.bubble_order));
        // Back to Dock: exactly what there was.
        assert_eq!(apply(&b, template("dock").unwrap()), s);
        // Still Islands with another size or its parts together; not edge to edge, where there are none.
        let mut t = Settings { icon_size: 24.0, split_tray: false, spread: true, ..b };
        assert_eq!(active(&t).map(|t| t.id), Some("islands"));
        t.full_width = true;
        assert!(!t.islands() && !t.panels_on_click() && active(&t).map(|t| t.id) != Some("islands"));
    }

    #[test]
    fn natives_bring_their_glass() {
        let fresh = parse(None);
        let s = apply(&fresh, template("win81").unwrap());
        assert_eq!((s.style.as_str(), s.glass.tint.as_str(), s.glass.blur, s.glass.glow), ("custom", "#4617b4", 0.0, 0.0));
        // What the template doesn't set is its base preset's.
        assert_eq!(s.glass.neon, Glass::preset("clear").neon);
        assert_eq!(apply(&fresh, template("win10").unwrap()).glass, Glass::preset("black"));
        // Z LAG Dock's own leave the style alone.
        let mut mine = fresh.clone();
        mine.style = "frosted".into();
        mine.glass = Glass::preset("frosted");
        let s = apply(&mine, template("minimal").unwrap());
        assert_eq!((s.style.as_str(), &s.glass), ("frosted", &Glass::preset("frosted")));
    }

    #[test]
    fn what_the_user_placed_stays() {
        let mut s = parse(None);
        s.start_icon = "custom".into();
        s.start_image = "data:image/png;base64,AA==".into();
        s.widgets.push(WidgetInstance { id: "clock-b".into(), kind: "clock".into(), place: Place::Bubble, group: None, opts: json!({ "show": "time" }) });
        s.widgets.push(WidgetInstance { id: "desktop-1".into(), kind: "desktop".into(), place: Place::Tray, group: None, opts: json!({}) });
        let out = apply(&s, template("win7").unwrap());
        assert_eq!(out.start_icon, "custom");
        // The desktop widget is the one: no strip as well.
        assert!(!out.show_desktop);
        // Only the tray's clock takes the design's.
        let tray = out.widgets.iter().find(|w| w.kind == "clock" && w.place == Place::Tray).unwrap();
        assert_eq!((tray.opts["layout"].as_str(), tray.opts["highlight"].as_bool()), (Some("stack"), Some(true)));
        assert_eq!(out.widgets.iter().find(|w| w.id == "clock-b").unwrap().opts, json!({ "show": "time" }));
    }

    /// A widget type's defaults, as options.json would give them (invented for the tests).
    fn defaults(kind: &str) -> Value {
        match kind {
            "system" => json!({ "show": ["cpu"], "format": "text", "colors": "auto", "tempUnit": "c", "hover": { "colors": "auto", "rows": 3 } }),
            "media" => json!({ "idle": "show", "maxWidth": 200, "viz": { "on": false, "style": "bars", "color": "auto" } }),
            _ => json!({}),
        }
    }

    fn applied(th: &Theme) -> Settings {
        apply_theme(&parse(None), th, None, &defaults)
    }

    #[test]
    fn templates_are_many_and_each_its_own() {
        // The ids users may have applied stay.
        for id in ["win7", "win81", "win10", "win11", "code", "studio", "focus", "neon", "synthwave", "arena", "stealth"] {
            assert!(theme(id).is_some(), "{id}");
        }
        for (i, a) in THEMES.iter().enumerate() {
            let w = &a.words;
            assert!([w.0, w.1, w.2, w.3].iter().all(|t| !t.trim().is_empty()), "{}", a.id);
            for b in &THEMES[i + 1..] {
                assert!(a.id != b.id, "{}", a.id);
                assert!(a.words.0 != b.words.0 && a.words.1 != b.words.1, "{} {}: same name", a.id, b.id);
                // Not the same with other ids or colours: everything but the accent differs somewhere.
                let look = |th: &Theme| {
                    let mut s = applied(th);
                    s.accent.clear();
                    for w in &mut s.widgets {
                        w.id.clear();
                        w.group = None;
                    }
                    s
                };
                assert!(look(a) != look(b), "{} and {} give the same settings", a.id, b.id);
            }
        }
        for section in Section::ALL {
            assert!(THEMES.iter().any(|t| t.section == section), "{section:?}");
        }
        for id in RECOMMENDED {
            assert!(theme(id).is_some_and(|t| t.colors.is_empty()), "{id}");
        }
        // Around half style the icons.
        let styled = THEMES.iter().filter(|t| t.icons.is_some()).count();
        assert!(styled * 2 >= THEMES.len(), "{styled} of {}", THEMES.len());
    }

    #[test]
    fn each_theme_sets_what_it_says() {
        for th in THEMES.iter() {
            let s = applied(th);
            let v = serde_json::to_value(&s).unwrap();
            // Every key it sets is one the settings have, with a value they take.
            for (k, x) in &th.set {
                assert!(v.get(k).is_some_and(|y| same(x, y)), "{}: {k}", th.id);
            }
            // The icon look too, and it draws something.
            if let Some(look) = &th.icons {
                let got = serde_json::to_value(&s.app_looks[settings::ALL_APPS]).unwrap();
                assert!(same(look, &got), "{}: {look}", th.id);
                let l = &s.app_looks[settings::ALL_APPS];
                assert!(l.draws() && l.name.is_empty() && l.image.is_empty(), "{}", th.id);
            } else {
                assert!(s.app_looks.is_empty(), "{}", th.id);
            }
            assert!(template(th.base).is_some(), "{}", th.id);
            // A preset style brings its glass.
            if let Some(st) = th.set.get("style").and_then(Value::as_str).filter(|st| *st != "custom") {
                assert_eq!(s.glass, Glass::preset(st), "{}", th.id);
            }
            if th.set.contains_key("glass") {
                assert_eq!(s.style, "custom", "{}", th.id);
            }
            for w in &th.widgets {
                assert!(settings::WIDGET_TYPES.contains(&w.kind), "{}: {}", th.id, w.kind);
                // One of each, and no second clock: their ids are the type and the template's.
                assert_eq!(th.widgets.iter().filter(|x| x.kind == w.kind).count(), 1, "{}: {}", th.id, w.kind);
                assert!(w.kind != "clock", "{}", th.id);
            }
            // It survives being saved and loaded, and applying it again changes nothing.
            assert_eq!(parse(Some(&serde_json::to_string(&s).unwrap())), s, "{}", th.id);
            assert_eq!(apply_theme(&s, th, None, &defaults), s, "{}", th.id);
        }
    }

    #[test]
    fn theme_numbers_and_choices_are_ones_settings_offers() {
        let colour = |c: &str| c.strip_prefix('#').is_some_and(|h| matches!(h.len(), 6 | 8) && u32::from_str_radix(h, 16).is_ok());
        for th in THEMES.iter() {
            let s = applied(th);
            let id = th.id;
            assert!((16.0..=64.0).contains(&s.icon_size), "{id}: iconSize");
            // A bar like Windows' (24 px icons), a little more under plates; bigger only where that's its point.
            assert!(s.icon_size <= 28.0 || ["bigeasy", "liquid", "mac-dock", "studio", "win81"].contains(&id), "{id}: icons too big");
            assert!((1.2..=2.0).contains(&s.magnify_scale), "{id}: magnifyScale");
            assert!((0.0..=32.0).contains(&s.radius), "{id}: radius");
            assert!(s.bar_size == 0.0 || (18.0..=240.0).contains(&s.bar_size), "{id}: barSize");
            assert!((0.0..=1500.0).contains(&s.preview_delay), "{id}: previewDelay");
            assert!((0.8..=1.0).contains(&s.panel_opacity), "{id}: panelOpacity");
            assert!((0.0..=28.0).contains(&s.tray_icon_size) && s.tray_cols <= 8, "{id}: tray");
            let g = &s.glass;
            assert!((0.0..=1.0).contains(&g.tint_alpha) && (0.0..=6.0).contains(&g.blur) && (0.0..=2.0).contains(&g.sat), "{id}: glass");
            assert!((0.0..=1.5).contains(&g.glow) && (0.0..=1.0).contains(&g.edge) && (0.0..=1.0).contains(&g.neon) && (0.0..=1.0).contains(&g.liquid), "{id}: glass");
            assert!(colour(&g.tint) && colour(&s.accent) && th.colors.iter().all(|c| colour(c)), "{id}: colours");
            assert!(s.start_color == "auto" || s.start_color == "accent" || colour(&s.start_color), "{id}: startColor");
            if let Some(l) = s.app_looks.get(settings::ALL_APPS) {
                assert!([&l.tint, &l.plate, &l.outline, &l.glow].iter().all(|c| c.is_empty() || *c == "accent" || colour(c)), "{id}: icon colours");
                assert!(l.tint.is_empty() || l.tint_colors_only, "{id}: a tint takes only the icons' coloured parts");
                assert!((0.1..=1.0).contains(&l.tint_strength) && (1.0..=8.0).contains(&l.outline_width), "{id}: icons");
                assert!((2.0..=16.0).contains(&l.glow_size) && (0.5..=1.0).contains(&l.scale), "{id}: icons");
            }
            let one_of = |v: &str, all: &[&str]| assert!(all.contains(&v), "{id}: {v}");
            one_of(&s.style, &["glass", "clear", "frosted", "midnight", "black", "white", "custom"]);
            one_of(&s.align, &["center", "left", "right"]);
            one_of(&s.hover_style, &["slide", "button"]);
            one_of(&s.indicator, &["dots", "button", "line", "flat"]);
            one_of(&s.tray_style, &["modern", "win7", "win8", "win10"]);
            one_of(&s.tray_hover, &["soft", "square", "circle", "none"]);
            one_of(&s.start_menu, &["windows", "classic", "grid", "full", "search", "board", "side", "bento", "win10", "win8"]);
            one_of(&s.start_icon, &["grid", "win11", "win10", "win8", "dots", "orb", "Z LAG Dock"]);
            one_of(&s.start_position, &["", "button", "left", "center", "right"]);
            one_of(&s.notify_panel, &["windows", "Z LAG Dock"]);
            one_of(&s.notify_style, &["modern", "win7", "win8", "win10"]);
            one_of(&s.notify_banner_style, &["modern", "win7", "win8"]);
            one_of(&s.notify_side, &["right", "left"]);
            one_of(&s.notify_from, &["bar", "edge"]);
            // Bubbles apart only exist on the floating pill; on one bar, spread sends the tray to its end.
            if s.split_start || s.split_tray || (s.spread && !s.tray_far()) {
                assert!(s.floating && !s.full_width, "{id}: split without a pill");
            }
            // The framed marks replace the dots only without the magnifier (the preview's rule too).
            if s.indicator != "dots" {
                assert!(!s.magnify, "{id}: {} with the magnifier", s.indicator);
            }
        }
    }

    #[test]
    fn a_theme_keeps_what_is_the_users() {
        let own = AppLook { name: "Notes".into(), shadow: true, ..AppLook::default() };
        let mut s = parse(None);
        (s.lang, s.updates, s.start_image, s.notify_banners) = ("es".into(), "stable".into(), "data:image/png;base64,AA==".into(), "Z LAG Dock".into());
        (s.news_seen, s.savings_told, s.update_told, s.onboarded) = ("2026-01-01".into(), true, "9.9.9".into(), true);
        (s.search_prefix, s.search_hidden, s.search_folders) = ("?".into(), true, vec![r"C:\Work".into()]);
        (s.menu_end_task, s.menu_properties, s.monitors, s.per_monitor) = (true, true, "primary".into(), true);
        (s.media_space, s.media_wheel, s.preview_media, s.preview_volume) = (false, false, false, false);
        (s.debloat_start, s.debloat_bing, s.osd_volume, s.charms) = (false, true, false, true);
        s.charms_items = vec!["search".into()];
        s.notify_actions = vec!["vpn".into()];
        (s.folder_open, s.folder_hover, s.folder_single, s.folder_close_on_launch, s.folder_running) = ("panel".into(), true, false, true, "out".into());
        (s.start_frequent, s.start_recent, s.start_files, s.tray_movable) = (false, false, false, false);
        s.widget_panels_on_click = true;
        s.tray_system.insert("volume".into(), settings::SysIcon { show: false, click: "mixer".into(), ..Default::default() });
        s.folders.push(settings::Folder { id: "f1".into(), ..Default::default() });
        s.app_looks.insert("a.exe".into(), own.clone());
        s.app_looks.insert(settings::ALL_APPS.into(), AppLook { plate: "#ff0000".into(), ..AppLook::default() });
        s.icon_size = 50.0;
        let out = apply_theme(&s, theme("focus").unwrap(), None, &defaults);
        // All of it, at once: what differs from theirs is only the looks.
        let looks = kept(&out);
        assert_eq!(looks, kept(&s));
        assert_eq!((out.news_seen.as_str(), out.update_told.as_str(), out.savings_told), ("2026-01-01", "9.9.9", true));
        assert_eq!((out.monitors.as_str(), out.menu_end_task, out.preview_volume, out.tray_system["volume"].show), ("primary", true, false, false));
        // Their app keeps its look; the look for all apps is the template's.
        assert_eq!(out.app_looks["a.exe"], own);
        assert!(out.app_looks[settings::ALL_APPS].plate.is_empty() && !out.app_looks[settings::ALL_APPS].tint.is_empty());
        // None of its own: the user's look for all apps goes.
        assert!(!apply_theme(&s, theme("win11").unwrap(), None, &defaults).app_looks.contains_key(settings::ALL_APPS));
        // The rest is the template's.
        assert_eq!((out.icon_size, out.style.as_str(), out.accent.as_str()), (22.0, "frosted", "#8b9cff"));
        let clock = out.widgets.iter().find(|w| w.kind == "clock").unwrap();
        assert_eq!((clock.opts["show"].as_str(), clock.opts["weekday"].as_bool()), (Some("time"), Some(false)));
        // Their own Start picture, in use, stays in use.
        s.start_icon = "custom".into();
        assert_eq!(apply_theme(&s, theme("neon").unwrap(), None, &defaults).start_icon, "custom");
    }

    #[test]
    fn widgets_keep_their_content() {
        let mut s = parse(None);
        let w = |id: &str, kind: &str, place, opts| WidgetInstance { id: id.into(), kind: kind.into(), place, group: None, opts };
        s.widgets.push(w("s1", "system", Place::Bubble, json!({ "tempUnit": "f", "format": "graph", "hover": { "netUnit": "bits" } })));
        s.widgets[0].opts["tz2"] = json!("Asia/Tokyo");
        s.widgets.push(w("c2", "clock", Place::Bubble, json!({ "hover": { "zones": ["UTC"] } })));
        let out = apply_theme(&s, theme("monitor").unwrap(), None, &defaults);
        let system = out.widgets.iter().find(|w| w.kind == "system").unwrap();
        // Their units; the template's design.
        assert_eq!((system.opts["tempUnit"].as_str(), system.opts["format"].as_str(), system.opts["hover"]["netUnit"].as_str()), (Some("f"), Some("graph"), Some("bits")));
        let clock = out.widgets.iter().find(|w| w.kind == "clock").unwrap();
        assert_eq!((clock.opts["tz2"].as_str(), &clock.opts["hover"]["zones"]), (Some("Asia/Tokyo"), &json!(["UTC"])));
        assert_eq!(clock.opts["seconds"], json!(true));
        // Their AI accounts, and the ones they hide.
        s.widgets.push(w("a1", "ai", Place::Bubble, json!({ "sources": ["cursor"], "hide": ["cursor"], "format": "bars" })));
        let out = apply_theme(&s, theme("island").unwrap(), None, &defaults);
        let ai = out.widgets.iter().find(|w| w.kind == "ai").unwrap();
        assert_eq!((&ai.opts["sources"], &ai.opts["hide"], &ai.opts["format"]), (&json!(["cursor"]), &json!(["cursor"]), &json!("line")));
    }

    #[test]
    fn a_template_places_its_bubbles() {
        let s = applied(theme("island").unwrap());
        assert_eq!(s.bubble_order.join(" "), "g:ai-island w:media-island main w:system-island g:clock-island w:notifications-island");
        let of = |k: &str| s.widgets.iter().find(|w| w.kind == k).map(|w| (w.place, w.group.as_deref())).unwrap();
        assert_eq!((of("clock"), of("weather")), ((Place::Bubble, Some("clock-island")), (Place::Bubble, Some("clock-island"))));
        assert_eq!((of("ai"), of("system")), ((Place::Bubble, Some("ai-island")), (Place::Bubble, None)));
        // Another template after it: its clock is back by the tray.
        let next = apply_theme(&s, theme("win11").unwrap(), None, &defaults);
        assert!(next.bubble_order.is_empty() && next.widgets.iter().all(|w| w.kind != "clock" || w.place == Place::Tray));
    }

    #[test]
    fn a_peek_left_behind_is_put_back() {
        let mut before = parse(None);
        before.icon_size = 40.0;
        let peeked = apply_theme(&before, theme("neon").unwrap(), None, &defaults);
        let note = json!({ "before": before, "peeked": peeked }).to_string();
        assert_eq!(to_restore(&note, &peeked), Some(before.clone()));
        // What the bar notes down meanwhile is kept.
        let mut told = peeked.clone();
        told.news_seen = "2030-01-01".into();
        let back = to_restore(&note, &told).unwrap();
        assert_eq!((back.news_seen.as_str(), back.icon_size), ("2030-01-01", 40.0));
        // Theirs already, or changed since: left alone. A broken note: nothing.
        assert_eq!(to_restore(&note, &before), None);
        told.icon_size = 19.0;
        assert_eq!(to_restore(&note, &told), None);
        assert_eq!(to_restore("{", &peeked), None);
    }

    #[test]
    fn gaming_colours_and_widgets() {
        let fresh = parse(None);
        let neon = theme("neon").unwrap();
        // Its first colour, unless another is picked (any colour).
        assert_eq!(apply_theme(&fresh, neon, None, &defaults).accent, neon.colors[0]);
        assert_eq!(apply_theme(&fresh, neon, Some("#123456"), &defaults).accent, "#123456");
        // A non-gaming one keeps its own accent.
        assert_eq!(apply_theme(&fresh, theme("win10").unwrap(), None, &defaults).accent, "#0078d7");
        let s = apply_theme(&fresh, neon, None, &defaults);
        let rig = s.widgets.iter().find(|w| w.id == "system-neon").unwrap();
        // In one card with the peripherals; the template's options over the type's defaults.
        assert_eq!((rig.place, rig.group.as_deref()), (Place::Bubble, Some("rig-neon")));
        assert_eq!(s.widgets.iter().find(|w| w.id == "peripherals-neon").unwrap().group.as_deref(), Some("rig-neon"));
        assert_eq!(rig.opts["show"], json!(["cpu", "gpu"]));
        assert_eq!(rig.opts["hover"], json!({ "colors": "accent", "rows": 3 }));
        let music = s.widgets.iter().find(|w| w.id == "media-neon").unwrap();
        assert_eq!(music.opts["viz"], json!({ "on": true, "style": "bars", "color": "accent" }));
        assert_eq!(music.opts["maxWidth"], json!(170));
    }
}
