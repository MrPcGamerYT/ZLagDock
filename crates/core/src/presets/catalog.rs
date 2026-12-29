//! The full templates themselves (Settings' Templates page), one entry each: its names, its
//! settings over its design's, its icon look and its widgets. Listed by section, in the order shown.
//! Numbers stay inside what Settings' pages allow and widget options are their options.json's;
//! a light glass (dark text) says its Start colour, as the bar's "auto" one is white.
//! The texts are `Words(en, es, en line, es line)`: scripts/i18n-extract.mjs reads them from here.
use super::Section::{self, *};
use super::{Theme, ThemeWidget, Words};
use serde_json::{Value, json};

/* ---- the glass ---- */

/// A custom glass: tint and its opacity, blur, vividness, top light, rim, neon.
#[allow(clippy::too_many_arguments)]
fn glass(tint: &str, alpha: f64, blur: f64, sat: f64, glow: f64, edge: f64, neon: f64) -> Value {
    json!({ "style": "custom", "glass": { "tint": tint, "tintAlpha": alpha, "blur": blur, "sat": sat, "glow": glow, "edge": edge, "neon": neon } })
}

/// A flat colour: no blur, no light.
fn solid(tint: &str, alpha: f64) -> Value {
    glass(tint, alpha, 0.0, 1.0, 0.0, 0.08, 0.0)
}

/// Dark glass lit by the accent's neon (it needs the dark to glow).
fn neon(tint: &str, alpha: f64, strength: f64) -> Value {
    glass(tint, alpha, 3.5, 1.0, 0.0, 0.0, strength)
}

/* ---- icon looks (`AppLook` for all apps) ---- */

/// The icons in one colour ("accent": the template's), and always only their coloured parts: white,
/// black and greys stay. Never a near-white: an icon's white glyph would be lost on it.
fn hue(color: &str) -> Value {
    json!({ "tint": color, "tintColorsOnly": true })
}

/// Each icon on a rounded square of `color`.
fn plate(color: &str, scale: f64) -> Value {
    json!({ "plate": color, "scale": scale })
}

fn outline(color: &str, width: f64) -> Value {
    json!({ "outline": color, "outlineWidth": width })
}

fn glow(color: &str, size: f64) -> Value {
    json!({ "glow": color, "glowSize": size })
}

fn shadow() -> Value {
    json!({ "shadow": true })
}

/// Two looks in one (the later's keys over).
fn both(a: Value, b: Value) -> Value {
    super::deep(&a, &b)
}

/* ---- widgets ---- */

fn widget(kind: &'static str, opts: Value) -> ThemeWidget {
    ThemeWidget { kind, group: None, opts }
}

/// The hardware as rings in the accent, in one card with the peripherals'.
fn rigs(show: &[&str]) -> ThemeWidget {
    ThemeWidget { kind: "system", group: Some("rig"), opts: json!({ "show": show, "format": "rings", "colors": "accent", "spacing": "compact", "hover": { "colors": "accent" } }) }
}

fn pads(only_low: bool) -> ThemeWidget {
    ThemeWidget { kind: "peripherals", group: Some("rig"), opts: json!({ "onlyLow": only_low }) }
}

/// The music while it plays, with a visualizer in the accent.
fn music(style: &str) -> ThemeWidget {
    widget("media", json!({ "idle": "hide", "maxWidth": 170, "viz": { "on": true, "style": style, "color": "accent" } }))
}

/// The music while it plays, title only.
fn quiet_music(max: u32) -> ThemeWidget {
    widget("media", json!({ "idle": "hide", "maxWidth": max, "viz": { "on": false } }))
}

fn system(show: &[&str], format: &str) -> ThemeWidget {
    widget("system", json!({ "show": show, "format": format, "spacing": "compact" }))
}

/* ---- clocks (over every clock's options) ---- */

fn time_only() -> Value {
    json!({ "show": "time", "weekday": false })
}

fn time24() -> Value {
    json!({ "show": "time", "hours": "24", "weekday": false })
}

/// The time over the short date, on the right.
fn stacked() -> Value {
    json!({ "show": "both", "dateStyle": "numeric", "weekday": false, "layout": "stack", "align": "right", "weight": "normal", "scale": 1 })
}

