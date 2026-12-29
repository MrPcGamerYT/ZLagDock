//! The dock's settings (fields, JSON names and defaults as the old Settings wrote them),
//! stored in %APPDATA%\ZLagDock\settings.json. Only the Settings process writes that file (write a
//! temp file and rename it over, so a reader never sees half a file); the dock reads it with
//! [`get`] and follows changes with [`watch`] (`Event::Settings`).
//! Dock-owned state (pins, icon order, tray pins...) lives next to it in state.json ([`DockState`]),
//! written only by the dock, always through [`update_state`].
use crate::bus::{Event, emit};
use crate::sources::ai::switch::switched;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Once, OnceLock, RwLock};
use std::{fs, io, thread, time::Duration};
use windows::Win32::Foundation::WAIT_OBJECT_0;
use windows::Win32::Storage::FileSystem::{
    FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE, FindFirstChangeNotificationW,
    FindNextChangeNotification,
};
use windows::Win32::System::Threading::{INFINITE, WaitForSingleObject};
use windows::core::HSTRING;

/// Every knob of the glass. Older files' `refract`, `aberration` and `bevel` (never read) are
/// ignored on load, as any unknown key: the refraction is `liquid`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Glass {
    pub tint: String,
    pub tint_alpha: f32,
    /// Mip level, 0–6.
    pub blur: f32,
    pub sat: f32,
    pub glow: f32,
    pub edge: f32,
    /// Neon, 0–1: the bubbles' edge lit in the accent, glowing out around them (the gaming
    /// templates'). 0: off.
    pub neon: f32,
    /// How much the glass bends what's behind at its edges, 0–1. 0: not (nor in files without it: it
    /// costs the graphics card something).
    #[serde(default)]
    pub liquid: f32,
}

impl Glass {
    /// The glass styles' presets; unknown names give "glass".
    pub fn preset(style: &str) -> Glass {
        let (tint, tint_alpha, blur, sat, glow) = match style {
            "clear" => ("#ffffff", 0.0, 0.0, 1.15, 1.0),
            "frosted" => ("#d9e0f2", 0.18, 4.5, 1.5, 1.0),
            "midnight" => ("#080d1f", 0.6, 3.2, 1.2, 1.0),
            "black" => ("#050508", 0.88, 3.5, 1.0, 0.5),
            "white" => ("#f7f7fa", 0.62, 3.2, 1.1, 1.0),
            // (Clear, for what it bends to be seen; dark enough for white text.)
            _ => ("#000000", 0.18, 0.0, 1.0, 0.0),
        };
        Glass {
            tint: tint.into(),
            tint_alpha,
            blur,
            sat,
            glow,
            edge: 0.22,
            neon: 0.0,
            liquid: if style == "glass" { 1.0 } else { 0.0 },
        }
    }
}

impl Default for Glass {
    fn default() -> Self {
        Glass {
            tint: "#ffffff".into(),
            tint_alpha: 0.04,
            blur: 1.2,
            sat: 1.4,
            glow: 0.3,
            liquid: 0.0,
            ..Glass::preset("glass")
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Default)]
#[serde(rename_all = "lowercase")]
pub enum Position {
    #[default]
    Bottom,
    Top,
    Left,
    Right,
}

impl Position {
    /// At the left or right edge: the bar runs down the screen.
    pub fn vertical(self) -> bool {
        matches!(self, Position::Left | Position::Right)
    }

    /// At the top or left edge: the bar sits at the low end of the axis across it, and what
    /// grows out of it (magnified icons, labels, panels) goes the positive way.
    pub fn near(self) -> bool {
        matches!(self, Position::Top | Position::Left)
    }
}

/// Before Start, after the apps, in a bubble, or next to the tray.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Default)]
#[serde(rename_all = "lowercase")]
pub enum Place {
    #[serde(rename = "beforeStart")]
    BeforeStart,
    Dock,
    #[default]
    Bubble,
    Tray,
}

/// A widget on the bar.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct WidgetInstance {
    pub id: String,
    /// One of [`WIDGET_TYPES`].
    #[serde(rename = "type")]
    pub kind: String,
    pub place: Place,
    /// Bubble widgets with the same group share one card; None = a card of its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// The type's own options (over its options.json's defaults), parsed by
    /// the widget itself.
    #[serde(default)]
    pub opts: Value,
}

/// A block of Z LAG Dock's Start made of blocks (dock popups/start/bento.rs): what it shows (one of its
/// lists or a widget type's panel) and where, in cells of its grid.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default)]
pub struct StartBlock {
    pub kind: String,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

/// Widget types the dock knows; instances of others are dropped on load (so are those of retired
/// types: "toggles", whose switches moved to the bar's menu and the tray's status icons). "sound",
/// "network", "battery", "bluetooth", "notifications", "keyboard" and "awake" aren't widgets of their own:
/// they are the tray's icons taken out onto the bar ([`TRAY_ICONS`]).
pub const WIDGET_TYPES: &[&str] = &[
    "ai",
    "clock",
    "media",
    "weather",
    "system",
    "sound",
    "display",
    "agenda",
    "battery",
    "network",
    "bluetooth",
    "notifications",
    "peripherals",
    "keyboard",
    "desktop",
    "clipboard",
    "awake",
    "privacy",
    "command",
];

/// Windows' tray icons that can be taken out of the tray onto the bar: (`traySystem` name, widget
/// type). Taken out, the icon is an instance of that type in `widgets` (one at most), which holds
/// only where it is (place, card, order: it's placed, grouped and arranged like any widget); the
/// type draws its hover panel. Its options stay in `traySystem.<name>` wherever it is, and it
/// looks the same in both places. Bluetooth, the notifications bell and the input language
/// indicator are Z LAG Dock's own drawings (Windows 11 draws its own inside its taskbar); the bell's
/// type has no panel (its hover is its tooltip). New entries need no migration: a missing
/// `traySystem.<name>` is `SysIcon::default()`.
pub const TRAY_ICONS: &[(&str, &str)] = &[
    ("volume", "sound"),
    ("network", "network"),
    ("power", "battery"),
    ("bluetooth", "bluetooth"),
    ("notifications", "notifications"),
    ("keyboard", "keyboard"),
    ("awake", "awake"),
];

/// The tray icons whose Windows panel is Quick Settings over a page of its own.
const QS_ICONS: [&str; 4] = ["volume", "network", "bluetooth", "power"];

/// Click `name` has until the user picks one: "auto" for the Quick Settings icons (see
/// [`resolve_click`]), "flyout" (Windows' panel) for the rest.
pub fn default_click(name: &str) -> &'static str {
    if QS_ICONS.contains(&name) {
        "auto"
    } else {
        "flyout"
    }
}

/// A saved click as it acts: "auto" detects this Windows — Windows' own flyout where it works
/// for that icon (the Wi-Fi list on Windows 10 and 11; Quick Settings for the Quick Settings
/// icons on Windows 11), our own panel below that, where stock opens nothing (Windows 10's
/// sound, Bluetooth and power). A click always works, stock-style where stock works.
pub fn resolve_click<'a>(name: &str, click: &'a str) -> std::borrow::Cow<'a, str> {
    if click != "auto" {
        return std::borrow::Cow::Borrowed(click);
    }
    if QS_ICONS.contains(&name) && crate::shell::flyouts::os_build() < stock_from(name) {
        std::borrow::Cow::Borrowed("panel")
    } else {
        std::borrow::Cow::Borrowed("flyout")
    }
}

/// The first Windows build whose own flyout `name` opens: Windows 11 (Quick Settings, with
/// Win+A where the link has no handler). Windows 10 has the network flyout too; its other
/// Quick Settings icons fall back to our panel.
fn stock_from(name: &str) -> u32 {
    if name == "network" { 0 } else { 22000 }
}

/// The tray icons that were widgets of their own before schema 2 (`take_out_widgets`).
const SCHEMA2_ICONS: [&str; 3] = ["volume", "network", "power"];

/// The tray icon a widget type is (None: a widget of its own).
pub fn icon_of(kind: &str) -> Option<&'static str> {
    TRAY_ICONS.iter().find(|(_, k)| *k == kind).map(|&(n, _)| n)
}

/// The widget type of tray icon `name` (None: it can't leave the tray).
pub fn kind_of(name: &str) -> Option<&'static str> {
    TRAY_ICONS.iter().find(|(n, _)| *n == name).map(|&(_, k)| k)
}

/// One of Windows' own tray icons, or one of Z LAG Dock's status icons ("mic": the microphone in use or
/// muted, its click fixed; "awake": keep awake). `show`: shown at all (in the tray, or on the bar
/// if taken out). `always`: a status icon shown with its state off too, not only meanwhile (the
/// bell has its own, in `opts`). `click`: "flyout"
/// (Windows' Quick Settings) | "settings" (its page in Windows' Settings) | "mute" / "micmute" /
/// "mixer" / "outputs" (volume) | "networks" (Windows' Wi-Fi list) / "wifi" (Wi-Fi on / off) /
/// "wifisettings" (network) | "battery" / "mode" / "awake" (power: its settings page / the next
/// power mode / keep awake on or off) | "add" (Windows' "Add a device") / "bluetooth" (Bluetooth on
/// / off) (bluetooth, whose "flyout" is Quick Settings on its Bluetooth page) | (notifications:
/// "flyout" is the notification center) | (keyboard: "flyout" moves to the next layout) | (awake: "flyout" turns it on, for its options' `click`, or off) | "dnd" (the bell: Do not disturb on or off) | "panel"
/// (an icon with a panel: the click opens it, hovering doesn't) | "none" | "custom" (runs
/// `command`: a path, URL or URI).
/// `hover`: "panel" (its widget type's popover, [`TRAY_ICONS`]) | "tip" | "none".
/// `opts`: the [`TRAY_ICONS`] ones' options, read with their widget type's schema
/// (apps/dock/src/widgets/options/<type>.json): its look, wherever it is (what goes with the icon, the
/// battery's colours, the volume's wheel) and its panel (`hover`). Was `pop` (only the panel).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct SysIcon {
    pub show: bool,
    pub always: bool,
    pub click: String,
    pub command: String,
    pub hover: String,
    #[serde(alias = "pop", skip_serializing_if = "Value::is_null")]
    pub opts: Value,
}

impl Default for SysIcon {
    fn default() -> Self {
        SysIcon {
            show: true,
            always: false,
            click: "flyout".into(),
            command: String::new(),
            hover: "panel".into(),
            opts: Value::Null,
        }
    }
}

/// `app_looks`' key for "All apps": the look of every app the user hasn't given effects of its
/// own. Its name and image aren't used.
pub const ALL_APPS: &str = "*";

/// An app's look on the bar. Empty / 0: the app's own. Colours are
/// `#rrggbb`, or "accent"; sizes are px of a 64 px icon.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct AppLook {
    pub name: String,
    /// data: URL of the user's image (`imageToIcon`).
    pub image: String,
    /// The icon in one colour, its shading kept.
    pub tint: String,
    /// How much of that colour, 0.1–1 (1: all of it; less lets its own colours through).
    pub tint_strength: f32,
    /// Only the icon's coloured parts take that colour (its hue): white, black and greys stay.
    pub tint_colors_only: bool,
    /// A rounded square behind the icon.
    pub plate: String,
    pub outline: String,
    pub outline_width: f32,
    pub glow: String,
    pub glow_size: f32,
    pub shadow: bool,
    /// Its size in the tile, 0.5–1.
    pub scale: f32,
}