/// One line: weekday, date and time.
fn inline_date() -> Value {
    json!({ "show": "both", "dateStyle": "short", "weekday": true, "layout": "inline", "weight": "medium" })
}

fn t(id: &'static str, section: Section, base: &'static str, words: Words) -> Theme {
    Theme::new(id, section, base, words)
}

pub(super) fn all() -> Vec<Theme> {
    [windows(), islands(), systems(), uses(), gaming(), minimal(), palettes(), glassy()].into_iter().flatten().collect()
}

fn windows() -> Vec<Theme> {
    vec![
        t("win7", Windows, "win7", Words("Windows 7", "Windows 7", "Aero glass, big buttons, classic Start and the Windows 7 tray.", "Cristal Aero, botones grandes, Inicio clásico y la bandeja de Windows 7."))
            .set(json!({ "accent": "#3a8ee6", "notifyPanel": "Z LAG Dock", "notifyStyle": "win7", "notifyBannerStyle": "win7" })),
        // 8.1: accent #4617B4, its Start screen's default colour. Its clock flyout rises from the bar
        // over the clock, with no Action Center. The toasts' corner stays the user's.
        t("win81", Windows, "win81", Words("Windows 8.1", "Windows 8.1", "Flat purple bar with boxed buttons, the Start screen and the 8.1 tray. Windows and desktop stay as they are.", "Barra plana morada con botones en caja, pantalla Inicio y bandeja de 8.1. Ventanas y escritorio no cambian."))
            .set(json!({ "accent": "#4617b4", "notifyPanel": "Z LAG Dock", "notifyStyle": "win8", "notifyBannerStyle": "win8", "notifySide": "right", "notifyFrom": "bar" })),
        t("win10", Windows, "win10", Words("Windows 10", "Windows 10", "Black bar on the left, Start with tiles and a side notification panel.", "Barra negra a la izquierda, Inicio con iconos dinámicos y panel de notificaciones lateral."))
            .set(glass("#101010", 0.94, 3.5, 1.0, 0.0, 0.0, 0.0))
            .set(json!({ "accent": "#0078d7", "notifyPanel": "Z LAG Dock", "notifyStyle": "win10", "notifySide": "right", "notifyCalendar": false })),
        t("win11", Windows, "win11", Words("Windows 11", "Windows 11", "Centered icons and Windows' own Start, like a fresh Windows 11.", "Iconos centrados y el Inicio de Windows, como un Windows 11 recién instalado."))
            // Its dark material: a flat grey, no shine.
            .set(glass("#202020", 0.92, 6.0, 1.2, 0.0, 0.08, 0.0))
            .set(json!({ "accent": "#4cc2ff", "previewDelay": 400 })),
        t("retro95", Windows, "bar", Words("Windows 95 style", "Estilo Windows 95", "Solid grey bar, raised buttons, navy accent and nothing else.", "Barra gris lisa, botones en relieve, acento azul marino y nada más."))
            .set(glass("#c0c0c0", 1.0, 0.0, 1.0, 0.0, 0.6, 0.0))
            .set(json!({ "accent": "#000080", "iconSize": 20, "radius": 0, "align": "left", "indicator": "button", "hoverStyle": "button", "hoverLabel": false, "previews": false, "peek": false,
                         "trayStyle": "win10", "trayHover": "square", "startIcon": "Z LAG Dock", "startColor": "#000080" }))
            .clock(time_only()),
        t("retroxp", Windows, "bar", Words("Windows XP style", "Estilo Windows XP", "Bright blue bar with a light top, green accent and the two-column Start.", "Barra azul viva con brillo arriba, acento verde e Inicio de dos columnas."))
            .set(glass("#245edc", 1.0, 0.0, 1.0, 0.7, 0.3, 0.0))
            .set(json!({ "accent": "#5fd13b", "iconSize": 24, "radius": 0, "align": "left", "indicator": "button", "hoverStyle": "button", "hoverLabel": false, "previews": false,
                         "trayStyle": "win7", "startIcon": "Z LAG Dock", "startColor": "#7be04a", "startSeparator": false }))
            .clock(time_only()),
    ]
}

/// Each thing on an island of its own that grows into its panel; Start and the notifications pour
/// out of theirs, so both are Z LAG Dock's.
fn islands() -> Vec<Theme> {
    vec![
        t("island", Islands, "islands", Words("Islands", "Islas", "See-through islands: your AI usage on the left, the music beside your apps, and your PC, the date and the weather on the right.", "Islas transparentes: tu uso de IA a la izquierda, la música junto a tus apps y tu equipo, la fecha y el tiempo a la derecha."))
            .set(glass("#ffffff", 0.01, 0.0, 1.0, 0.2, 0.1, 0.0))
            .set(json!({ "accent": "#2ec4d6", "iconSize": 22, "barSize": 36, "radius": 22, "splitStart": false, "splitTray": false, "startColor": "accent", "startSeparator": false, "startMenu": "board", "trayIconSize": 16, "notifyPanel": "Z LAG Dock", "notifyFrom": "bar" }))
            .icons(hue("accent"))
            .clock(json!({ "show": "both", "dateStyle": "long", "weekday": true, "seconds": true, "layout": "inline", "align": "center", "highlight": false, "weight": "normal" }))
            .widgets(vec![
                widget("ai", json!({ "format": "line" })),
                widget("system", json!({ "show": ["cpu", "ram", "gpu", "battery", "gpuMem"], "format": "rings", "layout": "inline", "hover": { "columns": 3, "metrics": ["cpu", "gpu", "ram", "gpuMem", "disk", "battery", "gpuTemp"] } })),
                widget("peripherals", json!({ "hover": { "link": false } })),
                widget("media", json!({ "idle": "hide", "showArtist": false, "progress": false, "textOverflow": "scroll", "buttons": { "on": true }, "viz": { "on": true, "style": "bars", "color": "accent" } })),
                widget("weather", json!({})),
                widget("notifications", json!({})),
            ])
            .bubbles(&["ai+peripherals", "media", "main", "system", "clock+weather", "notifications"]),
        t("island-glass", Islands, "islands", Words("Glass islands on top", "Islas de cristal arriba", "Clear islands along the top edge: Start on the left, your apps in the middle and the date on the right.", "Islas transparentes en el borde de arriba: Inicio a la izquierda, tus apps en medio y la fecha a la derecha."))
            .set(glass("#1b2436", 0.42, 5.0, 1.6, 0.25, 0.28, 0.0))
            .set(json!({ "position": "top", "spread": true, "accent": "#8fb8ff", "iconSize": 22, "radius": 18, "startIcon": "Z LAG Dock", "startMenu": "grid", "startPosition": "left", "notifyPanel": "Z LAG Dock", "notifyFrom": "bar" }))
            .clock(inline_date())
            .widgets(vec![widget("media", json!({ "format": "cover", "idle": "hide", "maxWidth": 200 }))]),
    ]
}