impl Default for AppLook {
    fn default() -> Self {
        AppLook {
            name: String::new(),
            image: String::new(),
            tint: String::new(),
            tint_strength: 1.0,
            tint_colors_only: false,
            plate: String::new(),
            outline: String::new(),
            outline_width: 3.0,
            glow: String::new(),
            glow_size: 8.0,
            shadow: false,
            scale: 1.0,
        }
    }
}

impl AppLook {
    /// Anything that changes the icon.
    pub fn draws(&self) -> bool {
        let none = AppLook {
            name: self.name.clone(),
            tint_strength: self.tint_strength,
            tint_colors_only: self.tint_colors_only,
            outline_width: self.outline_width,
            glow_size: self.glow_size,
            ..AppLook::default()
        };
        *self != none
    }
}

/// A folder of pinned apps on the bar. Its apps are pinned by being in it
/// (state.json's pins needn't list them); an app is in one folder at most.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct Folder {
    /// Stable, made once ("f" + a time in base 36): the layout's `folder:<id>`.
    pub id: String,
    pub name: String,
    /// App keys (as pins: `shell:AppsFolder\<AUMID>` or the exe path), in order.
    pub apps: Vec<String>,
    /// The folder's colour (its tile, its capsule when open): "" the bar's glass | "accent" | "#rrggbb".
    pub color: String,
    /// Its own icon: "" none | a `data:image/png;base64,…` URL (an emoji is drawn to one by
    /// Settings: the dock's renderer has no colour emoji). Shown by the "icon" look.
    pub icon: String,
    /// Its own look ("grid" | "stack" | "fan" | "icon"), "" = `Settings::folder_look`.
    pub look: String,
}

/// settings.json's contents. Lengths are logical px.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    /// A glass style name (`Glass::preset`) or "custom".
    pub style: String,
    pub glass: Glass,
    pub icon_size: f32,
    /// The bar's thickness (a vertical bar's width), logical px: 0, or less than its icons need, is
    /// as thick as they need (icon + its padding). Thicker, the icons, buttons and widgets keep
    /// their size, centred across it; down a vertical bar the widgets' columns take the room.
    pub bar_size: f32,
    pub magnify: bool,
    /// 1.2 – 2.
    pub magnify_scale: f32,
    pub position: Position,
    pub full_width: bool,
    /// Where the main bar sits (Windows' taskbar alignment): "center" | "left" | "right". Single-bar
    /// shapes (full width / attached): "left" puts Start and apps at the left edge, the tray stays
    /// at the right, like the Windows 10 taskbar ("right" is centred). Spread: next to the bubbles
    /// at that edge instead of centred (arranging the bar moves it there). The pill ignores it.
    pub align: String,
    /// Full-width strip, bubbles pushed to the edges (those before "main" in `bubble_order` at the
    /// left one), the main bar centred on screen unless `align` says otherwise. On a single bar, only
    /// the tray goes to its end ([`Settings::tray_far`]).
    pub spread: bool,
    /// Each dock lists only the windows on its own monitor.
    pub per_monitor: bool,
    /// Which monitors get a dock: "all" | "primary".
    pub monitors: String,
    /// Hovering an open app shows its windows' thumbnails...
    pub previews: bool,
    /// ...after this many ms.
    pub preview_delay: f32,
    /// Hovering a thumbnail shows that window full size.
    pub peek: bool,
    /// The thumbnails of an app with a media session (Spotify, a browser playing) end in its
    /// previous / play-pause / next buttons.
    pub preview_media: bool,
    /// ...and of an app with sound, in its volume-mixer slider.
    pub preview_volume: bool,
    /// Hovering a tile shows its name above it.
    pub hover_label: bool,
    /// Without the magnifier, what marks the hovered tile: "slide" (a soft backdrop gliding
    /// between tiles) | "button" (that tile lights up as a Windows 7 taskbar button).
    pub hover_style: String,
    /// Open apps: "dots" (one per window under the icon) | "button" (a Windows 7 button frame) |
    /// "line" (Windows 10's flat button with a line under it) | "flat" (Windows 8.1's flat tinted box).
    pub indicator: String,
    /// A "show desktop" strip at the screen's right end of the bar.
    pub show_desktop: bool,
    /// Per app (its dock key, `apps::app_key`): the user's own name and icon, and effects drawn on
    /// the icon (`applook`).
    pub app_looks: BTreeMap<String, AppLook>,
    /// App tile menu: "End task" / "Properties" rows.
    pub menu_end_task: bool,
    pub menu_properties: bool,
    /// Folders of pinned apps on the bar ([`Folder`]). Where each sits among the bar's icons is
    /// `folder:<id>` in state.json's layout, as an app's key is.
    pub folders: Vec<Folder>,
    /// A closed folder's look: "grid" (2×2 of its first apps, as Windows 11's Start folders) |
    /// "stack" (its first apps one behind another) | "fan" | "icon" (the folder's own icon). A
    /// folder can have its own (`Folder::look`).
    pub folder_look: String,
    /// A closed folder shows how many apps it holds.
    pub folder_count: bool,
    /// Where a folder opens: "bar" (its apps slide out next to it, in a capsule of its colour) |
    /// "panel" (a grid over the bar, as the other panels).
    pub folder_open: String,
    /// Resting the pointer on a folder opens it (a click always does).
    pub folder_hover: bool,
    /// Opening a folder closes the others.
    pub folder_single: bool,
    /// Starting an app from a folder closes it.
    pub folder_close_on_launch: bool,
    /// A folder's apps while open: "inside" (the folder shows their dots) | "out" (each running one
    /// gets its own tile on the bar right after its folder, and leaves the folder while it runs).
    pub folder_running: String,
    /// Space plays or pauses the player under the pointer (a preview, the media widget).
    pub media_space: bool,
    /// The wheel on a preview or the media widget sets that app's volume.
    pub media_wheel: bool,
    /// Notification area: "modern" (Z LAG Dock's) | "win7" (Windows 7's sizes, its white panel) | "win8"
    /// (Windows 8.1's: flat hover, a triangle arrow, its overflow panel in the bar's colour) |
    /// "win10" (Windows 10's: flat, its overflow panel on the bar).
    pub tray_style: String,
    /// Tray icons' size in px (bar and menu), 0: the style's own.
    pub tray_icon_size: f32,
    /// Columns of the hidden-icons menu, 0: the style's own.
    pub tray_cols: u32,
    /// What marks the hovered tray icon: "soft" (rounded backdrop) | "square" | "circle" | "none".
    pub tray_hover: String,
    /// Icons can be dragged (pin, reorder) and the arrow slid.
    pub tray_movable: bool,
    /// Windows' own icons by name (volume, network, power, hardware), Z LAG Dock's own drawings of
    /// Windows 11's (bluetooth, notifications) and Z LAG Dock's status icons (mic, awake): shown or hidden, their click, hover and options (the battery's look among them:
    /// before schema 2, `trayBattery` / `trayBatteryColor`).
    pub tray_system: BTreeMap<String, SysIcon>,
    /// The Start button in its own bubble.
    pub split_start: bool,
    /// Line between Start and the apps (when not split).
    pub start_separator: bool,
    /// Z LAG Dock's Start menus show the most used apps (startdata::frequent).
    pub start_frequent: bool,
    /// Z LAG Dock's Start menus show the apps added lately (startdata::recently_added).
    pub start_recent: bool,
    /// Z LAG Dock's dashboard Start shows the files opened lately (startdata::recent_files).
    pub start_files: bool,
    /// The blocks of Z LAG Dock's Start made of blocks, as the user left them (none: as it comes).
    pub start_blocks: Vec<StartBlock>,
    /// Start's search: files and folders from Windows' index (shell/finder.rs).
    pub search_index: bool,
    /// Start's search: folders Z LAG Dock reads itself (shell/crawl.rs), the names or paths it leaves
    /// out (`*` for anything), and whether hidden and system files count.
    pub search_folders: Vec<String>,
    pub search_exclude: Vec<String>,
    pub search_hidden: bool,
    /// Start's search: a query that starts with `search_prefix` looks inside files (text files up
    /// to `search_content_mb` MB in Z LAG Dock's folders; anything Windows' index read).
    pub search_content: bool,
    pub search_prefix: String,
    pub search_content_mb: u32,
    /// Debloat (shell/debloat.rs), while Z LAG Dock runs: Windows' Start (when Z LAG Dock's replaces it),
    /// notifications (the same), search, widgets and Copilot at rest; Bing out of Windows' search.
    pub debloat_start: bool,
    pub debloat_notify: bool,
    pub debloat_search: bool,
    pub debloat_widgets: bool,
    pub debloat_copilot: bool,
    pub debloat_bing: bool,
    /// The welcome was shown (Settings' welcome page). A settings file from before it: yes.
    pub onboarded: bool,
    /// The newest news (apps/dock/assets/news.json) told of, and Debloat's savings told once
    /// (dock: intro.rs).
    pub news_seen: String,
    pub savings_told: bool,
    /// The newest update a notification told of, so each is told once (dock: intro.rs).
    pub update_told: String,
    /// Tray icons + clock in their own bubble.
    pub split_tray: bool,
    /// Off: an attached Windows-style taskbar (full width, flush with the edge, square, one bar).
    pub floating: bool,
    /// The Start button's icon: a glyph of the dock's ui/apps/start.slint, "Z LAG Dock" or "custom".
    pub start_icon: String,
    /// data: URL of the user's own Start image (startIcon "custom").
    pub start_image: String,
    /// "auto" (dock text color), "accent" or a hex color; SVG icons only.
    pub start_color: String,
    /// What the Start button opens: "windows" (Windows' Start) | "classic" (Windows 7's) | "grid"
    /// | "full" | "search" (a search box in the middle of the screen) | "board" (cards) | "side" (a
    /// panel down the screen's side) | "bento" (blocks the user arranges) | "win10" (Windows 10's) | "win8" (Windows 8.1's Start screen);
    /// all but the first are Z LAG Dock's own menus (popups/start.rs).
    pub start_menu: String,
    /// Where Z LAG Dock's Start menu opens: "button" (over the Start button) | "left" | "center" |
    /// "right" of the screen; "" the menu's own place (the grid and the cards centred, the others on
    /// the button). The side panel takes only "right" (else it is at the left); the full-screen
    /// ones and the search box have none.
    pub start_position: String,
    /// What a click on the clock or the notifications bell opens: "windows" (Windows' calendar and
    /// notification center) | "Z LAG Dock" (Z LAG Dock's own panel, popups/notify.rs).
    pub notify_panel: String,
    /// Z LAG Dock's panel shows the month under the notifications.
    pub notify_calendar: bool,
    /// Z LAG Dock's panel: the screen side it sits on, "right" | "left".
    pub notify_side: String,
    /// Z LAG Dock's panel comes in "bar" (from the bar) | "edge" (from the screen's side).
    pub notify_from: String,
    /// Z LAG Dock's panel's look: "modern" (floating cards) | "win7" (Windows 7's clock flyout: the
    /// calendar only, in its white glass-framed look; the bell opens Windows' center) | "win8"
    /// (Windows 8.1's clock flyout: the calendar only, flat; menus and hover panels take 8.1's flat
    /// look too, dock ui.rs `flat`) | "win10" (Windows 10's Action Center: against the screen's
    /// edge, the room's whole height, square).
    pub notify_style: String,
    /// Z LAG Dock's banners' look: "modern" (cards in `notifyCorner`) | "win7" (Windows 7's balloons
    /// over the tray) | "win8" (Windows 8.1's flat toast, 385 x 90, always the top right).
    pub notify_banner_style: String,
    /// The notification panel's design template (Settings → Notifications): "default" |
    /// "compact" (300 wide) | "windows11" | "windows10" (Windows' own 396; windows10 also
    /// brings the modern panel to the screen's edge, like Windows 10's Action Center).
    pub notify_template: String,
    /// The banners' design template: "default" | "compact" (300 wide) | "windows10"
    /// (bottom-right corner, like Windows 10's toasts).
    pub banner_template: String,
    /// Windows 10's quick actions in its panel, in order (dock popups/notify.rs `ACTIONS` ids).
    pub notify_actions: Vec<String>,
    /// Who shows a notification as it arrives: "windows" (its banners) | "Z LAG Dock" (Z LAG Dock's,
    /// popups/banners.rs; Windows' are turned off per app meanwhile).
    pub notify_banners: String,
    /// The screen corner Z LAG Dock's banners come up in: "bottom-right" | "bottom-left" | "top-right"
    /// | "top-left".
    pub notify_corner: String,
    /// The notification sound (Windows' own, set while Z LAG Dock runs): "" Windows' choice (left
    /// alone), "none", or a .wav file (environment variables allowed).
    pub notify_sound: String,
    /// The charms bar (Windows 8.1's side bar of Search, Start, Devices and Settings, dock
    /// popups/charms.rs): off by default; on, Win+C opens it. Nothing listens for Win+C while off.
    pub charms: bool,
    /// Z LAG Dock's own Alt+Tab instead of Windows' (dock popups/switcher.rs). Nothing listens for it while off.
    pub alt_tab: bool,
    /// How it shows the windows: "thumbs" (live pictures) | "icons" | "list".
    pub alt_tab_view: String,
    /// "small" | "medium" | "large".
    pub alt_tab_size: String,
    /// Where on the screen: "center" | "top" | "bottom". In Islands it comes out of the bar.
    pub alt_tab_place: String,
    /// What's behind it: "none" | "dim" (the screen darkens) | "peek" (and the window picked shows
    /// where it is, full size).
    pub alt_tab_behind: String,
    /// Typing while it's open finds a window by its title or its app.
    pub alt_tab_search: bool,
    /// Minimized windows too.
    pub alt_tab_minimized: bool,
    /// Only the windows of the pointer's monitor.
    pub alt_tab_here: bool,
    /// One entry per app, not per window.
    pub alt_tab_apps: bool,
    /// Alt and the key over Tab go through the windows of the app in front.
    pub alt_tab_same: bool,
    /// What each key does, along its bottom.
    pub alt_tab_keys: bool,
    /// Z LAG Dock's on-screen indicator (dock popups/osd.rs), a pill over the bar like Windows 11's
    /// volume one. The volume keys are Z LAG Dock's (Windows' own indicator no longer shows) and show it...
    pub osd_volume: bool,
    /// ...the microphone muted or unmuted, from anywhere...
    pub osd_mic: bool,
    /// ...and Wi-Fi, Bluetooth, Keep awake, dark mode or the desktop icons turned on or off from
    /// the bar (its tray icons' clicks, its menu).
    pub osd_toggles: bool,
    /// Which charms it shows, in Windows' order (popups/charms.rs `CHARMS` ids); none: it never opens.
    pub charms_items: Vec<String>,
    /// How opaque menus and panels are (0.8–1: there's no blur behind them).
    pub panel_opacity: f32,
    /// How opaque Windows File Explorer windows are (0–1): 1 is solid, 0.7 the default. A small
    /// worker in `shell/explorer.rs` applies it to every open and new Explorer window. It does
    /// not change Z LAG Dock's own bar or panels.
    pub shell_transparency: f32,
    /// "auto" (follows Windows) | "en" | "es" | a language of the dock's lang.rs (LANGS).
    pub lang: String,
    /// Updates offered in Settings: "all" (previews, the nightly builds, too) | "stable" (official
    /// releases only). Anything else loads as "all" (`parse`); read it with [`Settings::nightly`].
    pub updates: String,
    pub widgets: Vec<WidgetInstance>,
    /// Every panel of a widget or a tray icon opens with a click, not by hovering; each one's own
    /// way (`popClick`, a tray icon's `click` and `hover`) stays saved. Read it with
    /// [`Settings::panels_on_click`].
    pub widget_panels_on_click: bool,
    /// The Islands design ([`Settings::islands`]).
    pub expand_widgets: bool,
    /// The bar's widgets and bubbles stay put: dragging one moves nothing.
    pub lock_bar: bool,
    /// The bar hides by itself until the pointer gets to its edge ("auto" hide mode), and comes over fullscreen apps too.
    pub auto_hide: bool,
    /// How the bar hides: "smart" (up and on top until a maximized app takes this monitor),
    /// "auto" (the classic tuck until the pointer reaches its edge), "never" (always on top).
    /// "auto": the pointer must be on the bar's edge of the screen to bring it back — pointing
    /// anywhere inside the bar never shows it, like Windows' own taskbar. Other edge: never.
    pub hide_mode: String,
    pub auto_hide_full: bool,
    /// Win+1 to Win+0 press the bar's buttons; off, they are Windows'.
    pub win_numbers: bool,
    /// Order of the bubbles around the bar: "start", "main", "tray", "w:<widget id>" / "g:<group>".
    pub bubble_order: Vec<String>,
    pub radius: f32,
    pub accent: String,
    pub schema: u32,
}