fn systems() -> Vec<Theme> {
    vec![
        // The Dock and, in the corner, what the menu bar has: apart, each at its place. White squares
        // give every app the same shape, as macOS does.
        t("mac-dock", Systems, "dock", Words("macOS-style bar", "Barra estilo macOS", "Dark glass bar with big icons on white squares and a magnifier, and the time and tray in the corner.", "Barra de cristal oscuro con iconos grandes sobre cuadrados blancos y lupa, y la hora y la bandeja en la esquina."))
            .set(glass("#26262b", 0.55, 6.0, 1.6, 0.15, 0.2, 0.0))
            .set(json!({ "accent": "#ffffff", "iconSize": 36, "magnifyScale": 1.6, "radius": 22, "spread": true, "splitTray": true, "startIcon": "Z LAG Dock", "startSeparator": false, "startMenu": "full", "notifyPanel": "Z LAG Dock" }))
            .clock(inline_date())
            .icons(both(plate("#f4f4f6", 1.0), shadow())),
        t("mac-top", Systems, "grid", Words("Top menu bar", "Barra superior clásica", "Thin see-through bar on top with small black-and-white icons, date and time in one line.", "Barra fina y translúcida arriba con iconos pequeños en blanco y negro, fecha y hora en una línea."))
            .set(glass("#1c1c22", 0.5, 6.0, 1.7, 0.0, 0.1, 0.0))
            .set(json!({ "position": "top", "accent": "#4aa8ff", "iconSize": 18, "barSize": 30, "align": "left", "startIcon": "Z LAG Dock", "startMenu": "classic", "hoverLabel": false, "previews": false, "notifyPanel": "Z LAG Dock", "notifyFrom": "edge" }))
            .clock(inline_date())
            .icons(hue("#8e8e93")),
        t("ubuntu", Systems, "bar", Words("Ubuntu-style side bar", "Barra lateral estilo Ubuntu", "Aubergine bar down the left with an orange accent and plates under the icons.", "Barra berenjena a la izquierda con acento naranja y placas bajo los iconos."))
            .set(solid("#300a24", 0.94))
            .set(json!({ "position": "left", "accent": "#e95420", "iconSize": 28, "radius": 0, "startIcon": "Z LAG Dock", "startColor": "accent", "startMenu": "full", "notifyPanel": "Z LAG Dock" }))
            .clock(time_only())
            .icons(plate("#ffffff1f", 1.0)),
        t("kde", Systems, "grid", Words("KDE-style panel", "Panel estilo KDE", "Slate panel at the bottom, a blue line on open apps and Start with search.", "Panel gris azulado abajo, línea azul en las apps abiertas e Inicio con búsqueda."))
            .set(glass("#2a2e32", 0.94, 3.0, 1.0, 0.0, 0.14, 0.0))
            .set(json!({ "accent": "#3daee9", "iconSize": 26, "floating": true, "radius": 10, "align": "left", "indicator": "line", "hoverLabel": false, "startIcon": "Z LAG Dock", "startColor": "accent", "startSeparator": false }))
            .clock(stacked()),
    ]
}

fn uses() -> Vec<Theme> {
    vec![
        t("code", Uses, "win10", Words("Programming", "Programación", "Dense dark bar, CPU and RAM as text, 24-hour clock with seconds.", "Barra oscura y compacta, CPU y RAM en texto, reloj de 24 horas con segundos."))
            .set(solid("#1e1e1e", 0.97))
            .set(json!({ "accent": "#3794ff", "iconSize": 22, "showDesktop": false, "startMenu": "grid", "startIcon": "Z LAG Dock", "indicator": "line", "hoverLabel": true,
                         "peek": false, "previewDelay": 300, "notifyPanel": "Z LAG Dock", "panelOpacity": 0.92 }))
            .clock(json!({ "hours": "24", "seconds": true, "dateStyle": "numeric", "weekday": false }))
            .widgets(vec![widget("system", json!({ "show": ["cpu", "ram"], "format": "text", "layout": "inline", "spacing": "compact" })), quiet_music(160)]),
        t("studio", Uses, "dock", Words("Studio", "Estudio", "Floating bar with a big magnifier, separate bubbles and the cover of what plays.", "Barra flotante con mucha lupa, burbujas separadas y la portada de lo que suena."))
            .set(glass("#17171a", 0.88, 4.0, 1.2, 0.1, 0.14, 0.0))
            .set(json!({ "accent": "#ff7a59", "iconSize": 32, "magnifyScale": 1.6, "radius": 18, "splitStart": true, "splitTray": true, "startSeparator": false, "startMenu": "full", "notifyPanel": "Z LAG Dock" }))
            .widgets(vec![widget("media", json!({ "format": "cover", "idle": "hide", "buttons": { "on": true } }))])
            .bubbles(&["media", "main", "clock"])
            .clock(inline_date()),
        t("focus", Uses, "minimal", Words("Focus", "Concentración", "Small frosted bar, black-and-white icons, no labels or thumbnails, just the time.", "Barra pequeña y esmerilada, iconos en blanco y negro, sin nombres ni miniaturas, solo la hora."))
            .set(json!({ "style": "frosted", "accent": "#8b9cff", "iconSize": 22, "hoverLabel": false, "previews": false, "peek": false, "notifyPanel": "Z LAG Dock", "notifyCalendar": false }))
            .clock(time_only())
            .icons(hue("#8e8e93")),
        t("stream", Uses, "bar", Words("Streaming", "Directo", "Purple-black bar with mic and camera in view, the music and how the PC holds.", "Barra negra y violeta con micro y cámara a la vista, la música y cómo aguanta el PC."))
            .set(neon("#140a22", 0.94, 0.35))
            .set(json!({ "accent": "#9146ff", "iconSize": 24, "align": "left", "startIcon": "Z LAG Dock", "startSeparator": false, "startMenu": "full", "peek": false, "notifyPanel": "Z LAG Dock" }))
            .clock(time24())
            .widgets(vec![widget("privacy", json!({ "always": true })), system(&["cpu", "gpu", "net"], "text"), music("bars")]),
        t("music", Uses, "dock", Words("Music", "Música", "Deep rose glass with the cover, play buttons and a visualizer in its colors.", "Cristal rosa oscuro con la portada, botones de reproducción y un visualizador con sus colores."))
            .set(glass("#2a0a1f", 0.82, 4.0, 1.5, 0.15, 0.16, 0.0))
            .set(json!({ "accent": "#ff4d8d", "iconSize": 26, "radius": 24, "startIcon": "Z LAG Dock", "startSeparator": false, "magnify": false, "splitTray": true, "notifyPanel": "Z LAG Dock" }))
            .widgets(vec![widget("media", json!({ "format": "cover", "maxWidth": 240, "showApp": true, "buttons": { "on": true }, "viz": { "on": true, "style": "bars", "color": "cover" } }))])
            .bubbles(&["media", "main"])
            .clock(time_only()),
        t("monitor", Uses, "grid", Words("Monitoring", "Monitorización", "Thick black bar with CPU, GPU, RAM, disk and network graphs always in view.", "Barra negra gruesa con gráficas de CPU, GPU, RAM, disco y red siempre a la vista."))
            .set(solid("#08090c", 0.97))
            .set(json!({ "accent": "#2ee6a6", "iconSize": 24, "barSize": 52, "align": "left", "indicator": "line", "notifyPanel": "Z LAG Dock" }))
            .clock(json!({ "show": "both", "hours": "24", "seconds": true, "dateStyle": "numeric", "weekday": false }))
            .widgets(vec![system(&["cpu", "gpu", "ram", "disk", "net"], "graph")]),
        t("bigeasy", Uses, "bar", Words("Big and easy to see", "Grande y fácil de ver", "Huge icons with a white outline, large clock and strong contrast.", "Iconos enormes con contorno blanco, reloj grande y mucho contraste."))
            .set(solid("#000000", 1.0))
            .set(json!({ "accent": "#ffd400", "iconSize": 48, "radius": 0, "align": "left", "indicator": "line", "hoverLabel": true, "startIcon": "Z LAG Dock", "startColor": "accent", "startMenu": "full", "trayIconSize": 24, "previewDelay": 600, "notifyPanel": "Z LAG Dock" }))
            .clock(json!({ "show": "both", "dateStyle": "dayMonth", "weekday": true, "layout": "stack", "align": "right", "weight": "bold", "scale": 1.4 }))
            .icons(outline("#ffffff", 2.0)),
    ]
}