/// A fresh install's settings.
impl Default for Settings {
    fn default() -> Self {
        Settings {
            style: "glass".into(),
            glass: Glass::default(),
            icon_size: 28.0,
            bar_size: 0.0,
            magnify: false,
            magnify_scale: 1.6,
            position: Position::Bottom,
            full_width: false,
            align: "center".into(),
            spread: false,
            per_monitor: false,
            monitors: "all".into(),
            previews: true,
            preview_delay: 500.0,
            peek: true,
            preview_media: true,
            preview_volume: true,
            hover_label: false,
            hover_style: "slide".into(),
            indicator: "dots".into(),
            show_desktop: false,
            app_looks: BTreeMap::new(),
            menu_end_task: false,
            menu_properties: false,
            folders: Vec::new(),
            folder_look: "grid".into(),
            folder_count: false,
            folder_open: "bar".into(),
            folder_hover: false,
            folder_single: true,
            folder_close_on_launch: false,
            folder_running: "inside".into(),
            media_space: true,
            media_wheel: true,
            tray_style: "modern".into(),
            tray_icon_size: 0.0,
            tray_cols: 0,
            tray_hover: "soft".into(),
            tray_movable: true,
            tray_system: BTreeMap::new(),
            split_start: false,
            start_separator: true,
            start_frequent: true,
            start_recent: true,
            start_files: true,
            start_blocks: Vec::new(),
            search_index: true,
            search_folders: Vec::new(),
            search_exclude: crate::shell::crawl::DEFAULT_EXCLUDE
                .iter()
                .map(|s| s.to_string())
                .collect(),
            search_hidden: false,
            search_content: true,
            search_prefix: ">".into(),
            search_content_mb: 10,
            debloat_start: true,
            debloat_notify: true,
            debloat_search: true,
            debloat_widgets: true,
            debloat_copilot: true,
            debloat_bing: false,
            onboarded: false,
            news_seen: String::new(),
            savings_told: false,
            update_told: String::new(),
            split_tray: false,
            floating: true,
            start_icon: "grid".into(),
            start_image: String::new(),
            start_color: "auto".into(),
            start_menu: "grid".into(),
            start_position: String::new(),
            notify_panel: "Z LAG Dock".into(),
            notify_calendar: true,
            notify_side: "right".into(),
            notify_from: "bar".into(),
            notify_style: "modern".into(),
            notify_banner_style: "modern".into(),
            notify_template: "compact".into(),
            banner_template: "compact".into(),
            notify_actions: [
                "network",
                "focus",
                "settings",
                "project",
                "connect",
                "bluetooth",
                "vpn",
                "location",
            ]
            .map(String::from)
            .to_vec(),
            notify_banners: "Z LAG Dock".into(),
            notify_corner: "bottom-right".into(),
            notify_sound: String::new(),
            charms: false,
            alt_tab: true,
            alt_tab_view: "thumbs".into(),
            alt_tab_size: "medium".into(),
            alt_tab_place: "center".into(),
            alt_tab_behind: "dim".into(),
            alt_tab_search: true,
            alt_tab_minimized: true,
            alt_tab_here: false,
            alt_tab_apps: false,
            alt_tab_same: true,
            alt_tab_keys: true,
            osd_volume: true,
            osd_mic: true,
            osd_toggles: true,
            charms_items: ["search", "start", "devices", "settings"]
                .map(String::from)
                .to_vec(),
            panel_opacity: 1.0,
            shell_transparency: 0.7,
            lang: "auto".into(),
            updates: "stable".into(),
            widgets: Vec::new(),
            widget_panels_on_click: false,
            expand_widgets: false,
            lock_bar: false,
            auto_hide: false,
            hide_mode: "smart".into(),
            auto_hide_full: true,
            win_numbers: true,
            bubble_order: Vec::new(),
            radius: 22.0,
            accent: "#7c6cff".into(),
            schema: SCHEMA,
        }
    }
}

/// The settings' format now (the `schema` field); `parse` migrates older files.
/// 1: the tray clock is a widget. 2: the sound, network and battery widgets are the tray's icons
/// taken out onto the bar (`take_out_widgets`). 3: an app started from a folder leaves it open
/// (`folder_close_on_launch` was on by default for its first hours). 4: the Keep awake widget is its
/// tray icon taken out onto the bar (`awake_icon`). 5: the clock's panel starts with the time, the
/// date and the week too (`fuller_clock`), and the AI usage panel says what's left. 6: the sound
/// panel's header naming the output device goes. 7: `hide_mode` (`smart` / `auto` / `never`) from
/// the old auto-hide switch, and the Quick Settings icons' click "auto". 8: Z LAG Dock's Alt+Tab is
/// the default. 9: `shell_transparency` is File Explorer windows'
/// opacity (default 0.7) and no longer fades Z LAG Dock's own bar and panels. 10: the Start
/// button's default icon is the grid again (templates keep their own icons, not Z LAG Dock's logo).
pub const SCHEMA: u32 = 10;

impl Settings {
    /// Previews (nightly builds) are offered as updates, not only stable releases.
    pub fn nightly(&self) -> bool {
        self.updates != "stable"
    }

    /// Tray icon `name` ([`TRAY_ICONS`]) taken out onto the bar: its widget instance (None: it's in
    /// the tray, or can't leave it). One next to the tray (`Place::Tray`) isn't out: that's where
    /// the icon already is (`parse` puts it back, `back_in_tray`).
    /// How the bar hides (see `hide_mode`): "smart", "auto" or "never".
    pub fn hide_kind(&self) -> &str {
        match self.hide_mode.as_str() {
            "auto" | "never" => &self.hide_mode,
            _ => "smart",
        }
    }

    pub fn taken_out(&self, name: &str) -> Option<&WidgetInstance> {
        let kind = kind_of(name)?;
        self.widgets
            .iter()
            .find(|w| w.kind == kind && w.place != Place::Tray)
    }

    /// One bar from edge to edge, its apps in the middle and the tray at its far end, as Windows 11's.
    pub fn tray_far(&self) -> bool {
        self.spread && (!self.floating || self.full_width) && self.align != "left"
    }

    /// The Islands design is in use: every widget is a bubble of its own, whose panel grows out of
    /// it with a click. Only a floating bar has bubbles; each widget's `place` stays as it was (the
    /// dock's `laid_out` is how they show).
    pub fn islands(&self) -> bool {
        self.expand_widgets && self.floating && !self.full_width
    }

    /// Panels open only with a click, whatever each widget says.
    pub fn panels_on_click(&self) -> bool {
        self.widget_panels_on_click || self.islands()
    }
}

/// Take tray icon `name` out of the tray onto the bar (the icon's menu, Settings): a bubble of its
/// own beside the tray (before the tray's own bubble when the saved order has one, else right after
/// the main bar, where the dock puts a new bubble anyway). Nothing if it's out already or can't
/// leave the tray. Its options stay where they are (`traySystem`).
pub fn take_out(s: &mut Settings, name: &str) {
    let Some(kind) = kind_of(name) else { return };
    if s.taken_out(name).is_some() {
        return;
    }
    // One left next to the tray (`back_in_tray` takes it on load) only held a place: this replaces it.
    remove_widgets(s, kind);
    let at = s.bubble_order.iter().position(|k| k == "tray").or_else(|| {
        s.bubble_order
            .iter()
            .position(|k| k == "main")
            .map(|i| i + 1)
    });
    let id = add_widget(s, kind, Place::Bubble, json!({}));
    if let Some(i) = at {
        s.bubble_order.insert(i, format!("w:{id}"));
    }
}

/// Put tray icon `name` back in the tray: its widget instance goes, with its bubble. It held only
/// where it was on the bar: the icon's options stay in `traySystem.<name>`.
pub fn put_back(s: &mut Settings, name: &str) {
    if let Some(kind) = kind_of(name) {
        remove_widgets(s, kind);
    }
}

/// A new widget of type `kind` at `place`, with options `opts` (its type's defaults): its id.
/// In a bubble it gets a card of its own wherever the dock puts new ones.
pub fn add_widget(s: &mut Settings, kind: &str, place: Place, opts: Value) -> String {
    let id = new_id(s, kind);
    s.widgets.push(WidgetInstance {
        id: id.clone(),
        kind: kind.into(),
        place,
        group: None,
        opts,
    });
    id
}

/// Every widget of type `kind` goes, with the bubbles they leave empty.
pub fn remove_widgets(s: &mut Settings, kind: &str) {
    let gone: Vec<WidgetInstance> = s
        .widgets
        .iter()
        .filter(|w| w.kind == kind)
        .cloned()
        .collect();
    s.widgets.retain(|w| w.kind != kind);
    forget_cards(s, &gone);
}

/// An id no widget has (the type and the time, as Settings has always made them).
fn new_id(s: &Settings, kind: &str) -> String {
    let mut n = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    loop {
        let id = format!("{kind}-{n:x}");
        if !s.widgets.iter().any(|w| w.id == id) {
            return id;
        }
        n += 1;
    }
}

/// The clock next to the tray is a regular clock widget, embedded there.
fn tray_clock() -> WidgetInstance {
    let opts = json!({ "show": "both", "hours": "auto", "seconds": false, "dateStyle": "short", "tz2": "", "tz2Label": "" });
    WidgetInstance {
        id: "clock-tray".into(),
        kind: "clock".into(),
        place: Place::Tray,
        group: None,
        opts,
    }
}

/// The saved values over the defaults, key by key (a bad value keeps its default
/// instead of throwing the whole file away), plus its migrations. None / garbage: a fresh install.
pub fn parse(text: Option<&str>) -> Settings {
    let saved = text.and_then(|t| serde_json::from_str::<Value>(t).ok());
    let Some(Value::Object(mut saved)) = saved else {
        return Settings {
            widgets: vec![
                tray_clock(),
                WidgetInstance {
                    id: "media-default".into(),
                    kind: "media".into(),
                    place: Place::Bubble,
                    group: None,
                    opts: json!({ "idle": "hide" }),
                },
            ],
            ..Default::default()
        };
    };
    // Installed before the welcome existed: not shown it.
    saved.entry("onboarded").or_insert(Value::Bool(true));
    // Defaults a fresh install no longer has: a file from before keeps what it was running with.
    saved.entry("magnify").or_insert(Value::Bool(true));
    saved.entry("updates").or_insert("all".into());
    // Bad or unknown widgets are dropped one by one, not the whole list.
    let mut dropped = Vec::new();
    if let Some(Value::Array(ws)) = saved.get_mut("widgets") {
        ws.retain(
            |w| match serde_json::from_value::<WidgetInstance>(w.clone()) {
                Ok(w) if WIDGET_TYPES.contains(&w.kind.as_str()) => true,
                Ok(w) => {
                    dropped.push(w);
                    false
                }
                Err(_) => false,
            },
        );
    }
    let Ok(Value::Object(mut base)) = serde_json::to_value(Settings::default()) else {
        unreachable!()
    };
    for (k, v) in &saved {
        // Unknown and legacy keys (aiWidget) are ignored.
        let Some(old) = base.insert(k.clone(), v.clone()) else {
            base.remove(k);
            continue;
        };
        if serde_json::from_value::<Settings>(Value::Object(base.clone())).is_err() {
            base.insert(k.clone(), old);
        }
    }
    let mut s: Settings = serde_json::from_value(Value::Object(base)).unwrap_or_default();
    forget_cards(&mut s, &dropped);
    // The update channel is one of two: anything else (a retired one) was the previews.
    if s.updates != "stable" {
        s.updates = "all".into();
    }
    // The notification design templates (Settings → Notifications).
    if !matches!(
        s.notify_template.as_str(),
        "default" | "compact" | "windows11" | "windows10"
    ) {
        s.notify_template = "default".into();
    }
    if !matches!(
        s.banner_template.as_str(),
        "default" | "compact" | "windows10"
    ) {
        s.banner_template = "default".into();
    }
    s.shell_transparency = s.shell_transparency.clamp(0.0, 1.0);
    // 0.3.134 had a switch for the Windows 10 panel; it's a style now.
    if saved.get("notifyAttached") == Some(&Value::Bool(true)) {
        s.notify_style = "win10".into();
    }
    let schema = saved.get("schema").and_then(Value::as_f64).unwrap_or(0.0);
    // Before schema 1 the tray clock was fixed: it's now a widget the user can change or remove.
    if !(schema >= 1.0) {
        s.widgets.push(tray_clock());
    }
    if !(schema >= 2.0) {
        take_out_widgets(&mut s, &saved);
    }
    if !(schema >= 3.0) {
        s.folder_close_on_launch = false;
    }
    if !(schema >= 4.0) {
        awake_icon(&mut s);
    }
    if !(schema >= 5.0) {
        fuller_clock(&mut s);
        for w in s.widgets.iter_mut().filter(|w| w.kind == "ai") {
            if let Some(h) = w.opts.get_mut("hover").and_then(Value::as_object_mut) {
                h.remove("emphasis");
            }
        }
    }
    if !(schema >= 6.0) {
        // The sound panel's header naming the output device goes (its schema default is off
        // now): a driver name most users never asked to see.
        for w in s.widgets.iter_mut().filter(|w| w.kind == "sound") {
            if let Some(h) = w.opts.get_mut("hover").and_then(Value::as_object_mut) {
                h.remove("head");
            }
        }
        if let Some(icon) = s.tray_system.get_mut("volume") {
            if let Some(h) = icon.opts.get_mut("hover").and_then(Value::as_object_mut) {
                h.remove("head");
            }
        }
    }
    if !(schema >= 7.0) {
        // How the bar hides, from the old switch: off was "never"; on becomes "smart" (up and
        // on top until a maximized app covers the monitor), never the old tuck that hid by
        // itself. The tuck is the opt-in "auto" now; fresh installs default to "smart" too.
        s.hide_mode = if s.auto_hide {
            "smart".into()
        } else {
            "never".into()
        };
        // The Quick Settings icons' saved default click ("flyout") becomes "auto": stock Quick
        // Settings where this Windows takes it, our panel where it doesn't.
        for name in QS_ICONS {
            if let Some(icon) = s.tray_system.get_mut(name) {
                if icon.click == "flyout" {
                    icon.click = "auto".into();
                }
            }
        }
    }
    if !(schema >= 8.0) {
        // Alt+Tab is Z LAG Dock's by default now (it was Windows'). A file that never changed it
        // takes the new default.
        if saved.get("altTab").is_none_or(|v| v == &Value::Bool(false)) {
            s.alt_tab = true;
        }
    }
    if !(schema >= 10.0) {
        // Schema 8 and 9 defaulted the Start button to Z LAG Dock's logo, and templates set it.
        // It is the grid again; a saved logo goes back to it.
        if s.start_icon == "Z LAG Dock" {
            s.start_icon = "grid".into();
        }
    }
    if !(schema >= 9.0) {
        // The setting used to fade Z LAG Dock's own bar and panels (its default was solid, 1.0).
        // Now it is File Explorer windows' opacity: a file left at the old default takes the new
        // default, 70%.
        if saved
            .get("shellTransparency")
            .and_then(Value::as_f64)
            .is_none_or(|v| (v - 1.0).abs() < 1e-6)
        {
            s.shell_transparency = 0.7;
        }
    }
    back_in_tray(&mut s);
    one_per_icon(&mut s);
    s.schema = s.schema.max(SCHEMA);
    // Older settings had only a style name: start its glass from that preset.
    if saved.get("glass").is_none_or(Value::is_null) {
        s.glass = Glass::preset(&s.style);
    }
    s
}

/// Schema 5. A clock's panel that only shows the month, as it came, takes the new defaults: Settings
/// wrote the old ones down with any change to the clock.
fn fuller_clock(s: &mut Settings) {
    const OLD: [(&str, Value); 4] = [
        ("time", Value::Bool(false)),
        ("weekNumber", Value::Bool(false)),
        ("dayOfYear", Value::Bool(false)),
        ("progress", Value::Bool(false)),
    ];
    for w in s.widgets.iter_mut().filter(|w| w.kind == "clock") {
        let Some(h) = w.opts.get_mut("hover").and_then(Value::as_object_mut) else {
            continue;
        };
        let none = h
            .get("zones")
            .and_then(Value::as_array)
            .is_none_or(Vec::is_empty)
            && h.get("calendar") != Some(&Value::Bool(false));
        if none
            && h.get("dateLine").is_none_or(|v| v == "none")
            && OLD.iter().all(|(k, v)| h.get(*k).is_none_or(|x| x == v))
        {
            h.retain(|k, _| k != "dateLine" && OLD.iter().all(|(o, _)| o != k));
        }
    }
}