fn gaming() -> Vec<Theme> {
    vec![
        // A floating pill in black glass, neon light around it; full-screen Start.
        t("neon", Gaming, "minimal", Words("Neon", "Neón", "Floating black pill with a neon glow around it, glowing icons, CPU and GPU rings and the music.", "Píldora negra flotante con un brillo de neón alrededor, iconos que brillan, anillos de CPU y GPU y la música."))
            .colors(&["#00e5ff", "#ff2bd6", "#39ff14", "#a259ff", "#ff6a00", "#ff1744"])
            .set(neon("#040409", 0.92, 0.8))
            .set(json!({ "iconSize": 24, "radius": 18, "startIcon": "Z LAG Dock", "startColor": "accent", "startMenu": "full", "previews": true, "peek": false, "notifyPanel": "Z LAG Dock", "panelOpacity": 0.94 }))
            .clock(time24())
            .widgets(vec![rigs(&["cpu", "gpu"]), pads(false), music("bars")])
            .icons(glow("accent", 5.0)),
        // An attached bar of deep violet glass with a glow over it, like an 80s skyline.
        t("synthwave", Gaming, "bar", Words("Synthwave", "Synthwave", "Violet bar with a neon glow, outlined icons, the music as a wave and hardware rings.", "Barra violeta con brillo de neón, iconos con contorno, la música en onda y anillos del equipo."))
            .colors(&["#ff2bd6", "#b026ff", "#ff7b00", "#00e5ff", "#ff3864", "#ffd319"])
            .set(neon("#1a0636", 0.86, 0.8))
            .set(json!({ "iconSize": 24, "align": "left", "startIcon": "Z LAG Dock", "startColor": "accent", "startSeparator": false, "startMenu": "full", "indicator": "line", "previews": true, "peek": false, "notifyPanel": "Z LAG Dock" }))
            .clock(json!({ "show": "both", "hours": "24", "dateStyle": "numeric", "weekday": false, "layout": "stack", "align": "right", "weight": "normal", "scale": 1 }))
            .widgets(vec![music("wave"), rigs(&["cpu", "gpu", "ram"]), pads(false)])
            .icons(both(hue("accent"), outline("accent", 1.5))),
        // Esports: the apps in the middle, the PC's state in one corner and the tray in the other.
        t("arena", Gaming, "dock", Words("Arena", "Arena", "Neon bubbles for the apps and the tray, hardware rings, peripheral battery and no thumbnails.", "Burbujas de neón para las apps y la bandeja, anillos del equipo, batería de periféricos y sin miniaturas."))
            .colors(&["#ff1744", "#ff6a00", "#ffc400", "#00e676", "#2979ff", "#d500f9"])
            .set(neon("#07080f", 0.92, 0.45))
            .set(json!({ "iconSize": 24, "radius": 8, "magnify": false, "spread": true, "splitStart": false, "splitTray": true, "startIcon": "Z LAG Dock", "startColor": "accent", "startSeparator": false, "startMenu": "full", "previews": false, "peek": false }))
            .clock(json!({ "show": "time", "hours": "24" }))
            .widgets(vec![rigs(&["cpu", "gpu", "ram"]), pads(false)])
            .bubbles(&["system+peripherals", "main"]),
        // Almost nothing: a small black pill with a faint neon glow.
        t("stealth", Gaming, "minimal", Words("Stealth", "Sigilo", "Small black pill with a hint of neon, muted icons; peripherals only when one runs low.", "Píldora negra pequeña con un toque de neón e iconos apagados; los periféricos solo si les queda poca batería."))
            .colors(&["#39ff14", "#00e5ff", "#ff1744", "#ffc400", "#a259ff", "#ffffff"])
            .set(neon("#000000", 0.95, 0.2))
            .set(json!({ "iconSize": 22, "radius": 12, "hoverLabel": false, "previews": false, "peek": false, "startIcon": "Z LAG Dock", "notifyPanel": "Z LAG Dock", "notifyCalendar": false }))
            .clock(time24())
            .widgets(vec![rigs(&["cpu", "gpu"]), pads(true)])
            .icons(hue("#8b93a1")),
        t("terminal", Gaming, "grid", Words("Terminal", "Terminal", "Black bar on top, green phosphor icons and text readings, like an old monitor.", "Barra negra arriba, iconos verde fósforo y lecturas en texto, como un monitor antiguo."))
            .set(solid("#010801", 0.97))
            .set(json!({ "position": "top", "accent": "#33ff66", "iconSize": 20, "align": "left", "indicator": "line", "startIcon": "Z LAG Dock", "startSeparator": false, "startColor": "accent", "hoverLabel": false, "previews": false }))
            .clock(json!({ "show": "time", "hours": "24", "seconds": true, "blink": true, "weekday": false }))
            .widgets(vec![widget("system", json!({ "show": ["cpu", "ram", "net"], "format": "text", "layout": "inline", "spacing": "wide" }))])
            .icons(hue("accent")),
        t("cyberpunk", Gaming, "bar", Words("Cyberpunk", "Cyberpunk", "Square warning-yellow bar with black icons and hardware bars.", "Barra recta amarillo de aviso con iconos negros y barras del equipo."))
            .set(solid("#fcee0a", 0.97))
            .set(json!({ "accent": "#0b0b0b", "iconSize": 26, "radius": 0, "align": "left", "indicator": "line", "startIcon": "Z LAG Dock", "startColor": "#0b0b0b", "startMenu": "full", "hoverLabel": false, "trayHover": "square" }))
            .clock(time24())
            .widgets(vec![system(&["cpu", "gpu", "ram"], "bars")])
            .icons(hue("#0b0b0b")),
    ]
}