/// Schema 2. Before it the sound, network and battery widgets were apart from the tray's volume,
/// network and battery icons (which showed those widgets' panels with options of their own in
/// `traySystem.<icon>.pop`, the battery's look in `trayBattery` / `trayBatteryColor`): two
/// batteries on one bar. Now such a widget IS the tray icon taken out onto the bar ([`TRAY_ICONS`]):
/// - The first widget of each type stays where it is (place, card, order) as the icon taken out,
///   shown. What it looked like, its panel (on or off, and its parts) and its click become the
///   icon's: the user put it on the bar on purpose. Its own `opts` empty (they're the icon's now).
///   Any other of the same type goes, with its bubble (`one_per_icon`).
/// - With none, the icon stays in the tray and keeps its panel (`pop.hover`); the rest of `pop` was
///   only that widget's defaults (Settings filled them in), not the icon's look, and goes. The
///   battery's look comes from `trayBattery` / `trayBatteryColor`.
fn take_out_widgets(s: &mut Settings, saved: &Map<String, Value>) {
    for &(name, kind) in TRAY_ICONS.iter().filter(|(n, _)| SCHEMA2_ICONS.contains(n)) {
        let icon = s.tray_system.entry(name.to_string()).or_default();
        let old = std::mem::take(&mut icon.opts);
        icon.opts = match s.widgets.iter_mut().find(|w| w.kind == kind) {
            Some(w) => {
                let o = std::mem::replace(&mut w.opts, json!({}));
                icon.show = true;
                icon.click = widget_click(kind, o.get("click").and_then(Value::as_str)).into();
                // Every widget's panel is on unless `pop` says otherwise (widgets/mod.rs `Entry::pop`).
                let panel = o.get("pop").and_then(Value::as_bool) != Some(false);
                icon.hover = (if panel { "panel" } else { "none" }).into();
                widget_opts(kind, &o)
            }
            None => tray_opts(name, &old, saved),
        };
    }
}

/// Schema 4. The Keep awake widget and the cup its state brought to the tray were two of the same
/// thing. Now the widget is that icon taken out (as schema 2 did for the others), with what it
/// showed and did; one next to the tray goes back into it (`back_in_tray`), always in sight.
fn awake_icon(s: &mut Settings) {
    let Some(w) = s.widgets.iter_mut().find(|w| w.kind == "awake") else {
        return;
    };
    let mut o = std::mem::replace(&mut w.opts, json!({}));
    let is = |k: &str, v: Value| o.get(k) == Some(&v);
    let click = if is("popClick", json!(true)) {
        "panel"
    } else if is("click", json!("none")) {
        "none"
    } else {
        "flyout"
    };
    let hover = if is("pop", json!(false)) {
        "none"
    } else {
        "panel"
    };
    if let Some(o) = o.as_object_mut() {
        o.retain(|k, _| matches!(k.as_str(), "time" | "click" | "hover"));
    }
    s.tray_system.insert(
        "awake".into(),
        SysIcon {
            always: true,
            click: click.into(),
            hover: hover.into(),
            opts: o,
            ..Default::default()
        },
    );
}

/// A widget's click as its tray icon's (`SysIcon::click`); the widget's default when it saved none.
fn widget_click(kind: &str, click: Option<&str>) -> &'static str {
    match (kind, click) {
        // The sound widget's "settings" opened the volume mixer.
        ("sound", Some("settings")) => "mixer",
        ("sound", Some("none")) => "none",
        ("sound", _) => "mute",
        // The battery's opened Windows' battery page; the network's, its network page.
        ("battery", Some("settings")) => "battery",
        ("battery", Some("mode")) => "mode",
        ("network", Some("networks")) => "networks",
        ("network", Some("settings")) => "settings",
        (_, Some("none")) => "none",
        _ => "flyout",
    }
}

/// A sound / network / battery widget's options as its tray icon's (apps/dock/src/widgets/options/<type>.json
/// now). The widget's defaults apply to what it didn't save. Dropped, as nothing on the icon does it:
/// the sound card's mic button, slider, device name and speaker style, the network's live speed
/// beside it (it shows the name instead).
fn widget_opts(kind: &str, o: &Value) -> Value {
    let text = |k: &str| o.get(k).and_then(Value::as_str);
    let mut m = Map::new();
    let keep = |m: &mut Map<String, Value>, k: &str| {
        if let Some(v) = o.get(k) {
            m.insert(k.into(), v.clone());
        }
    };
    keep(&mut m, "hover");
    match kind {
        "sound" => {
            let value = o.get("showValue").and_then(Value::as_bool).unwrap_or(true);
            let t = if value { "value" } else { "none" };
            m.insert("text".into(), json!(t));
            keep(&mut m, "wheel");
            keep(&mut m, "wheelStep");
        }
        "network" => {
            let t = if text("text") == Some("none") {
                "none"
            } else {
                "name"
            };
            m.insert("text".into(), json!(t));
        }
        "battery" => {
            let t = match text("text") {
                Some("time") => "time",
                Some("none") => "none",
                _ => "beside",
            };
            m.insert("text".into(), json!(t));
            let c = if text("colors") == Some("mono") {
                "mono"
            } else {
                "auto"
            };
            m.insert("colors".into(), json!(c));
            keep(&mut m, "warn");
            keep(&mut m, "crit");
        }
        _ => {}
    }
    Value::Object(m)
}

/// A tray icon's own options before schema 2: its panel, and the battery's look from the old keys.
fn tray_opts(name: &str, old: &Value, saved: &Map<String, Value>) -> Value {
    let mut m = Map::new();
    if let Some(h) = old.get("hover") {
        m.insert("hover".into(), h.clone());
    }
    if name == "power" {
        let key = |k: &str| saved.get(k).and_then(Value::as_str);
        if let Some(t @ ("inside" | "beside")) = key("trayBattery") {
            m.insert("text".into(), json!(t));
        }
        if let Some(c @ ("level" | "mono")) = key("trayBatteryColor") {
            m.insert("colors".into(), json!(c));
        }
    }
    Value::Object(m)
}

/// A tray icon's widget next to the tray (`Place::Tray`: Settings' welcome added the battery
/// there, a widget there before schema 2 stayed) is the icon in the tray: the instance goes, as
/// `put_back` does. It held only its place; its options are the icon's (`traySystem.<name>`).
fn back_in_tray(s: &mut Settings) {
    let gone: Vec<WidgetInstance> = s
        .widgets
        .iter()
        .filter(|w| w.place == Place::Tray && icon_of(&w.kind).is_some())
        .cloned()
        .collect();
    s.widgets
        .retain(|w| !(w.place == Place::Tray && icon_of(&w.kind).is_some()));
    forget_cards(s, &gone);
}

/// One widget per tray icon at most (it is the icon on the bar): the first stays, the rest go with
/// their bubbles. Settings' gallery doesn't offer them; a file from elsewhere might have more.
fn one_per_icon(s: &mut Settings) {
    let mut seen: Vec<&str> = Vec::new();
    let mut gone = Vec::new();
    s.widgets.retain(|w| match icon_of(&w.kind) {
        Some(n) if seen.contains(&n) => {
            gone.push(w.clone());
            false
        }
        Some(n) => {
            seen.push(n);
            true
        }
        None => true,
    });
    forget_cards(s, &gone);
}

/// The bubbles of dropped widgets leave the saved order: their own card ("w:<id>"), and their
/// group's ("g:<group>") when no widget is left in it.
fn forget_cards(s: &mut Settings, dropped: &[WidgetInstance]) {
    for w in dropped {
        let group = w
            .group
            .as_deref()
            .filter(|g| !g.is_empty() && !s.widgets.iter().any(|x| x.group.as_deref() == Some(*g)));
        s.bubble_order.retain(|k| {
            *k != format!("w:{}", w.id) && group.is_none_or(|g| *k != format!("g:{g}"))
        });
    }
}

static DIR: OnceLock<PathBuf> = OnceLock::new();

/// Use this folder instead of %APPDATA%\ZLagDock (the dock's --config-dir, for trying widgets with
/// a fixture). Once, before anything reads settings.
pub fn set_dir(p: PathBuf) {
    _ = DIR.set(p);
}

/// %APPDATA%\ZLagDock, or the folder given to `set_dir`. In the tests, a folder of theirs: one that
/// edits Start's blocks left them saved over the developer's own.
pub fn dir() -> PathBuf {
    match DIR.get() {
        Some(d) => d.clone(),
        None if cfg!(any(test, feature = "tests")) => {
            std::env::temp_dir().join(format!("Z LAG Dock-tests-{}", std::process::id()))
        }
        None => PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default()).join("ZLagDock"),
    }
}

pub fn path() -> PathBuf {
    dir().join("settings.json")
}

static CURRENT: RwLock<Option<Arc<Settings>>> = RwLock::new(None);

/// settings.json as it is on disk now (no cache; see `get`).
pub fn load() -> Settings {
    parse(read_saved(&path()).ok().flatten().as_deref())
}

/// Why one of our files couldn't be read.
#[derive(Debug)]
enum Unread {
    /// Windows doesn't let us for now (another program has it): what's in it is still good.
    Busy(io::Error),
    /// It isn't one of our files any more: cut short, or not JSON.
    Garbage,
}

/// One of our JSON files, whole. Ok(None): there's none (a first run). A read that fails (an
/// antivirus scanning it, a writer's rename under way) or finds half a file is tried again for a
/// moment, then Err: never taken for "none", which means the defaults (Windows' Start instead of
/// Z LAG Dock's, until the next change) and that the next save writes them over the user's.
fn read_whole(p: &Path) -> Result<Option<String>, Unread> {
    let mut why = Unread::Garbage;
    for i in 0..10 {
        if i > 0 {
            thread::sleep(Duration::from_millis(50));
        }
        why = match fs::read_to_string(p) {
            Ok(t) if serde_json::from_str::<Value>(&t).is_ok_and(|v| v.is_object()) => {
                return Ok(Some(t));
            }
            Ok(_) => Unread::Garbage,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) if e.kind() == io::ErrorKind::InvalidData => Unread::Garbage, // not UTF-8
            Err(e) => Unread::Busy(e),
        };
    }
    Err(why)
}

/// `read_whole` to start from: a broken file counts as none, once it's kept aside ([`keep_bad`]).
/// Err: it's there but can't be read now. Nothing may be written over it.
fn read_saved(p: &Path) -> io::Result<Option<String>> {
    match read_whole(p) {
        Ok(t) => Ok(t),
        Err(Unread::Garbage) => keep_bad(p).map(|()| None),
        Err(Unread::Busy(e)) => Err(e),
    }
}

/// A copy of a file we can't make sense of (all of it, or a key), as `<name>.bad`, before ours goes over it.
fn keep_bad(p: &Path) -> io::Result<()> {
    fs::copy(p, p.with_extension("json.bad")).map(|_| ())
}

/// settings.json was there but couldn't be read when `get` first asked: what we have is the
/// defaults, not the user's. `update` reads it again before it writes anything.
static UNREAD: AtomicBool = AtomicBool::new(false);

/// The current settings (read from disk on the first call). Cheap: clone of an Arc.
pub fn get() -> Arc<Settings> {
    if let Some(s) = CURRENT.read().unwrap_or_else(|e| e.into_inner()).clone() {
        return s;
    }
    let text = read_saved(&path());
    UNREAD.store(text.is_err(), Ordering::Release);
    let s = Arc::new(parse(text.ok().flatten().as_deref()));
    CURRENT
        .write()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert(s)
        .clone()
}