fn minimal() -> Vec<Theme> {
    vec![
        t("mono", Minimal, "minimal", Words("White on black", "Blanco sobre negro", "Black pill with the icons in black and white, nothing else.", "Píldora negra con los iconos en blanco y negro, sin nada más."))
            .set(glass("#0a0a0a", 0.93, 0.0, 1.0, 0.0, 0.12, 0.0))
            .set(json!({ "accent": "#ffffff", "iconSize": 24, "radius": 32, "hoverLabel": false }))
            .clock(time_only())
            .icons(hue("#808080")),
        t("essentials", Minimal, "minimal", Words("The essentials", "Lo imprescindible", "A tiny see-through pill: icons, clock and not a single extra.", "Una píldora transparente y diminuta: iconos, reloj y ni un extra."))
            .set(glass("#000000", 0.2, 2.0, 1.0, 0.0, 0.0, 0.0))
            .set(json!({ "accent": "#cfd8ff", "iconSize": 22, "radius": 30, "hoverLabel": false, "previews": false, "peek": false }))
            .clock(time_only())
            .icons(shadow()),
        t("paper", Minimal, "bar", Words("Paper", "Papel", "Flat warm white bar with ink-colored text and no decoration.", "Barra lisa blanco cálido con texto color tinta y sin adornos."))
            .set(solid("#faf8f3", 0.97))
            .set(json!({ "accent": "#2f5d9e", "iconSize": 24, "radius": 0, "startIcon": "Z LAG Dock", "startSeparator": false, "startColor": "#2a2a2e", "startMenu": "grid", "align": "left" }))
            .clock(stacked()),
    ]
}

fn palettes() -> Vec<Theme> {
    vec![
        // Everything in one colour, any: the card's dots, or their own.
        t("onecolor", Palettes, "minimal", Words("One color", "Un solo color", "Dark pill with your icons, Start and marks in the one color you pick.", "Píldora oscura con tus iconos, Inicio y las marcas del color que elijas."))
            .colors(&["#4f9dff", "#3ecf6e", "#ffb02e", "#ff5a5a", "#ff5fa2", "#a970ff"])
            .set(glass("#101114", 0.9, 3.0, 1.0, 0.0, 0.14, 0.0))
            .set(json!({ "iconSize": 24, "radius": 20, "startIcon": "Z LAG Dock", "startColor": "accent", "notifyPanel": "Z LAG Dock" }))
            .icons(hue("accent")),
        t("nord", Palettes, "dock", Words("Nord", "Nord", "Arctic blue-grey floating bar with frost-blue icons.", "Barra flotante gris azulado ártico con iconos azul escarcha."))
            .set(glass("#2e3440", 0.95, 3.0, 1.0, 0.0, 0.16, 0.0))
            .set(json!({ "accent": "#88c0d0", "iconSize": 24, "radius": 12, "magnify": false, "startSeparator": false, "startColor": "accent", "notifyPanel": "Z LAG Dock" }))
            .icons(hue("accent")),
        t("dracula", Palettes, "minimal", Words("Dracula", "Dracula", "Dark violet bubbles with purple icons and a pink Start.", "Burbujas violeta oscuro con iconos morados e Inicio rosa."))
            .set(solid("#282a36", 0.96))
            .set(json!({ "accent": "#bd93f9", "iconSize": 24, "radius": 14, "splitStart": true, "splitTray": true, "startIcon": "Z LAG Dock", "startColor": "#ff79c6", "startMenu": "grid" }))
            .clock(time_only())
            .icons(hue("#bd93f9")),
        t("catppuccin", Palettes, "minimal", Words("Catppuccin Mocha", "Catppuccin Mocha", "Soft mocha pill, mauve accent and a plate under each icon.", "Píldora mocha suave, acento malva y una placa bajo cada icono."))
            .set(glass("#1e1e2e", 0.95, 2.5, 1.0, 0.0, 0.12, 0.0))
            .set(json!({ "accent": "#cba6f7", "iconSize": 28, "radius": 24, "startColor": "accent", "splitTray": true, "notifyPanel": "Z LAG Dock" }))
            .icons(plate("#313244", 1.0)),
        t("gruvbox", Palettes, "grid", Words("Gruvbox", "Gruvbox", "Retro warm brown bar with an orange accent and square corners.", "Barra marrón cálida de aire retro con acento naranja y esquinas rectas."))
            .set(solid("#282828", 0.98))
            .set(json!({ "accent": "#fe8019", "iconSize": 26, "align": "left", "indicator": "flat", "hoverStyle": "button", "startColor": "#fabd2f", "startSeparator": false, "trayHover": "square" }))
            .clock(time24())
            .widgets(vec![system(&["cpu", "ram"], "text")])
            .icons(hue("#d79921")),
        t("tokyo", Palettes, "dock", Words("Tokyo Night", "Tokyo Night", "Indigo night glass with a violet glow around the icons.", "Cristal índigo nocturno con un resplandor violeta en los iconos."))
            .set(glass("#1a1b26", 0.92, 3.5, 1.3, 0.0, 0.16, 0.0))
            .set(json!({ "accent": "#7aa2f7", "iconSize": 24, "radius": 16, "magnify": false, "spread": true, "startIcon": "Z LAG Dock", "startColor": "#bb9af7", "splitStart": true, "splitTray": true, "notifyPanel": "Z LAG Dock" }))
            .clock(inline_date())
            .widgets(vec![quiet_music(180)])
            .icons(both(hue("accent"), glow("#bb9af780", 5.0))),
    ]
}