/// Follow settings.json: on every real change, update `get()` and emit `Event::Settings`.
/// One thread, asleep in the kernel until something in %APPDATA%\ZLagDock is written. Once.
pub fn watch() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        thread::spawn(|| unsafe {
            _ = fs::create_dir_all(dir());
            let mut last = read_whole(&path()).ok().flatten();
            let mut account = switched();
            let mut last_emit: Option<std::time::Instant> = None;
            get();
            let flags = FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_LAST_WRITE;
            let Ok(h) =
                FindFirstChangeNotificationW(&HSTRING::from(dir().as_os_str()), false, flags)
            else {
                return;
            };
            while WaitForSingleObject(h, INFINITE) == WAIT_OBJECT_0 {
                // Writers may touch it in steps (truncate, write): let them finish.
                thread::sleep(Duration::from_millis(40));
                if FindNextChangeNotification(h).is_err() {
                    return;
                }
                if switched() != account {
                    account = switched();
                    emit(Event::Account);
                }
                // Also wakes for state.json and temp files: only settings.json's bytes matter.
                // Unreadable for now: keep what we have (the next change reads it again).
                let Ok(now) = read_whole(&path()) else {
                    continue;
                };
                if now == last {
                    continue;
                }
                let s = Arc::new(parse(now.as_deref()));
                last = now;
                UNREAD.store(false, Ordering::Release);
                if *s != *get() {
                    // At most ~10 applies a second: a slider drag writes per tick, and a full
                    // apply on the UI thread per tick reads as a hang.
                    if let Some(t) = last_emit {
                        if let Some(left) =
                            std::time::Duration::from_millis(100).checked_sub(t.elapsed())
                        {
                            thread::sleep(left);
                        }
                    }
                    *CURRENT.write().unwrap_or_else(|e| e.into_inner()) = Some(s.clone());
                    emit(Event::Settings(s));
                    last_emit = Some(std::time::Instant::now());
                }
            }
        });
    });
}

/// A pinned app.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Pin {
    /// `shell:AppsFolder\<AUMID>` or the exe path (apps::Win::app).
    pub app: String,
    pub name: String,
}

/// What the dock itself remembers, in state.json.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct DockState {
    pub pins: Vec<Pin>,
    /// Order of dock icons (pinned + running app keys), shared by all docks...
    pub layout: Vec<String>,
    /// ...except with `per_monitor`: then per secondary dock, by monitor key.
    pub layouts: BTreeMap<String, Vec<String>>,
    /// Tray icons dragged onto the bar, by stable id (tray::RawItem::id), in order.
    pub tray_pins: Vec<String>,
    /// Order of the hidden-icons panel.
    pub tray_order: Vec<String>,
    /// Slot of the tray chevron; -1 = after the pinned icons.
    pub chevron_at: i32,
    /// Z LAG Dock's Start menu pins, by app key (shell::startdata).
    pub start_pins: Vec<String>,
    /// The Windows 8.1 Start screen's tile sizes, by pin key: "small" | "wide" | "large" ("medium",
    /// the default, isn't stored). `start_pins` stays the list and its order; a file without this
    /// field (every one from before it) loads empty: every pin medium, as ever.
    pub start_tile_sizes: BTreeMap<String, String>,
    /// Apps whose Windows banners Z LAG Dock turned off (`notifyBanners: "Z LAG Dock"`): given back when
    /// it stops (notifications::show_banners).
    pub banners_off: Vec<String>,
    /// Z LAG Dock set the notification sound (`notifySound`); what it was before (None: unset).
    pub sound_taken: bool,
    pub sound_was: Option<String>,
    /// Windows' own Start pins when Z LAG Dock last looked (startdata::import_windows_pins): what is
    /// new in them was pinned since. None: never looked.
    pub win_start_pins: Option<Vec<String>>,
    /// Widget panels taken off the bar to float on the desktop, by widget id: where they are and
    /// whether they stay above the windows. A panel put back on the bar leaves this map.
    pub widget_floats: BTreeMap<String, WidgetFloat>,
    /// Media widgets (ids) whose panel shows the lyrics instead of the cover and waves.
    pub lyrics_view: Vec<String>,
}

/// A widget panel floating on the desktop (`DockState::widget_floats`).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct WidgetFloat {
    /// Its bottom-left corner, physical px in virtual-screen coords: the panel grows upward from
    /// it, as it does over the bar, so its buttons stay under the pointer.
    pub x: i32,
    pub y: i32,
    /// Above the other windows (the pin on), else in their order.
    pub pinned: bool,
}

impl Default for WidgetFloat {
    fn default() -> Self {
        WidgetFloat {
            x: 0,
            y: 0,
            pinned: true,
        }
    }
}

impl Default for DockState {
    fn default() -> Self {
        DockState {
            pins: Vec::new(),
            layout: Vec::new(),
            layouts: BTreeMap::new(),
            tray_pins: Vec::new(),
            tray_order: Vec::new(),
            chevron_at: -1,
            start_pins: Vec::new(),
            start_tile_sizes: BTreeMap::new(),
            banners_off: Vec::new(),
            sound_taken: false,
            sound_was: None,
            win_start_pins: None,
            widget_floats: BTreeMap::new(),
            lyrics_view: Vec::new(),
        }
    }
}

fn state_path() -> PathBuf {
    dir().join("state.json")
}

/// Held while state.json is read, changed and written: several threads do.
static STATE: Mutex<()> = Mutex::new(());

/// state.json was there but couldn't be read by [`load_state`]: whoever asked keeps an empty state
/// (no pins...) for the session, and must not write it over the user's.
static STATE_UNREAD: AtomicBool = AtomicBool::new(false);

fn lock_state() -> MutexGuard<'static, ()> {
    STATE.lock().unwrap_or_else(|e| e.into_inner()) // guards the file, no data of its own
}

/// state.json as it is now, to read. To change it: [`update_state`].
pub fn load_state() -> DockState {
    let _one = lock_state();
    match read_state(&state_path()) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("state.json: {e}");
            STATE_UNREAD.store(true, Ordering::Release);
            DockState::default()
        }
    }
}

fn read_state(p: &Path) -> io::Result<DockState> {
    let Some(text) = read_saved(p)? else {
        return Ok(DockState::default());
    };
    let (s, whole) = parse_state(&text);
    if !whole {
        keep_bad(p)?;
    }
    Ok(s.canonical())
}

/// The saved state, and whether all of it was understood: a bad value keeps its default, as in
/// [`parse`], instead of taking the pins and everything else with it.
fn parse_state(text: &str) -> (DockState, bool) {
    if let Ok(s) = serde_json::from_str(text) {
        return (s, true);
    }
    let Ok(Value::Object(saved)) = serde_json::from_str(text) else {
        return (DockState::default(), false);
    };
    let mut good = Map::new();
    for (k, v) in saved {
        let one = Map::from_iter([(k.clone(), v.clone())]);
        if serde_json::from_value::<DockState>(Value::Object(one)).is_ok() {
            good.insert(k, v);
        }
    }
    (
        serde_json::from_value(Value::Object(good)).unwrap_or_default(),
        false,
    )
}

/// Change state.json: read it, `f`, write it, one caller at a time, so each part of the dock can
/// keep its own fields there. Nothing is written when it can't be read (now, or by whoever loaded
/// it before) nor when `f` changes nothing. `f` mustn't come back here.
pub fn update_state(f: impl FnOnce(&mut DockState)) -> io::Result<()> {
    let _one = lock_state();
    if STATE_UNREAD.load(Ordering::Acquire) {
        return Err(io::Error::other(
            "it couldn't be read before: left as it is until Z LAG Dock restarts",
        ));
    }
    change_state(&state_path(), f)
}

fn change_state(p: &Path, f: impl FnOnce(&mut DockState)) -> io::Result<()> {
    let was = read_state(p)?;
    let mut s = was.clone();
    f(&mut s);
    if s == was {
        Ok(())
    } else {
        write_atomic(p, &s)
    }
}

impl DockState {
    /// App keys and tray icon ids as they're made now (`apps::canonical_app`): a packaged app
    /// saved by its versioned path becomes its AUMID; the duplicates that leaves are dropped.
    fn canonical(mut self) -> DockState {
        use crate::shell::apps::canonical_app;
        // "<exe>:<uid>" (a GUID id has no ':'; "shell:AppsFolder\..." is already canonical).
        let icon = |id: &str| match id.rsplit_once(':') {
            Some((exe, uid)) if uid.parse::<u32>().is_ok() => {
                format!("{}:{uid}", canonical_app(exe))
            }
            _ => id.to_string(),
        };
        let mut pins: Vec<Pin> = Vec::with_capacity(self.pins.len());
        for p in std::mem::take(&mut self.pins) {
            let app = canonical_app(&p.app);
            if !pins.iter().any(|x| x.app.eq_ignore_ascii_case(&app)) {
                pins.push(Pin { app, ..p });
            }
        }
        self.pins = pins;
        self.layout = dedup(std::mem::take(&mut self.layout), canonical_app);
        for v in self.layouts.values_mut() {
            *v = dedup(std::mem::take(v), canonical_app);
        }
        self.start_pins = dedup(std::mem::take(&mut self.start_pins), canonical_app);
        self.start_tile_sizes = std::mem::take(&mut self.start_tile_sizes)
            .into_iter()
            .map(|(k, v)| (canonical_app(&k), v))
            .collect();
        self.tray_pins = dedup(std::mem::take(&mut self.tray_pins), icon);
        self.tray_order = dedup(std::mem::take(&mut self.tray_order), icon);
        self
    }
}

/// Each key through `f`, the first of equal ones (ignoring case) kept.
fn dedup(v: Vec<String>, f: impl Fn(&str) -> String) -> Vec<String> {
    let mut out: Vec<String> = Vec::with_capacity(v.len());
    for x in v {
        let x = f(&x);
        if !out.iter().any(|o| o.eq_ignore_ascii_case(&x)) {
            out.push(x);
        }
    }
    out
}

/// Write `p` atomically (temp file + rename), so a reader (the other process, its watcher) never
/// sees half a file. The temp file is this process' own: the dock and Settings may write at once.
fn write_atomic<T: Serialize>(p: &Path, v: &T) -> io::Result<()> {
    if let Some(d) = p.parent() {
        fs::create_dir_all(d)?;
    }
    let tmp = p.with_extension(format!("{}.tmp", std::process::id()));
    fs::write(&tmp, serde_json::to_vec_pretty(v)?)?;
    fs::rename(&tmp, p).inspect_err(|_| _ = fs::remove_file(&tmp))
}

/// Replace all of it (an import, with the dock stopped). A change to it: [`update_state`].
pub fn save_state(s: &DockState) -> io::Result<()> {
    let _one = lock_state();
    write_atomic(&state_path(), s)
}

/// The dock's quick toggles (its context menu): change, write and apply at once, without
/// waiting for the watcher (which then finds nothing new). The Settings app rereads the file when
/// its window gets the focus back.
pub fn update(f: impl FnOnce(&mut Settings)) -> io::Result<()> {
    let mut s = (*get()).clone();
    if UNREAD.load(Ordering::Acquire) {
        // `s` is the defaults: the user's now, if they can be read, and this change isn't made (it
        // may replace all of them: Settings' `flush`).
        let s = Arc::new(parse(read_saved(&path())?.as_deref()));
        UNREAD.store(false, Ordering::Release);
        *CURRENT.write().unwrap_or_else(|e| e.into_inner()) = Some(s.clone());
        emit(Event::Settings(s));
        return Err(io::Error::other(
            "it couldn't be read before: read again, nothing changed",
        ));
    }
    f(&mut s);
    save(&s)?;
    let s = Arc::new(s);
    *CURRENT.write().unwrap_or_else(|e| e.into_inner()) = Some(s.clone());
    emit(Event::Settings(s));
    Ok(())
}

/// For the Settings process (and `update`).
pub fn save(s: &Settings) -> io::Result<()> {
    write_atomic(&path(), s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_keys_dedup() {
        assert_eq!(
            dedup(vec!["A".into(), "b".into(), "a".into()], |s| s.to_string()),
            ["A", "b"]
        );
        let s = DockState {
            tray_pins: vec![
                r"C:\x\app.exe:3".into(),
                "7820AE73-23E3-4229-82C1-E41CB67D5B9C".into(),
            ],
            ..Default::default()
        }
        .canonical();
        assert_eq!(
            s.tray_pins,
            [r"C:\x\app.exe:3", "7820AE73-23E3-4229-82C1-E41CB67D5B9C"]
        );
    }
    /// A folder of its own for a test's state.json.
    fn state_file(name: &str) -> PathBuf {
        let d =
            std::env::temp_dir().join(format!("Z LAG Dock-state-{name}-{}", std::process::id()));
        _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d.join("state.json")
    }
    #[test]
    fn one_bad_value_does_not_take_the_pins() {
        let p = state_file("bad-value");
        let text =
            r#"{"pins":[{"app":"a.exe","name":"A"}],"chevronAt":"two","startPins":["b.exe"]}"#;
        fs::write(&p, text).unwrap();
        change_state(&p, |s| s.tray_pins.push("t".into())).unwrap();
        let s = read_state(&p).unwrap();
        assert_eq!(
            (
                s.pins.len(),
                s.start_pins.len(),
                s.chevron_at,
                s.tray_pins.len()
            ),
            (1, 1, -1, 1)
        );
        assert_eq!(
            fs::read_to_string(p.with_extension("json.bad")).unwrap(),
            text
        ); // as it was
        _ = fs::remove_dir_all(p.parent().unwrap());
    }
    #[test]
    fn a_broken_state_is_kept_aside_and_a_busy_one_left_alone() {
        use std::os::windows::fs::OpenOptionsExt;
        let p = state_file("broken");
        fs::write(&p, r#"{"pins":[{"app":"#).unwrap();
        change_state(&p, |s| s.chevron_at = 3).unwrap();
        assert_eq!(read_state(&p).unwrap().chevron_at, 3);
        assert_eq!(
            fs::read_to_string(p.with_extension("json.bad")).unwrap(),
            r#"{"pins":[{"app":"#
        );
        // Another program has it open for itself alone: no defaults over it.
        let theirs = fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&p)
            .unwrap();
        assert!(change_state(&p, |s| s.chevron_at = 9).is_err());
        drop(theirs);
        assert_eq!(read_state(&p).unwrap().chevron_at, 3);
        _ = fs::remove_dir_all(p.parent().unwrap());
    }
    #[test]
    fn an_unchanged_state_is_not_written() {
        let p = state_file("same");
        change_state(&p, |_| {}).unwrap();
        assert!(!p.exists());
        _ = fs::remove_dir_all(p.parent().unwrap());
    }
    #[test]
    fn start_tile_sizes_migrate_to_nothing() {
        // A state.json from before the Windows 8.1 Start screen: the pins stay, no sizes.
        let old: DockState =
            serde_json::from_str(r#"{"startPins":["a.exe","b.exe"],"chevronAt":2}"#).unwrap();
        assert_eq!(
            (
                old.start_pins.len(),
                old.start_tile_sizes.len(),
                old.chevron_at
            ),
            (2, 0, 2)
        );
        // With sizes: they round-trip under their camelCase name.
        let s: DockState =
            serde_json::from_str(r#"{"startPins":["a.exe"],"startTileSizes":{"a.exe":"wide"}}"#)
                .unwrap();
        assert_eq!(
            s.start_tile_sizes.get("a.exe").map(String::as_str),
            Some("wide")
        );
        let j = serde_json::to_value(&s).unwrap();
        assert_eq!(j["startTileSizes"]["a.exe"], "wide");
        assert_eq!(DockState::default().start_tile_sizes.len(), 0);
    }
    #[test]
    fn old_glass_knobs_are_ignored() {
        let s = parse(Some(
            r##"{"glass":{"tint":"#102030","blur":2,"refract":26,"aberration":4,"bevel":18}}"##,
        ));
        assert_eq!((s.glass.tint.as_str(), s.glass.blur), ("#102030", 2.0));
        assert!(
            serde_json::to_value(&s.glass)
                .unwrap()
                .get("refract")
                .is_none()
        );
    }
    #[test]
    fn update_channel_is_one_of_two() {
        let ch = |t: &str| parse(Some(t)).updates;
        assert_eq!(
            [
                ch("{}"),
                ch(r#"{"updates":"stable"}"#),
                ch(r#"{"updates":"none"}"#),
                ch(r#"{"updates":"beta"}"#)
            ],
            ["all", "stable", "all", "all"]
        );
        assert!(parse(Some("{}")).nightly() && !parse(Some(r#"{"updates":"stable"}"#)).nightly());
        // Loaded again, the same.
        let s = parse(Some(r#"{"updates":"none"}"#));
        assert_eq!(
            parse(Some(&serde_json::to_string(&s).unwrap())).updates,
            "all"
        );
        // A fresh install gets the stable ones, without the magnifier; an older file keeps its own.
        assert!(!parse(None).nightly() && !parse(None).magnify && parse(Some("{}")).magnify);
        assert!(!parse(Some(r#"{"magnify":false}"#)).magnify);
    }
    #[test]
    fn loads_like_settings_ts() {
        let fresh = parse(None);
        assert_eq!(
            fresh.widgets,
            vec![
                tray_clock(),
                WidgetInstance {
                    id: "media-default".into(),
                    kind: "media".into(),
                    place: Place::Bubble,
                    group: None,
                    opts: json!({ "idle": "hide" })
                }
            ]
        );
        assert_eq!(
            (fresh.icon_size, fresh.radius, fresh.magnify_scale),
            (28.0, 22.0, 1.6)
        );
        // The "Dock" design's layout (presets.rs), without its magnifier: centred, floating, nothing split off.
        assert!(
            fresh.floating
                && !fresh.full_width
                && !fresh.spread
                && !fresh.split_start
                && !fresh.split_tray
        );
        assert!(
            !fresh.magnify
                && fresh.start_separator
                && fresh.start_icon == "grid"
                && fresh.start_menu == "grid"
        );
        // Alt+Tab is Z LAG Dock's from a fresh install; an older file that had it off takes it on.
        assert!(
            fresh.alt_tab
                && parse(Some(r#"{"schema":7,"altTab":false,"startIcon":"grid"}"#)).alt_tab
        );
        assert!(
            parse(Some(r#"{"schema":7,"startIcon":"grid"}"#)).start_icon == "grid"
        );
        assert!(
            parse(Some(r#"{"schema":8,"altTab":false,"startIcon":"grid"}"#)).start_icon == "grid"
        );
        assert!(
            parse(Some(r#"{"schema":9,"startIcon":"Z LAG Dock"}"#)).start_icon == "grid"
        );
        assert!(
            parse(Some(r#"{"schema":10,"startIcon":"Z LAG Dock"}"#)).start_icon == "Z LAG Dock"
        );
        assert!(!parse(Some(r#"{"schema":8,"altTab":false}"#)).alt_tab);
        assert_eq!(
            (fresh.monitors.as_str(), fresh.align.as_str()),
            ("all", "center")
        );
        assert_eq!(parse(Some(r#"{"schema":1,"align":"left"}"#)).align, "left");
        // The welcome: a fresh install only, not one from before it.
        assert!(
            !fresh.onboarded
                && parse(Some("{}")).onboarded
                && !parse(Some(r#"{"onboarded":false}"#)).onboarded
        );
        assert!(
            fresh.floating
                && parse(Some(r#"{"schema":1}"#)).floating
                && !parse(Some(r#"{"schema":1,"floating":false}"#)).floating
        );
        // A corrupt file (half written, not an object) is a fresh install, never a panic.
        for bad in [r#"{"iconSize": 4"#, "[1,2]", "null", "", "\u{feff}garbage"] {
            assert_eq!(parse(Some(bad)), fresh);
        }
        // Pre-schema file: gets the tray clock; no glass: the style's preset.
        let old = parse(Some(r#"{"style":"midnight","iconSize":48}"#));
        assert_eq!(
            (old.icon_size, old.schema, old.widgets.len()),
            (48.0, SCHEMA, 1)
        );
        assert_eq!(old.glass, Glass::preset("midnight"));
        // A bad value keeps its default, the rest still loads; unknown widget types are dropped.
        let s = parse(Some(
            r##"{"schema":1,"iconSize":"big","radius":10,"position":"top","aiWidget":true,
                "glass":{"tint":"#000000"},
                "widgets":[{"id":"a","type":"clock","place":"bubble","opts":{}},{"id":"b","type":"nope","place":"dock"},{"id":"c"}]}"##,
        ));
        assert_eq!(
            (s.icon_size, s.radius, s.position),
            (28.0, 10.0, Position::Top)
        );
        assert_eq!(s.glass.tint, "#000000");
        assert_eq!(s.glass.tint_alpha, 0.04); // missing glass fields: defaults
        assert_eq!(
            s.widgets.iter().map(|w| w.id.as_str()).collect::<Vec<_>>(),
            ["a"]
        );
        // A retired type (the quick toggles widget) goes, and its bubbles with it; a group someone
        // else is still in stays.
        let r = parse(Some(
            r#"{"schema":1,"bubbleOrder":["main","w:t1","g:g1","g:g2"],
                "widgets":[{"id":"t1","type":"toggles","place":"bubble"},{"id":"t2","type":"toggles","place":"bubble","group":"g1"},
                           {"id":"t3","type":"toggles","place":"bubble","group":"g2"},{"id":"c","type":"clock","place":"bubble","group":"g2"}]}"#,
        ));
        assert_eq!(
            (r.widgets.len(), r.bubble_order.join(" ")),
            (1, "main g:g2".into())
        );
        // Round trip keeps the stored JSON names.
        let j = serde_json::to_value(&s).unwrap();
        assert!(
            j.get("iconSize").is_some()
                && j.get("magnifyScale").is_some()
                && j["widgets"][0]["type"] == "clock"
        );
        assert_eq!(parse(Some(&j.to_string())), s);
    }

    #[test]
    fn before_start_survives_settings_round_trip() {
        let s = parse(Some(
            r#"{"schema":2,"widgets":[{"id":"a","type":"clock","place":"beforeStart"},{"id":"b","type":"media","place":"dock"}]}"#,
        ));
        assert_eq!(
            s.widgets.iter().map(|w| w.place).collect::<Vec<_>>(),
            [Place::BeforeStart, Place::Dock]
        );
        let saved = serde_json::to_value(&s).unwrap();
        assert_eq!(saved["widgets"][0]["place"], "beforeStart");
        assert_eq!(parse(Some(&saved.to_string())), s);
    }

    #[test]
    fn a_plain_clock_panel_gets_the_new_one() {
        let hover = |schema: u32, h: Value| {
            let s = json!({ "schema": schema, "widgets": [{ "id": "a", "type": "clock", "place": "bubble", "opts": { "hover": h } }] });
            parse(Some(&s.to_string())).widgets[0].opts["hover"].clone()
        };
        let old = json!({ "calendar": true, "dateLine": "none", "time": false, "weekNumber": false, "dayOfYear": false, "progress": false, "zones": [], "scale": 1.2 });
        assert_eq!(
            hover(4, old.clone()),
            json!({ "calendar": true, "zones": [], "scale": 1.2 })
        );
        // Once: turned off later, they stay off.
        assert_eq!(hover(5, old.clone()), old);
        // One the user had set up stays as it was.
        let own =
            json!({ "calendar": true, "dateLine": "none", "time": true, "weekNumber": false });
        assert_eq!(hover(4, own.clone()), own);
    }

    /// Schema 2: the sound / network / battery widgets become the tray's icons taken out onto the bar.
    #[test]
    fn widgets_become_tray_icons() {
        let s = parse(Some(
            r#"{"schema":1,"trayBattery":"inside","trayBatteryColor":"level","bubbleOrder":["main","g:g1","w:s2","w:n1"],
                "traySystem":{"power":{"show":false,"click":"flyout","command":"","hover":"tip","pop":{"text":"pct","hover":{"top":true}}},
                              "network":{"show":true,"click":"networks","command":"","hover":"panel","pop":{"text":"name","click":"flyout","hover":{"ip":false}}}},
                "widgets":[{"id":"c","type":"clock","place":"bubble","group":"g1","opts":{}},
                           {"id":"b","type":"battery","place":"bubble","group":"g1","opts":{"text":"time","colors":"mono","click":"mode","warn":40,"hover":{"mode":false}}},
                           {"id":"s1","type":"sound","place":"tray","opts":{"showValue":false,"showSlider":true,"click":"settings","pop":false,"wheelStep":5}},
                           {"id":"s2","type":"sound","place":"bubble","opts":{}}]}"#,
        ));
        assert_eq!(s.schema, SCHEMA);
        // The battery widget is the battery icon now: where it was (in the clock's card), shown,
        // with its look, panel and click; its own options empty.
        let b = s.taken_out("power").unwrap();
        assert_eq!(
            (b.id.as_str(), b.place, b.group.as_deref(), &b.opts),
            ("b", Place::Bubble, Some("g1"), &json!({}))
        );
        let p = &s.tray_system["power"];
        assert!(p.show && p.click == "mode" && p.hover == "panel");
        assert_eq!(
            p.opts,
            json!({ "text": "time", "colors": "mono", "warn": 40, "hover": { "mode": false } })
        );
        // The first sound widget gives the icon its look (its panel off: nothing on hover; its
        // "settings" click was the mixer); it was next to the tray, where the icon is: it goes
        // (`back_in_tray`), and the second, in a bubble, is the icon out on the bar.
        assert_eq!(
            s.widgets.iter().map(|w| w.id.as_str()).collect::<Vec<_>>(),
            ["c", "b", "s2"]
        );
        assert_eq!(s.bubble_order.join(" "), "main g:g1 w:s2 w:n1");
        assert_eq!(s.taken_out("volume").map(|w| w.id.as_str()), Some("s2"));
        let v = &s.tray_system["volume"];
        assert!(v.hover == "none" && v.click == "mixer");
        assert_eq!(v.opts, json!({ "text": "none", "wheelStep": 5 }));
        // No network widget: the icon stays in the tray, keeps its panel and click; the old
        // widget defaults in `pop` (its name beside it, a click) aren't the icon's look.
        assert!(s.taken_out("network").is_none());
        let n = &s.tray_system["network"];
        assert_eq!(
            (n.click.as_str(), &n.opts),
            ("networks", &json!({ "hover": { "ip": false } }))
        );
        // Saved again it stays as it is (schema 2: no second migration).
        let again = parse(Some(&serde_json::to_string(&s).unwrap()));
        assert_eq!(again, s);
    }

    #[test]
    fn keep_awake_widget_becomes_its_icon() {
        let s = parse(Some(
            r#"{"schema":3,"bubbleOrder":["main","w:a"],"widgets":[{"id":"a","type":"awake","place":"bubble","opts":{"time":"end","click":"60","pop":true,"hover":{"until":false}}},{"id":"b","type":"awake","place":"dock"}]}"#,
        ));
        let a = &s.tray_system["awake"];
        assert!(a.show && a.always);
        assert_eq!((a.click.as_str(), a.hover.as_str()), ("flyout", "panel"));
        assert_eq!(
            a.opts,
            json!({ "time": "end", "click": "60", "hover": { "until": false } })
        );
        // Where it was, once.
        assert_eq!(
            (
                s.widgets.len(),
                s.taken_out("awake").map(|w| w.id.as_str()),
                s.bubble_order.join(" ")
            ),
            (1, Some("a"), "main w:a".into())
        );
        // Next to the tray: in it. Its click and panel as they were.
        let s = parse(Some(
            r#"{"schema":3,"widgets":[{"id":"a","type":"awake","place":"tray","opts":{"click":"none","pop":false}}]}"#,
        ));
        assert!(s.widgets.is_empty() && s.tray_system["awake"].always);
        assert_eq!(
            (
                s.tray_system["awake"].click.as_str(),
                s.tray_system["awake"].hover.as_str()
            ),
            ("none", "none")
        );
        // Without the widget nothing changes: the cup only while it's on.
        assert_eq!(
            parse(Some(r#"{"schema":3}"#)).tray_system.get("awake"),
            None
        );
    }

    #[test]
    fn tray_battery_look_moves_into_its_options() {
        // No battery widget: the tray's percentage and colours become the icon's options (`pop`'s
        // widget defaults don't count); the old keys are gone.
        let s = parse(Some(
            r#"{"schema":1,"trayBattery":"beside","trayBatteryColor":"level","traySystem":{"power":{"show":true,"click":"battery","command":"","hover":"panel","pop":{"text":"pct","colors":"status","hover":{"top":true}}}}}"#,
        ));
        let p = &s.tray_system["power"];
        assert_eq!(
            (p.click.as_str(), &p.opts),
            (
                "battery",
                &json!({ "hover": { "top": true }, "text": "beside", "colors": "level" })
            )
        );
        let j = serde_json::to_value(&s).unwrap();
        assert!(
            j.get("trayBattery").is_none()
                && j["traySystem"]["power"].get("pop").is_none()
                && j["traySystem"]["power"]["opts"]["text"] == "beside"
        );
        // Defaults (nothing inside, status colours) write nothing.
        assert_eq!(
            parse(Some(r#"{"schema":1}"#)).tray_system["power"].opts,
            json!({})
        );
        // Schema 2 already: the old keys mean nothing.
        assert_eq!(
            parse(Some(r#"{"schema":2,"trayBattery":"inside"}"#))
                .tray_system
                .get("power"),
            None
        );
    }

    #[test]
    fn panels_on_click_leaves_each_ones_own_way() {
        // From before the switch: off, nothing changes.
        let old = parse(Some(
            r#"{"schema":3,"widgets":[{"id":"c","type":"clock","place":"dock","opts":{"popClick":true}},{"id":"m","type":"media","place":"bubble","opts":{"pop":false}}],"traySystem":{"volume":{"hover":"tip","click":"mixer"}}}"#,
        ));
        assert!(!old.widget_panels_on_click && !old.panels_on_click());
        // On and off again: what each widget and icon had.
        let mut s = old.clone();
        s.widget_panels_on_click = true;
        let on = parse(Some(&serde_json::to_string(&s).unwrap()));
        assert!(on.panels_on_click());
        assert_eq!(
            Settings {
                widget_panels_on_click: false,
                ..on
            },
            old
        );
    }
    #[test]
    fn take_out_and_put_back() {
        let mut s = Settings {
            bubble_order: vec!["start".into(), "main".into(), "w:x".into()],
            ..Default::default()
        };
        take_out(&mut s, "network");
        let id = s.taken_out("network").map(|w| w.id.clone()).unwrap();
        assert!(
            id.starts_with("network-")
                && s.widgets[0].kind == "network"
                && s.widgets[0].place == Place::Bubble
        );
        // Its own bubble, right after the main bar (before a split tray's when there is one).
        assert_eq!(
            s.bubble_order,
            [
                "start".to_string(),
                "main".into(),
                format!("w:{id}"),
                "w:x".into()
            ]
        );
        take_out(&mut s, "network"); // out already: nothing
        take_out(&mut s, "hardware"); // can't leave the tray
        assert_eq!(s.widgets.len(), 1);
        let mut t = Settings {
            bubble_order: vec!["main".into(), "tray".into()],
            ..Default::default()
        };
        take_out(&mut t, "power");
        assert_eq!(t.bubble_order[1], format!("w:{}", t.widgets[0].id));
        // An empty order stays empty: the dock puts a new bubble after the main bar itself.
        let mut u = Settings::default();
        take_out(&mut u, "volume");
        assert!(u.bubble_order.is_empty() && u.widgets[0].kind == "sound");
        // Back in the tray: the widget and its bubble go.
        put_back(&mut s, "network");
        assert!(s.widgets.is_empty() && s.taken_out("network").is_none());
        assert_eq!(s.bubble_order.join(" "), "start main w:x");
        // Only one per icon, whatever a file says.
        let two = parse(Some(
            r#"{"schema":2,"widgets":[{"id":"a","type":"network","place":"dock"},{"id":"b","type":"network","place":"bubble"}],"bubbleOrder":["main","w:b"]}"#,
        ));
        assert_eq!(
            (
                two.widgets.len(),
                two.widgets[0].id.as_str(),
                two.bubble_order.join(" ")
            ),
            (1, "a", "main".into())
        );
        // One next to the tray is the icon in the tray: not out, and gone on load (its options are
        // the icon's, untouched); taking it out then makes one of its own.
        let mut v = Settings {
            widgets: vec![WidgetInstance {
                id: "p".into(),
                kind: "battery".into(),
                place: Place::Tray,
                group: None,
                opts: json!({}),
            }],
            ..Default::default()
        };
        assert!(v.taken_out("power").is_none());
        take_out(&mut v, "power");
        assert!(
            v.widgets.len() == 1
                && v.widgets[0].place == Place::Bubble
                && v.taken_out("power").is_some()
        );
        let tray = parse(Some(
            r#"{"schema":3,"traySystem":{"power":{"show":true,"opts":{"text":"beside"}}},"widgets":[{"id":"p","type":"battery","place":"tray"},{"id":"w","type":"weather","place":"tray"}]}"#,
        ));
        assert_eq!(
            tray.widgets
                .iter()
                .map(|w| w.id.as_str())
                .collect::<Vec<_>>(),
            ["w"]
        );
        assert_eq!(tray.tray_system["power"].opts, json!({ "text": "beside" }));
    }

    #[test]
    fn widgets_added_and_removed() {
        let mut s = Settings {
            bubble_order: vec!["main".into(), "w:d0".into(), "g:g1".into()],
            ..Default::default()
        };
        let a = add_widget(&mut s, "desktop", Place::Tray, json!({ "look": "pill" }));
        let b = add_widget(&mut s, "desktop", Place::Tray, json!({}));
        assert!(a.starts_with("desktop-") && a != b && s.widgets.len() == 2);
        s.widgets.push(WidgetInstance {
            id: "d0".into(),
            kind: "desktop".into(),
            place: Place::Bubble,
            group: None,
            opts: json!({}),
        });
        s.widgets.push(WidgetInstance {
            id: "m".into(),
            kind: "media".into(),
            place: Place::Bubble,
            group: Some("g1".into()),
            opts: json!({}),
        });
        remove_widgets(&mut s, "desktop");
        // All of that type go, and the bubble one leaves the order; the group someone's in stays.
        assert_eq!(
            s.widgets.iter().map(|w| w.id.as_str()).collect::<Vec<_>>(),
            ["m"]
        );
        assert_eq!(s.bubble_order.join(" "), "main g:g1");
    }
}