fn glassy() -> Vec<Theme> {
    vec![
        // Drops of clear glass, each app on one of its own.
        t("liquid", Glassy, "minimal", Words("Liquid glass", "Cristal líquido", "Clear, thick glass that bends what's behind at its edges: Start, your apps, the time and the tray apart, and every icon on a glass square.", "Cristal grueso y transparente que dobla lo que hay detrás en los bordes: Inicio, tus apps, la hora y la bandeja por separado, y cada icono sobre un cuadrado de cristal."))
            .set(both(glass("#000000", 0.18, 0.0, 1.0, 0.0, 0.22, 0.0), json!({ "glass": { "liquid": 1.0 } })))
            .set(json!({ "accent": "#ffffff", "iconSize": 32, "radius": 32, "splitStart": true, "splitTray": true, "startIcon": "Z LAG Dock", "startMenu": "grid", "notifyPanel": "Z LAG Dock" }))
            .clock(time_only())
            .icons(plate("#ffffff2e", 1.0))
            .bubbles(&["main", "clock"]),
        t("aurora", Glassy, "dock", Words("Aurora", "Aurora", "Night glass on top with a teal glow, teal icons with a violet halo and bubbles spread out.", "Cristal nocturno arriba con brillo turquesa, iconos turquesa con halo violeta y burbujas repartidas."))
            .set(glass("#07142b", 0.7, 5.5, 1.9, 0.1, 0.1, 0.5))
            .set(json!({ "position": "top", "magnify": false, "accent": "#3fffc2", "iconSize": 24, "radius": 24, "spread": true, "splitStart": true, "splitTray": true, "startColor": "accent" }))
            .icons(both(hue("accent"), glow("#a56bff", 5.0))),
        t("frost-top", Glassy, "bar", Words("Frosted top", "Escarcha superior", "Frosted bar against the top edge: the blur does all the work.", "Barra esmerilada pegada arriba, donde el desenfoque lo hace todo."))
            .set(glass("#c9d6ee", 0.18, 6.0, 1.7, 0.0, 0.14, 0.0))
            .set(json!({ "position": "top", "accent": "#8fb8ff", "iconSize": 24, "radius": 0, "startIcon": "Z LAG Dock", "startMenu": "windows" }))
            .clock(inline_date()),
    ]
}
