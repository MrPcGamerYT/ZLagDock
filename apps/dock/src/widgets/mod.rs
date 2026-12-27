//! Widgets. A widget TYPE is a Rust module here (`widgets/<type>.rs`, listed in [`TYPES`] with its
//! menu name and icon) plus its view in `ui/widgets/<type>.slint`; the user adds INSTANCES of a
//! type in Settings (`Settings::widgets`, each with its own `opts` JSON, see
//! `widgets/options/<type>.json`). The [`Registry`] keeps one `Box<dyn Widget>` per instance, alive
//! across settings changes (matched by id), and drops the ones removed (unsubscribe in `Drop`).
//! A type's options are declared once, in `widgets/options/<type>.json` (Settings' editors check
//! against it too), and read with [`schema::Schema`].
//! Contract for new types: docs/architecture.md, "Cómo añadir un widget".
//!
//! Data flow: backend `Event`s → `on_event` (cheap: store, true if the view changed) → the
//! registry asks `view()` and writes that one row of `wdata`, a model shared by every dock (the
//! widget's content is the same on all monitors; each dock only positions it, `Dock::set_widgets`).
//! A width change re-lays out the docks. Timed refreshes use `next_wake`, folded into the loop's
//! sleep: no timer runs while nothing is due. Blocking calls go to a worker thread and come back
//! with `slint::invoke_from_event_loop` or as bus events.
//!
//! Input: the dock hit-tests the cards and reports `Action::Widget`; the registry tracks the
//! hovered card, opens its popover after a short delay (`Widget::pop`, its own `Layered` window,
//! made on open and dropped on close) and closes it when the pointer has left both the card and
//! the popover for a grace period (one-shot timers, no polling, no mouse hook: hover popovers
//! can't be open without the pointer on them). One its click opens (`popClick`, or every panel's:
//! `widgetPanelsOnClick`) stays until another click, on the bar or elsewhere, or Esc
//! ([`Registry::held`]; bar/arrange.rs' hooks, only while it's up). In the Islands design the card's
//! bubble grows into the panel (grow.rs). Popover input reaches the widget as raw pointer
//! events (`pop_input`) and as the Slint `action(id, v)` callback of its `<Type>Pop` (`pop_action`).
//!
//! A card's panel can be taken off the bar (its `float:detach` action, media's button): it then
//! floats on the desktop in its own window ([`Float`]) until its × (`float:close`) puts it back:
//! dragged from anywhere that isn't a control, above the windows while pinned (`float:pin`), kept
//! across restarts (state.json's `widgetFloats`). Its card's hover opens nothing meanwhile; a click
//! on the card brings it to the front.
//!
//! Windows' tray icons ([`HOSTED`], core's `TRAY_ICONS`): the sound, network, battery, bluetooth,
//! notifications, keyboard and awake types aren't widgets of their own but the volume, network, battery,
//! Bluetooth, notifications, input language and keep awake icons (the bell without a panel: [`has_panel`]).
//! An icon that opens its panel with its click ([`on_click`]) opens it from that click instead
//! of hovering ([`Registry::toggle`] in the tray; taken out, its card's click), as any widget's.
//! Their options are the
//! icon's (`traySystem.<icon>.opts`, read with the type's schema: [`icon_look`] for its look, the
//! type for its panel), and the type draws the icon's hover panel:
//! - In the tray: a registry entry with no card (no row in `wdata`, not in the layout), numbered
//!   after the cards; the tray reports the hovered icon through app.rs as an `input` on its slot
//!   ([`Registry::hosted_slot`]), so opening, closing and the popover's input work as for a card's.
//! - Taken out onto the bar: an instance in `Settings::widgets` (where it is: place, card, order),
//!   a card like any other, but drawn as the tray draws the icon: the tray hands over its picture
//!   and text (`set_glyphs`, ui/widgets/sysicon.slint). Its clicks, wheel and menu are the tray's
//!   (app.rs, [`Registry::sys`]); the widget only hears the pointer come and go, for its panel.
use crate::bar::layout::Seg;
use crate::platform::{self, Button, Layered, Msg};
use crate::popups::menu;
use crate::popups::pour::{self, Pour, Pours};
use crate::ui::{DockUi, Measure, TraySlot, WData, WidgetPop};
use zlagdock_core::bus::Event;
use zlagdock_core::settings::{self as cfg, Place, Position, Settings, SysIcon, WidgetFloat, WidgetInstance};
use zlagdock_core::shell::sysicons::Tint;
use slint::platform::software_renderer::MinimalSoftwareWindow;
use slint::{Color, ComponentHandle, Model, ModelRc, SharedString, Timer, TimerMode, VecModel};
use std::cell::{Cell, OnceCell, RefCell};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HWND, POINT, RECT, SIZE};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromRect};
use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;

pub use cols::{Room, TIGHT, within};

pub(crate) mod ai;
/// Public for Z LAG Dock's notifications panel: its calendar and times (`clock::month`, `stamp`).
pub mod clock;
/// Hover panels that grow wide instead of tall: list columns, two-column sections, [`Room`].
pub mod cols;
pub mod grow;
mod guest; // panels as blocks of Start
pub use guest::guest_inst;
mod display;
mod media;
pub(crate) mod schema;
/// Each type's options.json, for the dock's quick editor (popups/quick) and Settings.
pub(crate) mod schemas {
    pub(crate) use super::{agenda::schema as agenda, ai::schema as ai, clock::schema as clock, desktop::schema as desktop, display::schema as display, media::schema as media, peripherals::schema as peripherals, system::schema as system, weather::schema as weather};
    pub(crate) use super::{clipboard::schema as clipboard, command::schema as command, privacy::schema as privacy};

    /// The options.json of a type that is one of Windows' tray icons ([`super::HOSTED`]), by
    /// type: Settings' Tray page edits them (None: not one of them).
    pub(crate) fn hosted(kind: &str) -> Option<&'static super::schema::Schema> {
        Some(match kind {
            "sound" => super::sound::schema(),
            "network" => super::network::schema(),
            "battery" => super::battery::schema(),
            "bluetooth" => super::bluetooth::schema(),
            "keyboard" => super::keyboard::schema(),
            "notifications" => super::notifications::schema(),
            "awake" => super::awake::schema(),
            _ => return None,
        })
    }
}
#[cfg(test)]
mod audit; // every card in every way it can be set
mod stack;
mod sound;
mod system;
pub mod util;
mod weather;
mod agenda;
mod battery;
/// Public for the tray, whose network tooltip words the signal as the panel does.
pub mod network;
/// Public for the tray: the Bluetooth tooltip says the state as the panel does.
pub mod bluetooth;
/// Public for the tray: the bell's look (`notifications::look`).
pub mod notifications;
/// The battery of the Bluetooth devices that report it (mouse, keyboard, headphones...).
mod peripherals;
/// Public for the tray: the input language indicator's text and tooltip (`keyboard::label`).
pub mod keyboard;
mod desktop;
mod clipboard;
/// Public for the tray: what goes beside its cup, and what its click does.
pub mod awake;
mod privacy;
/// Public for its quick editor: the presets and the confirmation of a command.
pub(crate) mod command;
// new-widget: mods end

pub trait Widget {
    /// The instance's settings (also right after `create`, and on every settings change).
    fn configure(&mut self, inst: &WidgetInstance, s: &Settings);
    /// The card's content: what the view draws and the width it needs (0: nothing to show).
    /// Asked after `configure` and whenever a method below returns true. `kind` is filled in.
    fn view(&self) -> WData;
    /// A backend event (every event reaches every widget). True: the view changed.
    fn on_event(&mut self, _ev: &Event) -> bool {
        false
    }
    /// When this widget next wants `on_wake` (None: never).
    fn next_wake(&self) -> Option<Instant> {
        None
    }
    /// Its `next_wake` came, or the system clock jumped (resume from sleep, time change). True:
    /// the view changed.
    fn on_wake(&mut self) -> bool {
        false
    }
    /// The pointer on its card (logical px from the content box's top-left; `Leave`: it left).
    /// True: the view changed.
    fn input(&mut self, _ev: WIn) -> bool {
        false
    }
    /// (x, y) on its card is a button of its own (media's): its click is the button's, whatever a
    /// click on the card does.
    fn button_at(&self, _x: f32, _y: f32) -> bool {
        false
    }
    /// Its popover's content and size, or None for no popover. Asked when it opens and, while
    /// open, after every change. `room` lives as long as the popover is open: a panel with a list
    /// in columns or sections in two (widgets/cols.rs) lays them out through it, so the open panel
    /// never gets narrower when its content shrinks.
    fn pop(&self, _room: &Room) -> Option<PopView> {
        None
    }
    /// The pointer on its open popover (logical px from the popover's content box). True: changed.
    fn pop_input(&mut self, _ev: WIn) -> bool {
        false
    }
    /// A Slint `action(id, v)` from its popover (a TouchArea's `clicked`, a slider's value...).
    /// True: the view changed. Simpler than hit-testing in `pop_input`; both may be used.
    fn pop_action(&mut self, _id: &str, _v: f32) -> bool {
        false
    }
    /// Whether any dock shows it: once after creation, then on every change (false: every dock is
    /// hidden for a fullscreen app). Producers that must only
    /// run while seen (audio levels) start / stop here.
    fn seen(&mut self, _on: bool) {}
    /// The pointer is on its card or popover and Space means something there (play / pause).
    fn hears_space(&self) -> bool {
        false
    }
    /// Space was pressed while it `hears_space`. True: the view changed.
    fn space(&mut self) -> bool {
        false
    }
    /// Its panel was taken off the bar to float on the desktop (`on`), or put back. While it floats
    /// it is open all the time: what runs only while the panel is seen keeps running.
    fn set_float(&mut self, _on: bool) {}
    /// A press at (x, y) on its floating panel (logical px, as `pop_input`) may drag the panel:
    /// it isn't on a control hit-tested here (Slint's own TouchAreas take their presses). A click
    /// there, where its bubble was, closes a bubble's panel ([`Registry::free`]).
    fn pop_grab(&self, _x: f32, _y: f32) -> bool {
        true
    }
    /// The panel animates by itself (Slint's `animation-tick()`): redraw it at most this often.
    fn pop_fps(&self) -> Option<u32> {
        None
    }
}

/// Pointer input for a widget, logical px.
#[derive(Clone, Copy, Debug)]
pub enum WIn {
    Move(f32, f32),
    Leave,
    Down(Button, f32, f32),
    Up(Button, f32, f32),
    /// Wheel delta (120 per notch), at x, y.
    Wheel(i32, f32, f32),
}

/// A panel's footer (fluent.slint `FlFooter`, Windows 11's darker band with the link to Windows'
/// settings): the link section's height, last in the panel, logical px. The band starts 2 px
/// above it (the pop draws it from `y - 2px`, eating into the gap before it) and covers the bottom
/// padding (2 + 30 + 10 = 41 px, plus the 1 px border).
pub const FOOT_H: f32 = 30.0;

/// A popover: its content (`d.kind` is filled in) and content size in logical px.
pub struct PopView {
    pub d: WData,
    pub w: f32,
    pub h: f32,
}

/// One widget as the docks lay it out (registry order): where, which card, content width.
#[derive(Clone, PartialEq, Debug)]
pub struct WLay {
    /// The widget's.
    pub id: String,
    pub place: Place,
    /// Card key ("w:<id>" or "g:<group>"); bubble widgets with the same key share one bubble.
    pub card: String,
    pub w: f32,
    /// Its place in the settings' list: the order the dock lays widgets out in. The registry's
    /// own order stays put when widgets are reordered, so each keeps its Slint element and
    /// glides to its new place (dock.slint) instead of jumping.
    pub rank: usize,
    /// Ends its bubble flush, as Windows' "show desktop" strip does (the desktop widget's pill):
    /// when last in the tray row or a card, the bubble keeps no room after it (dock.rs `relayout`).
    pub edge: bool,
}

/// Where a card is on screen, to anchor its popover.
#[derive(Clone, Copy)]
pub struct Anchor {
    /// The card's box over the bar, physical px.
    pub card: RECT,
    pub mon: RECT,
    pub scale: f32,
    /// The screen edge the bar is at: the popover opens on the other side of the card.
    pub edge: Position,
    pub hz: u32,
    /// The bubble its panel grows out of (the Islands design, grow.rs).
    pub grow: Option<grow::Origin>,
    /// The island it pours out of instead: a tray icon's, among others' (popups/pour.rs).
    pub pour: Option<(Seg, grow::Origin)>,
}

impl Anchor {
    fn at(&self) -> menu::At {
        menu::At { dock: String::new(), mon: self.mon, scale: self.scale, hz: self.hz, up: self.edge == Position::Bottom, edge: self.edge }
    }
}

/// The size widgets scale from: the tile (icon + 10, dock.rs), so a card fills the bubble
/// (tile + 14) like the Settings preview (iconSize = barHeight - 14). dock.slint gets it as `wicon`:
/// a bar made thicker (`barSize`) keeps its widgets this size.
pub fn scale(s: &Settings) -> f32 {
    // The bar's height minus 14 (Z LAG Dock's tile: the icon + 10), so a lower Windows 7 bar gets
    // smaller widgets, not ones spilling out of it.
    let fit = crate::bar::dock::icon_thickness(s);
    // In a bar thinner than that they give up their margins before their size.
    (fit - 14.0).min(crate::bar::dock::thickness(s) - 4.0)
}

/// How tall a card is across the bar: the bar, but a thicker one's cards stay as tall as its icons need.
pub fn card_h(s: &Settings) -> f32 {
    crate::bar::dock::icon_thickness(s).min(crate::bar::dock::thickness(s))
}

/// A bar too thin for two lines of text: the cards that have them put what they say on one.
pub fn slim(s: &Settings) -> bool {
    !s.position.vertical() && crate::bar::dock::thickness(s) < 36.0
}

/// Down a vertical bar a card's column of cells (stack.rs) stands this far in from the bar's sides
/// (dock.slint's WidgetView).
pub const COL_PAD: f32 = 4.0;

/// Down a vertical bar (`position` left or right): how wide a card's column is, logical px.
pub fn column(s: &Settings) -> Option<f32> {
    s.position.vertical().then(|| crate::bar::dock::thickness(s) - 2.0 * COL_PAD)
}

/// A ring on the bar (ui/widgets/ring.slint), the same in every widget: on one `line` with its texts,
/// or with them around it. `icon` is [`scale`].
pub fn ring_px(icon: f32, line: bool) -> f32 {
    if line { (icon * 0.62).clamp(14.0, 22.0) } else { icon * 0.8 }.round()
}

/// An icon on the bar, the same in every widget and the tray: follows the bar's. `icon` is [`scale`].
/// Temporary trace (removed once the taken-out glyph flow is proven in the visual test):
/// appends one line to %TEMP%\zlagdock-diag.log.
pub(crate) fn diaglog(msg: &str) {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = std::env::var_os("TEMP").map(std::path::PathBuf::from).unwrap_or_else(|| std::path::PathBuf::from("."));
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("zlagdock-diag.log")) {
        use std::io::Write;
        let _ = writeln!(f, "pid={} {msg}", std::process::id());
    }
}

pub fn glyph_px(icon: f32) -> f32 {
    (icon * 0.5).round().clamp(14.0, 20.0)
}

/// The text beside an icon of `glyph` px (tray.slint `TrayGlyph` has the same rule).
pub fn beside_px(glyph: f32) -> f32 {
    (glyph * 0.72).round().max(11.0)
}

/// The text on the bar, the same in every widget, its first line and its second: what's said first
/// stands out by its weight (600), the rest by being dimmer, not by their size. `icon` is [`scale`].
pub fn text_px(icon: f32) -> f32 {
    beside_px(glyph_px(icon))
}

/// A WData from texts and numbers (the meaning of each is up to the type's view).
pub fn data(w: f32, s: &[&str], n: &[f32]) -> WData {
    let s: Vec<SharedString> = s.iter().map(|&x| x.into()).collect();
    WData { kind: SharedString::new(), w, s: ModelRc::new(VecModel::from(s)), n: ModelRc::new(VecModel::from(n.to_vec())), img: Default::default(), live: Default::default() }
}

/// A worker thread's result for a widget, without blocking the UI thread. The worker gets a clone
/// and `put`s (which wakes the loop); the widget folds `due()` into its `next_wake` and `take`s the
/// value in `on_wake`. Nothing is due while nothing waits, so the loop never spins on it.
pub struct Inbox<T> {
    v: Arc<Mutex<Option<T>>>,
    /// Earlier than any frame's `now`: "due at once".
    born: Instant,
}

impl<T> Clone for Inbox<T> {
    fn clone(&self) -> Self {
        Inbox { v: self.v.clone(), born: self.born }
    }
}

impl<T: Send + 'static> Inbox<T> {
    pub fn new() -> Self {
        Inbox { v: Arc::new(Mutex::new(None)), born: Instant::now() }
    }
    /// From any thread: store (replacing an unread value) and wake the UI loop.
    pub fn put(&self, v: T) {
        *self.v.lock().unwrap_or_else(|e| e.into_inner()) = Some(v);
        _ = slint::invoke_from_event_loop(|| {});
    }
    pub fn take(&self) -> Option<T> {
        self.v.lock().unwrap_or_else(|e| e.into_inner()).take()
    }
    /// For `next_wake`: due now while a value waits.
    pub fn due(&self) -> Option<Instant> {
        self.v.lock().unwrap_or_else(|e| e.into_inner()).is_some().then_some(self.born)
    }
}

/// Width of `text` in logical px at `size` px and `weight`, as the dock's Text would draw it.
pub fn text_w(text: &str, size: f32, weight: i32) -> f32 {
    thread_local! {
        static M: OnceCell<(Measure, Rc<MinimalSoftwareWindow>)> = const { OnceCell::new() };
    }
    M.with(|m| {
        let (ui, _) = m.get_or_init(|| platform::create(|| Measure::new().unwrap()));
        ui.set_text(text.into());
        ui.set_size(size);
        ui.set_weight(weight);
        ui.get_w().ceil()
    })
}

/// Room for `text` whatever its digits are: a clock counting takes the same width all along,
/// instead of nudging everything beside it when a narrower digit comes.
pub fn still_w(text: &str, size: f32, weight: i32) -> f32 {
    let zeros: String = text.chars().map(|c| if c.is_ascii_digit() { '0' } else { c }).collect();
    text_w(&zeros, size, weight)
}

/// "w:<id>" or "g:<group>" (as `bubble_order` holds them); only bubble widgets share cards.
pub(crate) fn card_key(inst: &WidgetInstance) -> String {
    match &inst.group {
        Some(g) if inst.place == Place::Bubble && !g.is_empty() => format!("g:{g}"),
        _ => format!("w:{}", inst.id),
    }
}

/// A widget type: its `type` in settings.json, its name in the dock's menu (en, es), its icon
/// (SVG path data, 24×24 viewBox) and how to make one. One entry per type; `create` and the
/// widget menu read it.
pub struct WidgetType {
    pub kind: &'static str,
    pub en: &'static str,
    pub es: &'static str,
    pub icon: &'static str,
    pub new: fn(&WidgetInstance) -> Option<Box<dyn Widget>>,
    /// One for Settings' previews ([`Sample`]): the same view and panel code on sample data.
    /// Made in the Settings process and only `configure`d, then asked its `view` and `pop`: it
    /// starts nothing (no thread, timer, I/O, network or system query) and reads nothing of the
    /// user's (song, meetings, city, devices, usage); its samples are invented.
    pub demo: fn(&WidgetInstance) -> Box<dyn Widget>,
}

/// Every type (its options in options/<type>.json; core's `WIDGET_TYPES` lists the same).
pub const TYPES: &[WidgetType] = &[
    WidgetType { kind: "ai", en: "AI usage", es: "Uso de IA", icon: "M12 3.5a8.5 8.5 0 1 1-8.5 8.5 M12 7.5a4.5 4.5 0 1 1-4.5 4.5 M4.5 4.5l2 2M3 9h2.2M9 3v2.2", new: ai::new, demo: ai::demo },
    WidgetType { kind: "clock", en: "Clock", es: "Reloj", icon: "M3.5 12a8.5 8.5 0 1 0 17 0a8.5 8.5 0 1 0-17 0 M12 7.5V12l3 2", new: clock::new, demo: clock::demo },
    WidgetType { kind: "media", en: "Now playing", es: "Reproduciendo", icon: "M9 18V5.5l11-2V16 M4 18a2.5 2.5 0 1 0 5 0a2.5 2.5 0 1 0-5 0 M15 16a2.5 2.5 0 1 0 5 0a2.5 2.5 0 1 0-5 0", new: media::new, demo: media::demo },
    WidgetType { kind: "display", en: "Display", es: "Pantalla", icon: "M12 8.25a3.75 3.75 0 1 0 0 7.5a3.75 3.75 0 1 0 0-7.5z M12 3v1.5 M12 19.5V21 M3 12h1.5 M19.5 12H21 M5.64 5.64l1.06 1.06 M17.3 17.3l1.06 1.06 M5.64 18.36l1.06-1.06 M17.3 6.7l1.06-1.06", new: display::new, demo: display::demo },
    WidgetType { kind: "sound", en: "Volume", es: "Volumen", icon: "M4 9.5h3.5L12 5.5v13l-4.5-4H4z M15.5 9a4.5 4.5 0 0 1 0 6M18 6.5a8 8 0 0 1 0 11", new: sound::new, demo: sound::demo },
    WidgetType { kind: "system", en: "System", es: "Sistema", icon: "M8.5 6h7A2.5 2.5 0 0 1 18 8.5v7a2.5 2.5 0 0 1-2.5 2.5h-7A2.5 2.5 0 0 1 6 15.5v-7A2.5 2.5 0 0 1 8.5 6z M9.5 9.5h5v5h-5z M9.5 2.5V6M14.5 2.5V6M9.5 18v3.5M14.5 18v3.5M2.5 9.5H6M2.5 14.5H6M18 9.5h3.5M18 14.5h3.5", new: system::new, demo: system::demo },
    WidgetType { kind: "weather", en: "Weather", es: "Tiempo", icon: "M12.5 8.5a3 3 0 1 0 6 0a3 3 0 1 0-6 0 M15.5 3v1M21 8.5h-1M19.4 4.6l-.7.7 M7 20h8.5a3.5 3.5 0 0 0 .5-6.97A4.8 4.8 0 0 0 7 13.6a3.2 3.2 0 0 0 0 6.4z", new: weather::new, demo: weather::demo },
    WidgetType { kind: "agenda", en: "Meetings", es: "Reuniones", icon: "M4.5 6.5h15v13h-15z M4.5 10.5h15 M8.5 4v4 M15.5 4v4", new: agenda::new, demo: agenda::demo },
    WidgetType { kind: "battery", en: "Battery", es: "Batería", icon: "M3 8.5A2.5 2.5 0 0 1 5.5 6h11A2.5 2.5 0 0 1 19 8.5v7a2.5 2.5 0 0 1-2.5 2.5h-11A2.5 2.5 0 0 1 3 15.5z M21 10.5v3 M6.5 10v4", new: battery::new, demo: battery::demo },
    WidgetType { kind: "network", en: "Network", es: "Red", icon: "M2.5 9a14 14 0 0 1 19 0 M5.5 12.5a9.5 9.5 0 0 1 13 0 M8.7 16a5 5 0 0 1 6.6 0 M12 19.2h.01", new: network::new, demo: network::demo },
    WidgetType { kind: "bluetooth", en: "Bluetooth", es: "Bluetooth", icon: "M7 7.5l10 9-5 4.5V3l5 4.5-10 9", new: bluetooth::new, demo: bluetooth::demo },
    WidgetType { kind: "notifications", en: "Notifications", es: "Notificaciones", icon: "M6 16.5V11a6 6 0 0 1 12 0v5.5l1.5 1.5h-15z M10 20.5a2 2 0 0 0 4 0", new: notifications::new, demo: notifications::demo },
    WidgetType { kind: "peripherals", en: "Peripheral battery", es: "Batería de periféricos", icon: "M12 3a5 5 0 0 1 5 5v8a5 5 0 0 1-10 0V8a5 5 0 0 1 5-5z M12 7v3", new: peripherals::new, demo: peripherals::demo },
    WidgetType { kind: "keyboard", en: "Keyboard layout", es: "Distribución del teclado", icon: "M3 7.5h18v9H3z M6.5 10.5h.01 M9.5 10.5h.01 M12.5 10.5h.01 M15.5 10.5h.01 M17.5 13.5h.01 M7 13.5h8", new: keyboard::new, demo: keyboard::demo },
    WidgetType { kind: "desktop", en: "Show desktop", es: "Mostrar escritorio", icon: "M5 4h14a1 1 0 0 1 1 1v14a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V5a1 1 0 0 1 1-1z", new: desktop::new, demo: desktop::demo },
    WidgetType { kind: "clipboard", en: "Clipboard", es: "Portapapeles", icon: clipboard::ICON, new: clipboard::new, demo: clipboard::demo },
    WidgetType { kind: "awake", en: "Keep awake", es: "No suspender el PC", icon: awake::ICON, new: awake::new, demo: awake::demo },
    WidgetType { kind: "privacy", en: "Privacy", es: "Privacidad", icon: privacy::ICON, new: privacy::new, demo: privacy::demo },
    WidgetType { kind: "command", en: "Command", es: "Comando", icon: command::ICON, new: command::new, demo: command::demo },
    // new-widget: TYPES end
];

/// Windows' tray icons whose hover panel is a widget type's popover, and which can be taken out
/// onto the bar as an instance of it: (`traySystem` name, widget type). The notifications bell's
/// type has no panel ([`has_panel`]).
pub const HOSTED: &[(&str, &str)] = cfg::TRAY_ICONS;

/// Tray icon `name` has a hover panel (its type's popover). One without it (the bell, Windows'
/// icons without a type) shows its tooltip for `hover: "panel"`, the default.
pub fn has_panel(name: &str) -> bool {
    name != "notifications" && HOSTED.iter().any(|(n, _)| *n == name)
}

/// Tray icon `name`'s click opens its panel, instead of hovering it: its `click` is "panel", or
/// every panel opens on click and this one has something to show.
pub fn on_click(name: &str, s: &Settings) -> bool {
    let c = s.tray_system.get(name).cloned().unwrap_or_default();
    let click = match s.tray_system.get(name) {
        Some(_) => zlagdock_core::settings::resolve_click(name, &c.click),
        None => zlagdock_core::settings::resolve_click(name, "auto"),
    };
    has_panel(name)
        && (&*click == "panel"
            || c.hover == "panel" && s.panels_on_click() && HOSTED.iter().find(|(n, _)| *n == name).is_some_and(|(_, k)| filled(&hosted_inst(name, k, c), s)))
}

/// The instance that draws tray icon `name`'s panel ([`HOSTED`]).
fn hosted_inst(name: &str, kind: &str, c: SysIcon) -> WidgetInstance {
    WidgetInstance { id: format!("tray:{name}"), kind: kind.into(), place: Place::Tray, group: None, opts: c.opts }
}

/// `inst`'s panel holds something (not everything in it off): asked to its preview, whose sample
/// data is there from the start.
fn filled(inst: &WidgetInstance, s: &Settings) -> bool {
    Sample::new(inst, s, scale(s)).is_some_and(|x| x.panel().is_some())
}

/// A widget's click opens its panel: its own `popClick`, or every panel does. Only if its type has
/// a panel (else the click would be withheld for nothing: Show desktop), it's on and holds something.
fn card_click(inst: &WidgetInstance, s: &Settings) -> bool {
    let flag = |k: &str| inst.opts.get(k).and_then(serde_json::Value::as_bool);
    flag("pop") != Some(false) && crate::popups::quick::has_panel(&inst.kind) && (flag("popClick") == Some(true) || s.panels_on_click()) && filled(inst, s)
}

/// What goes with one of those icons, on it or beside it, wherever it is (its options' `text`).
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum IconText {
    #[default]
    None,
    /// The battery's percentage, on it.
    Inside,
    /// The battery's percentage, the volume or the connection's name, beside it.
    Beside,
    /// The battery's time left beside it (its percentage while plugged in).
    Time,
}

/// How one of those icons looks and takes the wheel, in the tray and taken out alike: its options
/// (`traySystem.<icon>.opts`) as its type's schema reads them. tray.rs draws it.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct IconLook {
    pub text: IconText,
    /// The battery's colours.
    pub tint: Tint,
    /// The volume's wheel: its step per notch, 0..1 (None: the wheel does nothing).
    pub wheel: Option<f32>,
}

/// Tray icon `name`'s look from its options (nothing special for an icon without a widget type).
pub fn icon_look(name: &str, opts: &serde_json::Value) -> IconLook {
    match name {
        "volume" => sound::look(opts),
        "network" => network::look(opts),
        "power" => battery::look(opts),
        _ => IconLook::default(),
    }
}

/// The type named `kind` (None: the dock has no such type).
pub fn widget_type(kind: &str) -> Option<&'static WidgetType> {
    TYPES.iter().find(|t| t.kind == kind)
}

/// A widget as Settings previews it (the Widgets page's rows, gallery and editor; the Tray page's
/// icon editor): its type's [`WidgetType::demo`], laid out for icons of `icon` px on a bottom bar,
/// whatever the user's bar. Kept across changes of its options, like the registry's.
pub struct Sample {
    w: Box<dyn Widget>,
    kind: SharedString,
    room: Room,
    icon: f32,
}

impl Sample {
    /// A preview of `inst` (None: an unknown type) for icons of `icon` px.
    pub fn new(inst: &WidgetInstance, s: &Settings, icon: f32) -> Option<Sample> {
        let t = widget_type(&inst.kind)?;
        let mut me = Sample { w: (t.demo)(inst), kind: t.kind.into(), room: Room::default(), icon };
        me.configure(inst, s);
        Some(me)
    }

    /// Its options (or the settings) changed.
    pub fn configure(&mut self, inst: &WidgetInstance, s: &Settings) {
        self.w.configure(inst, &Self::sized(s, self.icon));
    }

    /// The settings as a bar whose widgets scale from `icon` ([`scale`]): a horizontal one.
    fn sized(s: &Settings, icon: f32) -> Settings {
        let mut s = s.clone();
        if s.position.vertical() {
            s.position = Position::Bottom;
        }
        s.bar_size = 0.0;
        s.icon_size += icon - scale(&s);
        s
    }

    /// Its card as the bar draws it (`w` 0: nothing to show).
    pub fn card(&self) -> WData {
        WData { kind: self.kind.clone(), ..self.w.view() }
    }

    /// Its panel filling a block of Start of `size`.
    #[cfg(test)]
    pub fn panel_in(&mut self, size: (f32, f32)) -> Option<PopView> {
        self.w.set_float(true);
        within(size, || self.panel())
    }

    /// Its panel as it opens (None: it has none).
    pub fn panel(&self) -> Option<PopView> {
        self.w.pop(&self.room).map(|p| PopView { d: WData { kind: self.kind.clone(), ..p.d }, ..p })
    }
}

/// The space a panel's content leaves to its border (the popover's padding; widgets/mod.slint's
/// `WidgetPanel` draws it): Settings' previews size a panel as the bar opens it.
pub const POP_PAD: (f32, f32) = (POP_PAD_X, POP_PAD_Y);

/// A new widget of `inst.kind` (each type's `new` returns None until it is implemented); `demo`: with
/// its sample data.
fn create(inst: &WidgetInstance, demo: bool) -> Option<Box<dyn Widget>> {
    let Some(t) = widget_type(&inst.kind) else {
        eprintln!("widget {}: unknown type {:?}", inst.id, inst.kind);
        return None;
    };
    if demo { Some((t.demo)(inst)) } else { (t.new)(inst) }
}

/// Delay before a hovered card's popover opens, and how long the
/// pointer may be off the card and the popover (crossing the gap between them) before it closes.
const OPEN_MS: u64 = 200;
const CLOSE_MS: u64 = 250;
/// A clicked panel whose data isn't there yet (sound, network, a monitor's brightness) opens when
/// it comes, if by then.
const WAIT: Duration = Duration::from_secs(3);
/// Another window coming to the front closes a clicked panel, but not one still settling from the
/// same click (it closed Z LAG Dock's Start, or Windows' calendar).
const SETTLE: Duration = Duration::from_millis(500);
/// Popover: space to the bar, margin to the monitor's edges, border + padding around the content.
const POP_GAP: f32 = 18.0;
/// The same in the flat look (ui.rs `flat`, Windows 8.1): flyouts sit nearer the bar. A guess:
/// Windows 8.1's desktop flyouts have no measured gap.
const POP_GAP_FLAT: f32 = 8.0;
/// Space from the work area's edge (the bar's reserved band), as Windows 11's flyouts keep from the taskbar.
const POP_WORK_GAP: f32 = 12.0;
const POP_EDGE: f32 = 8.0;
const POP_PAD_X: f32 = 7.0;
const POP_PAD_Y: f32 = 6.0;

struct Entry {
    id: String,
    kind: SharedString,
    place: Place,
    card: String,
    /// Index in the settings' list (`WLay::rank`).
    rank: usize,
    /// The hover popover is on (opts.pop, any widget type; Settings' "On hover" tab; a tray icon's
    /// `hover` is "panel", or its click opens it).
    pop: bool,
    /// Its click opens its panel ([`on_click`], [`card_click`]): hovering doesn't; a click opens
    /// it, the next closes it.
    click: bool,
    /// One of Windows' tray icons (its `traySystem` name): taken out onto the bar (a card), or its
    /// panel in the tray (`hosted`).
    sys: Option<&'static str>,
    /// Its `next_wake` was still due after `on_wake` (warned once).
    warned: bool,
    w: Box<dyn Widget>,
}

struct Pop {
    slot: usize,
    ui: WidgetPop,
    layer: Layered,
    a: Anchor,
    /// What the panel keeps while open (`Widget::pop`).
    room: Room,
    /// Not drawn yet: show it faded out first, then fade in.
    fresh: bool,
    born: Instant,
    /// Space to the bar (`POP_GAP`, or `POP_GAP_FLAT` in the flat look).
    gap: f32,
    /// Its content's size (`PopView`).
    size: (f32, f32),
    /// Grown out of its bubble (grow.rs), instead of over it.
    grow: Option<grow::Origin>,
    /// Poured out of its island (`Anchor::pour`).
    pour: Option<Pour>,
    /// The left button went down on its bubble's place, on no control ([`Registry::free`]).
    free: bool,
}

/// A card's panel floating on the desktop (see the module's doc): the hover popover's window
/// taken over, or one made at startup for a panel that was floating.
struct Float {
    /// The widget's id (its slot moves with the settings).
    id: String,
    ui: WidgetPop,
    layer: Layered,
    room: Room,
    /// Its bottom-left corner, screen px: the panel grows upward from it, as over the bar.
    at: POINT,
    /// The monitor it's on ([`Float::locate`]): its rect, work area, scale and refresh rate.
    mon: RECT,
    work: RECT,
    k: f32,
    hz: u32,
    /// Above every window (else in their order).
    pinned: bool,
    /// A left press that may become a drag: the cursor and `at` then, and whether it has moved.
    press: Option<(POINT, POINT, bool)>,
}

/// How far (logical px) a press moves before it drags the floating panel instead of clicking.
const DRAG_SLOP: f32 = 4.0;

#[derive(Default)]
struct Flags {
    open: Cell<bool>,
    close: Cell<bool>,
}

#[derive(Default)]
pub struct Registry {
    list: Vec<Entry>,
    /// The tray icons' popovers ([`HOSTED`]); slot `list.len() + j` is `hosted[j]`.
    hosted: Vec<Entry>,
    /// The tray's pictures of its icons taken out onto the bar, by name (`set_glyphs`).
    glyphs: Vec<(&'static str, TraySlot)>,
    /// Setting `trayHover` (tray.rs `shape`): their cards mark the hovered icon as the tray does.
    shape: f32,
    data: Rc<VecModel<WData>>,
    /// Down a vertical bar: the cards' column width (`column`) and the size they scale from
    /// (`scale`): they draw as stacks of cells (stack.rs).
    col: Option<(f32, f32)>,
    lay: Vec<WLay>,
    lay_new: bool,
    came: bool,
    accent: Color,
    /// The flat look (ui.rs `flat`): the popovers' distance to the bar.
    flat: bool,
    seen: Option<bool>,
    /// The card under the pointer: (dock, slot).
    hover: Option<(HWND, usize)>,
    /// The card whose popover opens when `open_t` fires.
    pending: Option<(usize, Anchor)>,
    /// The card or tray icon the last press was on, and whether it found its panel open (the click
    /// then leaves it closed).
    press: Option<(usize, bool)>,
    /// A clicked panel whose data isn't there yet ([`WAIT`]).
    wait: Option<(usize, Anchor, Instant)>,
    pop: Option<Pop>,
    /// A closed popover still fading out, and since when.
    closing: Option<(Pop, Instant)>,
    left: Vec<(usize, WData)>,
    /// The bubbles grown into their panels, or on the way there or back.
    grown: Vec<grow::Grown>,
    flags: Rc<Flags>,
    /// The open popover's Slint `action(id, v)`s, queued by its callback (which can't reach the
    /// registry: it fires inside `pop_msg`) and run by `pop_actions`.
    acts: Rc<RefCell<Vec<(SharedString, f32)>>>,
    open_t: Timer,
    close_t: Timer,
    /// The widget (id) whose panel the quick editor holds open ([`Registry::pin`]): the
    /// pointer neither opens another nor closes it, and settings changes redraw it in place.
    pinned: Option<String>,
    /// Panels floating on the desktop, and ones closing (fading out).
    floats: Vec<Float>,
    floats_closing: Vec<Float>,
    /// The floating panels' Slint actions, with their widget's id.
    facts: Rc<RefCell<Vec<(String, SharedString, f32)>>>,
    /// The panels that were floating (state.json) were opened again: once, at startup.
    restored: bool,
    /// The panels Start shows as blocks (guest.rs).
    guests: Vec<guest::Guest>,
    /// Its widgets show their sample data ([`WidgetType::demo`]).
    demo: bool,
}

/// Make `to`'s rows `from`'s (as many). Whether any was another.
fn fill<T: PartialEq + 'static>(to: &slint::ModelRc<T>, from: &slint::ModelRc<T>) -> bool {
    let mut other = false;
    for (k, v) in from.iter().enumerate() {
        if to.row_data(k).as_ref() != Some(&v) {
            to.set_row_data(k, v);
            other = true;
        }
    }
    other
}

impl Registry {
    /// One whose widgets show their samples, on no real bar: no floating panel of the user's either.
    pub fn samples() -> Registry {
        Registry { demo: true, restored: true, seen: Some(true), ..Default::default() }
    }

    /// The first card of a widget of type `kind`.
    pub fn slot_of_kind(&self, kind: &str) -> Option<usize> {
        self.list.iter().position(|e| e.kind == kind)
    }

    /// The panels' windows, the one closing first.
    pub fn layers(&self) -> impl Iterator<Item = &Layered> {
        self.closing.iter().map(|c| &c.0).chain(&self.pop).map(|p| &p.layer)
    }

    /// Match the instances in the settings: keep existing ones (reconfigured), create new ones,
    /// drop removed ones.
    pub fn sync(&mut self, s: &Settings) {
        let s = &*crate::bar::layout::laid_out(s);
        // Slots may move: close, but a pinned panel stays up (the quick editor is changing it) and
        // finds its widget again at the end.
        let keep = if self.pinned.is_some() { self.pop.take() } else { None };
        self.close();
        // What was shrinking back is done: it goes by slot.
        if self.closing.as_ref().is_some_and(|(p, _)| p.grow.is_some()) {
            self.closing = None;
        }
        self.grown.retain(|g| keep.as_ref().is_some_and(|p| p.slot == g.slot));
        self.accent = util::accent(s);
        self.flat = crate::ui::flat(s);
        self.col = column(s).map(|c| (c, scale(s)));
        self.shape = crate::tray::shape(&s.tray_hover) as f32;
        // Kept widgets stay where they were in `list` (and in the model), new ones go last;
        // the settings' order travels as `rank`.
        let before: Vec<String> = self.list.iter().map(|e| e.id.clone()).collect();
        let mut old: Vec<Option<Entry>> = std::mem::take(&mut self.list).into_iter().map(Some).collect();
        let mut add: Vec<Entry> = Vec::new();
        let mut kept: Vec<(usize, Entry)> = Vec::new();
        for (rank, inst) in s.widgets.iter().enumerate() {
            // A tray icon taken out: the icon's options; hidden, it has no card.
            let sys = cfg::icon_of(&inst.kind);
            let icon = sys.map(|n| s.tray_system.get(n).cloned().unwrap_or_default());
            if icon.as_ref().is_some_and(|c| !c.show) {
                continue;
            }
            let mine;
            let inst = match &icon {
                Some(c) => {
                    mine = WidgetInstance { opts: c.opts.clone(), ..inst.clone() };
                    &mine
                }
                None => inst,
            };
            let at = old.iter().position(|e| e.as_ref().is_some_and(|e| e.id == inst.id));
            let prev = at.and_then(|i| old[i].take());
            let fresh = prev.is_none();
            let warned = prev.as_ref().is_some_and(|e| e.warned);
            let Some(mut w) = prev.map(|e| e.w).or_else(|| create(inst, self.demo)) else { continue };
            w.configure(inst, s);
            if fresh {
                // A new one learns where things stand. A tray icon's widget is never seen: its card
                // is the tray's picture, it only reads for its panel.
                w.seen(sys.is_none() && self.seen != Some(false));
            }
            let pop = match &icon {
                Some(c) => c.hover == "panel" || c.click == "panel",
                None => inst.opts.get("pop").and_then(serde_json::Value::as_bool) != Some(false),
            };
            let click = sys.map_or_else(|| card_click(inst, s), |n| on_click(n, s));
            let e = Entry { id: inst.id.clone(), kind: inst.kind.as_str().into(), place: inst.place, card: card_key(inst), rank, pop, click, sys, warned, w };
            match at {
                Some(i) => kept.push((i, e)),
                None => add.push(e),
            }
        }
        kept.sort_by_key(|(i, _)| *i);
        self.list = kept.into_iter().map(|(_, e)| e).chain(add).collect();
        self.sync_hosted(s);
        let rows: Vec<WData> = self.list.iter().map(|e| self.row(e)).collect();
        if self.list.iter().map(|e| &e.id).eq(before.iter()) {
            for (i, r) in rows.into_iter().enumerate() {
                self.data.set_row_data(i, r); // same elements: moved ones glide
            }
        } else {
            self.left = before.iter().enumerate().filter(|(_, id)| !self.list.iter().any(|e| e.id == **id)).filter_map(|(i, _)| Some((i, self.data.row_data(i)?))).collect();
            self.data.set_vec(rows);
        }
        self.relay();
        self.sync_floats();
        if let Some(mut p) = keep {
            match self.pinned_slot().filter(|&s| self.list[s].pop) {
                Some(s) => {
                    self.grown.iter_mut().for_each(|g| g.slot = s);
                    p.slot = s;
                    self.pop = Some(p);
                    self.refresh(s); // its new content and size
                }
                // Its panel was turned off (or it left the bar): gone until it's back (`pin`).
                None => {
                    p.layer.go();
                    self.closing = Some((p, Instant::now()));
                }
            }
        }
    }

    /// The pinned widget's slot, if it has a card.
    fn pinned_slot(&self) -> Option<usize> {
        let id = self.pinned.as_deref()?;
        self.list.iter().position(|e| e.id == id)
    }

    /// The slot of widget `id`'s card.
    pub fn slot_of(&self, id: &str) -> Option<usize> {
        self.list.iter().position(|e| e.id == id)
    }

    /// Hold card `slot`'s panel open at `a` for the quick editor (again after a settings
    /// change: the card may have moved). The pointer then leaves it alone until [`Registry::unpin`].
    /// `card`: it's the card that is being edited: a panel that would grow out of it stays closed.
    /// Returns where the editor goes (screen px): beside the panel (or its place), else beside the card.
    pub fn pin(&mut self, slot: usize, a: Anchor, card: bool) -> RECT {
        self.open_t.stop();
        self.pending = None;
        self.pinned = self.list.get(slot).map(|e| e.id.clone());
        let would = if card && slot < self.count() { self.ent(slot).w.pop(&Room::default()).and_then(|pv| self.origin(&a, &pv)?.window(&a, (pv.w, pv.h))) } else { None };
        if let Some(r) = would {
            self.force_close();
            return quick_rect(&a, r);
        }
        match &mut self.pop {
            Some(p) if p.slot == slot => {
                p.a = a;
                if a.grow.is_none() {
                    p.ungrow(); // another design now
                }
                self.refresh(slot);
            }
            _ => {
                self.force_close();
                self.open(slot, a);
            }
        }
        let beside = self.pop.as_ref().map_or(a.card, |p| {
            p.rect()
        });
        quick_rect(&a, beside)
    }

    /// The quick editor closed: the panel closes as a hovered one would.
    pub fn unpin(&mut self) {
        if self.pinned.take().is_some() {
            self.force_close();
        }
    }

    /// The tray icons' popovers the settings ask for (shown icons in the tray with `hover: "panel"`
    /// or `click: "panel"`; one taken out has its card's), kept alive across changes like the cards.
    /// Nothing shows their card: they start unseen and read what they need when their icon is
    /// hovered (`input`).
    fn sync_hosted(&mut self, s: &Settings) {
        let mut old: Vec<Option<Entry>> = std::mem::take(&mut self.hosted).into_iter().map(Some).collect();
        for &(name, kind) in HOSTED {
            let c = s.tray_system.get(name).cloned().unwrap_or_default();
            let click = on_click(name, s);
            if !c.show || !(c.hover == "panel" || click) || !has_panel(name) || s.taken_out(name).is_some() {
                continue;
            }
            let inst = hosted_inst(name, kind, c);
            let prev = old.iter_mut().find(|e| e.as_ref().is_some_and(|e| e.id == inst.id)).and_then(Option::take);
            let fresh = prev.is_none();
            let Some(mut w) = prev.map(|e| e.w).or_else(|| create(&inst, self.demo)) else { continue };
            w.configure(&inst, s);
            if fresh {
                w.seen(false);
            }
            self.hosted.push(Entry { id: inst.id, kind: kind.into(), place: Place::Tray, card: String::new(), rank: usize::MAX, pop: true, click, sys: Some(name), warned: false, w });
        }
        self.sync_guests(old, s);
    }

    /// Card `e`'s row: its view, or for a tray icon taken out, the icon as the tray draws it; down
    /// a vertical bar, that as a column of cells (stack.rs).
    fn row(&self, e: &Entry) -> WData {
        let d = match e.sys {
            Some(n) => self.glyph(n, &e.kind),
            None => WData { kind: e.kind.clone(), ..e.w.view() },
        };
        match self.col {
            Some((col, icon)) => stack::column(d, col, icon),
            None => d,
        }
    }

    /// Tray icon `name`'s card (ui/widgets/sysicon.slint): its picture and text as the tray has them
    /// (`set_glyphs`), in a slot as wide as the tray's. Nothing to show (w 0) until the tray has
    /// it, or without a tray (--dev-overlay).
    fn glyph(&self, name: &str, kind: &SharedString) -> WData {
        let mut d = match self.glyphs.iter().find(|(n, _)| *n == name) {
            Some((_, g)) => {
                let mut d = data(g.w, &[g.label.as_str()], &[g.size, g.aspect, g.inside as u8 as f32, g.label_w, g.text_l, g.text_w, self.shape]);
                d.img = g.img.clone();
                d
            }
            None => {
                diaglog(&format!("glyph miss: {name}"));
                data(0.0, &[], &[])
            }
        };
        d.kind = kind.clone();
        d
    }

    /// The tray's pictures of its icons taken out onto the bar (tray.rs `take_glyphs`): their cards
    /// redraw, and the docks lay them out again if a width changed.
    pub fn set_glyphs(&mut self, g: Vec<(&'static str, TraySlot)>) {
        diaglog(&format!("set_glyphs: [{}]", g.iter().map(|(n, _)| *n).collect::<Vec<_>>().join(",")));
        self.glyphs = g;
        for i in 0..self.list.len() {
            if self.list[i].sys.is_some() {
                let r = self.row(&self.list[i]);
                self.data.set_row_data(i, r);
            }
        }
        self.relay();
    }

    /// The tray icon card `slot` is, if it's one taken out onto the bar (its clicks, wheel and menu
    /// are the tray's).
    pub fn sys(&self, slot: usize) -> Option<&'static str> {
        self.list.get(slot).and_then(|e| e.sys)
    }

    /// The slot of tray icon `name`'s popover (None: it has none, or it's off).
    pub fn hosted_slot(&self, name: &str) -> Option<usize> {
        self.hosted.iter().position(|e| e.id.strip_prefix("tray:") == Some(name)).map(|j| self.list.len() + j)
    }

    /// Cards, then hosted popovers.
    fn count(&self) -> usize {
        self.list.len() + self.hosted.len()
    }

    fn ent(&self, i: usize) -> &Entry {
        let n = self.list.len();
        if i < n { &self.list[i] } else { &self.hosted[i - n] }
    }

    fn ent_mut(&mut self, i: usize) -> &mut Entry {
        let n = self.list.len();
        if i < n { &mut self.list[i] } else { &mut self.hosted[i - n] }
    }

    /// Give a dock the shared content model.
    pub fn apply(&self, ui: &DockUi) {
        ui.set_wdata(self.data.clone().into());
    }

    /// What the docks lay out (`Dock::set_widgets`).
    pub fn layout(&self) -> &[WLay] {
        &self.lay
    }

    /// The widgets the last [`Registry::sync`] dropped, once: the slot each had, its picture.
    pub fn take_left(&mut self) -> Vec<(usize, WData)> {
        std::mem::take(&mut self.left)
    }

    /// Some card has new data since the last call: its rings and bars glide there.
    pub fn take_came(&mut self) -> bool {
        std::mem::take(&mut self.came)
    }

    /// The layout, once, if it changed since the last call.
    pub fn take_layout(&mut self) -> Option<&[WLay]> {
        std::mem::take(&mut self.lay_new).then_some(&self.lay[..])
    }

    fn relay(&mut self) {
        let lay: Vec<WLay> = self.list.iter().enumerate().map(|(i, e)| WLay { id: e.id.clone(), place: e.place, card: e.card.clone(), w: self.data.row_data(i).map_or(0.0, |d| self.length(&d)), rank: e.rank, edge: self.data.row_data(i).is_some_and(|d| d.kind == "desktop" && d.n.row_data(0) == Some(0.0)) }).collect();
        if lay != self.lay {
            self.lay = lay;
            self.lay_new = true;
        }
    }

    /// How much of the bar card `d` takes along it: its width; down a vertical bar its column's
    /// height, or the bar's thickness for a card that keeps its own view (media's cover: as wide as
    /// it says, as high as a horizontal bar).
    fn length(&self, d: &WData) -> f32 {
        match self.col {
            Some((col, _)) if d.w > 0.0 && d.kind != "stack" => col + 2.0 * COL_PAD,
            _ => d.w,
        }
    }

    /// Widget `i` changed: its row, the layout if its width changed, its open popover. (A hosted
    /// one has no row, a tray icon taken out shows the tray's picture: only its popover.)
    fn refresh(&mut self, i: usize) {
        // The data its clicked panel was waiting for.
        if let Some((s, a, t)) = self.wait.filter(|w| w.0 == i) {
            if t.elapsed() < WAIT {
                self.open(s, a);
            }
            if self.pop.is_some() || t.elapsed() >= WAIT {
                self.wait = None;
            }
        }
        if i < self.list.len() && self.list[i].sys.is_none() {
            let v = self.row(&self.list[i]);
            let wide = self.lay.get(i).is_some_and(|l| l.w != self.length(&v));
            // Told only if it's another: the views would all be worked out, and drawn, again.
            let same = |a: &WData, b: &WData| (&a.kind, a.w, &a.img) == (&b.kind, b.w, &b.img) && a.live.iter().eq(b.live.iter()) && (a.s.row_count(), a.n.row_count()) == (b.s.row_count(), b.n.row_count());
            match self.data.row_data(i).filter(|was| same(was, &v)) {
                // Only the text or the number that is another: the rest of the view stays as it was.
                Some(was) => self.came |= fill(&was.s, &v.s) | fill(&was.n, &v.n),
                None => {
                    self.data.set_row_data(i, v);
                    self.came = true;
                }
            }
            if wide {
                self.relay();
            }
        }
        if self.pop.as_ref().is_some_and(|p| p.slot == i) {
            let gone = self.pinned.is_none() && self.no_card(i);
            let room = &self.pop.as_ref().unwrap().room;
            match self.ent(i).w.pop(room).filter(|_| !gone) {
                Some(pv) => {
                    let kind = self.ent(i).kind.clone();
                    self.pop.as_mut().unwrap().set(pv, kind);
                }
                None => self.force_close(), // nothing left to show
            }
        }
        self.guest_changed(i);
        if i < self.list.len()
            && let Some(fi) = self.floats.iter().position(|f| f.id == self.list[i].id)
        {
            let kind = self.list[i].kind.clone();
            let pv = self.list[i].w.pop(&self.floats[fi].room);
            match pv {
                Some(pv) => self.floats[fi].set(pv, kind),
                None => self.float_close(fi),
            }
        }
    }

    pub fn on_event(&mut self, ev: &Event) {
        for i in 0..self.count() {
            if self.ent_mut(i).w.on_event(ev) {
                self.refresh(i);
            }
        }
        // Monitors came, went or were rescaled: each floating panel finds its monitor again.
        if matches!(ev, Event::Displays) {
            for f in &mut self.floats {
                f.locate();
            }
            self.refresh_floats();
        }
    }

    /// Some widget hears Space (keyhook.rs takes it only then).
    pub fn hears_space(&self) -> bool {
        self.list.iter().chain(&self.hosted).any(|e| e.w.hears_space())
    }

    /// Space was pressed: the widget that hears it acts.
    pub fn space(&mut self) {
        for i in 0..self.count() {
            if self.ent(i).w.hears_space() && self.ent_mut(i).w.space() {
                self.refresh(i);
            }
        }
    }

    pub fn next_wake(&self) -> Option<Instant> {
        self.list.iter().chain(&self.hosted).filter_map(|e| e.w.next_wake()).min()
    }

    /// Wake the widgets that are due (all that have a wake with `all`: the clock jumped).
    pub fn wake_due(&mut self, now: Instant, all: bool) {
        for i in 0..self.count() {
            let e = self.ent_mut(i);
            if !e.w.next_wake().is_some_and(|t| all || t <= now) {
                continue;
            }
            let changed = e.w.on_wake();
            // Still due: the loop would spin at 100 % (an `Inbox` not `take`n?). Say so once.
            if !e.warned && e.w.next_wake().is_some_and(|t| t <= now) {
                e.warned = true;
                eprintln!("widget {} ({}): next_wake() is still due after on_wake(): the loop spins", e.id, e.kind);
            }
            if changed {
                self.refresh(i);
            }
        }
    }

    /// Some dock is visible (false: every dock is hidden for a fullscreen app).
    pub fn set_seen(&mut self, on: bool) {
        if self.seen != Some(on) {
            self.seen = Some(on);
            // A tray icon's widget is never seen (`sync`).
            for e in self.list.iter_mut().filter(|e| e.sys.is_none()) {
                e.w.seen(on);
            }
            if !on {
                self.close();
            }
            // Floating panels go with the bar over a fullscreen app, and come back with it.
            for f in &self.floats {
                f.layer.show(on);
                if on {
                    f.layer.set_topmost(f.pinned);
                }
            }
        }
    }

    /// The pointer on dock `dock`: over card `slot` (None: over none of them), anchored at `a`.
    pub fn input(&mut self, dock: HWND, slot: Option<usize>, a: Option<Anchor>, ev: WIn) {
        let target = slot.map(|s| (dock, s));
        let held = self.held();
        if target != self.hover {
            // The card of a clicked panel still up keeps reading what the panel shows.
            if let Some((_, old)) = self.hover.take()
                && old < self.count()
                && !(held && self.pop.as_ref().is_some_and(|p| p.slot == old))
            {
                self.card_left(old);
            }
            self.hover = target;
            self.open_t.stop();
            self.pending = None;
            match (slot, a) {
                (Some(s), Some(a)) if self.pop.as_ref().is_some_and(|p| p.slot == s) => {
                    self.close_t.stop();
                    self.pop.as_mut().unwrap().a = a;
                }
                // One its click opened stays: hovering others opens nothing.
                _ if held => {}
                // Its panel floats: nothing on hover (any other popover closes).
                (Some(s), Some(_)) if self.floating(s) => self.close(),
                // One opened by its click: nothing on hover (any other popover closes).
                (Some(s), Some(_)) if s < self.count() && self.ent(s).click => self.close(),
                (Some(s), Some(a)) => {
                    self.close();
                    self.pending = Some((s, a));
                    let f = self.flags.clone();
                    self.open_t.start(TimerMode::SingleShot, Duration::from_millis(OPEN_MS), move || f.open.set(true));
                }
                _ => self.close_later(),
            }
        }
        let Some(s) = slot.filter(|&s| s < self.count()) else { return };
        // A button of the card's own (media's): its click is its own, and leaves a clicked panel up.
        let button = matches!(ev, WIn::Down(Button::Left, x, y) | WIn::Up(Button::Left, x, y) if self.ent(s).w.button_at(x, y));
        if button && self.ent(s).click {
            self.press = None;
        } else if let WIn::Down(..) = ev {
            // A right click (the widget's menu) hides the popover until the pointer
            // leaves; so does a left click (it opens something: Windows' calendar, a player...).
            // On a card whose click opens its panel, a left click then opens it, unless it was open.
            let own = self.pop.as_ref().is_some_and(|p| p.slot == s);
            self.press = Some((s, own));
            self.open_t.stop();
            (self.pending, self.wait) = (None, None);
            if own || !self.grown_up() {
                self.close();
            }
        } else if let WIn::Up(..) = ev
            && self.grown_up()
            && self.pop.as_ref().is_some_and(|p| p.slot != s)
        {
            // Another's grown bubble: closed on letting go, or the cards would move under the press.
            self.close();
        }
        if let (WIn::Up(Button::Left, ..), Some(a)) = (ev, a)
            && self.press.take() == Some((s, false))
            && self.ent(s).click
        {
            self.open_clicked(s, a);
        }
        // A click on the card of a floating panel brings the panel to the front.
        if let WIn::Up(Button::Left, ..) = ev
            && let Some(f) = self.floats.iter().find(|f| s < self.list.len() && f.id == self.list[s].id)
        {
            f.layer.set_topmost(f.pinned);
        }
        // A hosted widget has no card to click, a tray icon taken out has the tray's clicks: they only
        // hear that the icon is hovered (a Move) and left (the Leave above).
        // A card whose click opens its panel doesn't hear that click (its own action is replaced).
        let card = (s < self.list.len() && self.list[s].sys.is_none() && (button || !(self.list[s].click && matches!(ev, WIn::Down(Button::Left, ..) | WIn::Up(Button::Left, ..))))) || matches!(ev, WIn::Move(..));
        if card && !matches!(ev, WIn::Leave) && self.ent_mut(s).w.input(ev) {
            self.refresh(s);
        }
    }

    /// A click on tray icon `slot` (its hosted popover) whose click opens its panel: open it at `a`,
    /// unless its press closed it ([`Registry::pressed`]).
    pub fn toggle(&mut self, slot: usize, a: Anchor) {
        if self.press.take() != Some((slot, true)) && slot < self.count() {
            self.open_clicked(slot, a);
        }
    }

    /// A press on the bar off the cards: a clicked panel closes (the press may be on its own tray
    /// icon, whose click then leaves it closed).
    pub fn pressed(&mut self) {
        self.wait = None;
        self.press = self.pop.as_ref().map(|p| (p.slot, true));
        if self.held() {
            self.close();
        }
    }

    /// The open panel was opened by a click: it stays when the pointer leaves, until another click
    /// or Esc (app.rs).
    pub fn held(&self) -> bool {
        self.pinned.is_none() && self.pop.as_ref().is_some_and(|p| p.slot < self.count() && self.ent(p.slot).click)
    }

    pub fn is_open(&self) -> bool {
        self.pop.is_some()
    }

    /// The open panel is a grown bubble: the others stand aside for it.
    pub fn grown_up(&self) -> bool {
        self.pinned.is_none() && self.pop.as_ref().is_some_and(|p| p.grow.is_some())
    }

    /// A bubble is on its way to its panel, or back.
    pub fn growing(&self) -> bool {
        self.grown.iter().any(|g| g.moving())
    }

    /// The grown bubbles a frame further (the docks' step comes next, with [`Registry::grown`]).
    pub fn grow(&mut self, now: Instant) {
        self.grown.retain(|g| !g.gone());
        for g in &mut self.grown {
            let up = self.pop.as_ref().filter(|p| p.slot == g.slot && p.grow.is_some());
            if let Some(p) = up {
                g.ends = (p.rect().left, p.rect().right);
            }
            g.head(up.is_some() as u8 as f32);
            g.step(now);
        }
    }

    /// Dock `dock`'s bubbles grown into their panels: whose, the panel's ends on screen, how far.
    pub fn grown(&self, dock: HWND) -> impl Iterator<Item = (usize, (i32, i32), f32)> + Clone + '_ {
        self.grown.iter().filter(move |g| g.dock == dock && g.t() != 0.0).map(|g| (g.slot, g.ends, g.t()))
    }

    /// After dock `d`'s step: where the grown bubbles are now, and where they rest (an app that
    /// opens moves them: the panel goes along).
    pub fn follow(&mut self, d: &crate::bar::dock::Dock) {
        let mut hole = None;
        for g in self.grown.iter_mut().filter(|g| g.dock == d.hwnd()) {
            // Over the panel the pointer is the panel's, though the bar's window is on top.
            hole = self.pop.as_ref().filter(|p| p.slot == g.slot && g.open()).map(Pop::rect).or(hole);
            let Some((now, rest)) = d.bubble(g.slot) else { continue };
            g.bubble = now;
            if let Some(p) = self.pop.as_mut().filter(|p| p.slot == g.slot)
                && let Some(o) = &mut p.grow
                && o.rect != rest
            {
                o.rect = rest;
                p.place();
            }
        }
        d.layer.hole(hole);
    }

    /// Another app's window came to the front: a clicked panel closes, as Windows' flyouts.
    pub fn foreground(&mut self) {
        if self.held() && self.pop.as_ref().is_some_and(|p| p.born.elapsed() > SETTLE) {
            self.close();
        }
    }

    /// Open `slot`'s panel from its click; what it shows may still have to come (`wait`).
    fn open_clicked(&mut self, slot: usize, a: Anchor) {
        // The quick editor says what shows.
        if self.pinned.is_some() {
            return;
        }
        // Without a hover before (a tray icon, touch): it reads what its panel shows from now on.
        if self.hover.is_none_or(|h| h.1 != slot) && self.ent_mut(slot).w.input(WIn::Move(-1.0, -1.0)) {
            self.refresh(slot);
        }
        self.open(slot, a);
        if self.pop.is_none() && !self.floating(slot) && !self.no_card(slot) {
            self.wait = Some((slot, a, Instant::now()));
        }
    }

    /// The pointer left card `slot`: its widget hears it.
    fn card_left(&mut self, slot: usize) {
        if slot < self.count() && self.ent_mut(slot).w.input(WIn::Leave) {
            self.refresh(slot);
        }
    }

    /// The instance id of widget `slot`, for its context menu.
    pub fn id(&self, slot: usize) -> Option<&str> {
        self.list.get(slot).map(|e| e.id.as_str())
    }

    /// Is `h` the open popover's window, or a floating panel's?
    pub fn owns(&self, h: HWND) -> bool {
        self.pop.as_ref().is_some_and(|p| p.layer.hwnd == h) || self.floats.iter().any(|f| f.layer.hwnd == h)
    }

    /// Input on the popover's window (or a floating panel's: `h`).
    pub fn pop_msg(&mut self, h: HWND, m: Msg) {
        if let Some(i) = self.floats.iter().position(|f| f.layer.hwnd == h) {
            if let Msg::Down(..) = m {
                self.pressed(); // elsewhere, for a clicked panel
            }
            return self.float_msg(i, m);
        }
        let Some(p) = &self.pop else { return };
        let (k, slot) = (p.a.scale, p.slot);
        p.layer.forward(m, k); // Slint sees it too (TouchArea hover visuals)
        let (ox, oy) = p.inset();
        // A click on a control of the panel isn't one on the bubble it covers.
        match m {
            Msg::Down(_, x, y) => {
                let free = self.free(x, y);
                self.pop.as_mut().unwrap().free = free;
            }
            Msg::Up(_, x, y) if !(p.free && self.free(x, y)) => self.acts.borrow_mut().retain(|a| a.0 != "grow:close"),
            _ => {}
        }
        let at = |x: i32, y: i32| (x as f32 / k - ox - POP_PAD_X, y as f32 / k - oy - POP_PAD_Y);
        let ev = match m {
            Msg::Move(x, y) => {
                self.close_t.stop();
                let (x, y) = at(x, y);
                WIn::Move(x, y)
            }
            Msg::Leave => {
                if self.hover.is_none() {
                    self.close_later();
                }
                WIn::Leave
            }
            Msg::Down(b, x, y) => {
                let (x, y) = at(x, y);
                WIn::Down(b, x, y)
            }
            Msg::Up(b, x, y) => {
                let (x, y) = at(x, y);
                WIn::Up(b, x, y)
            }
            Msg::Wheel(d, x, y) => {
                let (x, y) = at(x, y);
                WIn::Wheel(d, x, y)
            }
            _ => return self.pop_actions(),
        };
        if self.ent_mut(slot).w.pop_input(ev) {
            self.refresh(slot);
        }
        self.pop_actions(); // what `forward` made Slint fire
    }

    /// (x, y) of the open panel's window (physical px) is where its bubble was, and on none of the
    /// widget's controls: a click there closes it, as one on the bubble opened it.
    fn free(&self, x: i32, y: i32) -> bool {
        let Some((p, o)) = self.pop.as_ref().and_then(|p| Some((p, p.grow?))) else { return false };
        let (sx, sy, k, (ox, oy)) = (p.layer.pos.x + x, p.layer.pos.y + y, p.a.scale, p.inset());
        (o.rect.left..o.rect.right).contains(&sx)
            && (o.rect.top..o.rect.bottom).contains(&sy)
            && self.ent(p.slot).w.pop_grab(x as f32 / k - ox - POP_PAD_X, y as f32 / k - oy - POP_PAD_Y)
    }

    /// Hand the queued popover actions to its widget; with no popover open they are dropped.
    fn pop_actions(&mut self) {
        let acts = std::mem::take(&mut *self.acts.borrow_mut());
        let Some(slot) = self.pop.as_ref().map(|p| p.slot) else { return };
        for (id, v) in acts {
            if id == "float:detach" {
                self.detach();
                return; // the rest go nowhere: it's a floating panel now
            }
            if id == "grow:close" {
                self.close();
                return;
            }
            // An action may close it (its `pop()` gave None): the rest go nowhere.
            if self.pop.as_ref().is_some_and(|p| p.slot == slot) && self.ent_mut(slot).w.pop_action(&id, v) {
                self.refresh(slot);
            }
        }
    }

    /// After Slint's timers ran: open / close what they flagged, draw the popover.
    pub fn frame(&mut self) {
        self.pop_actions();
        if self.flags.open.take()
            && let Some((s, a)) = self.pending.take()
            && self.pinned.is_none()
            && self.hover.is_some_and(|h| h.1 == s)
        {
            self.open(s, a);
        }
        if self.flags.close.take() && self.hover.is_none_or(|h| self.pop.as_ref().is_some_and(|p| p.slot != h.1)) {
            self.close();
        }
        crate::bar::arrange::set_panel(self.held());
        for p in self.pop.iter_mut().chain(self.closing.as_mut().map(|c| &mut c.0)) {
            if let Some(o) = p.grow
                && let Some(g) = self.grown.iter().find(|g| g.slot == p.slot)
            {
                // Another on its way moves this one's bubble: its panel and its window go along.
                let (mut to, dx) = (p.rect(), g.bubble.left - o.rect.left);
                (to.left, to.right) = (to.left + dx, to.right + dx);
                let x = grow::slack(p.rect(), o.rect, &p.a).left + dx;
                if x != p.layer.pos.x {
                    p.layer.place(POINT { x, ..p.layer.pos }, p.layer.size, p.a.scale);
                }
                p.layer.melt = vec![grow::shape(&p.ui, &o, &p.a, (p.layer.pos, to), g)];
            }
            let h = p.size.1 + 2.0 * POP_PAD_Y;
            if let Some(q) = &mut p.pour {
                p.layer.cast = Some(q.cast(h, q.dt, p.a.scale));
            }
        }
        if let Some(p) = &mut self.pop {
            p.layer.render();
            p.fresh = false;
        }
        if self.closing.as_ref().is_some_and(|(p, _)| if let Some(q) = &p.pour { q.g.gone() } else if p.grow.is_some() { !self.grown.iter().any(|g| g.slot == p.slot && !g.gone()) } else { !p.layer.passing() }) {
            self.closing = None;
        }
        if let Some((p, _)) = &mut self.closing {
            p.layer.render();
        }
        self.float_actions();
        for f in &mut self.floats {
            f.layer.render();
        }
        self.floats_closing.retain(|f| f.layer.passing());
        for f in &mut self.floats_closing {
            f.layer.render();
        }
    }

    /// The refresh rate to animate the popover and the floating panels at while they fade in or
    /// out or animate (None: still). A panel that animates by itself (`pop_fps`) asks for less.
    pub fn animating(&self) -> Option<u32> {
        let cap = |slot: usize, hz: u32| match (slot < self.count()).then(|| self.ent(slot).w.pop_fps()).flatten() {
            Some(f) => hz.min(f.max(1)),
            None => hz,
        };
        let mut hz: Option<u32> = None;
        let mut add = |h: u32| hz = Some(hz.map_or(h, |x| x.max(h)));
        if let Some(p) = &self.pop {
            if p.fresh || p.layer.passing() || p.pour.as_ref().is_some_and(|q| q.moving(p.size.1 + 2.0 * POP_PAD_Y)) {
                add(p.a.hz);
            } else if p.layer.win.has_active_animations() {
                add(cap(p.slot, p.a.hz));
            }
        }
        if let Some((p, _)) = &self.closing {
            add(p.a.hz);
        }
        if let Some(g) = self.grown.iter().find(|g| g.moving()) {
            add(g.hz);
        }
        for f in &self.floats {
            if f.layer.passing() {
                add(f.hz);
            } else if f.layer.win.has_active_animations() {
                add(self.slot_of(&f.id).map_or(f.hz, |s| cap(s, f.hz)));
            }
        }
        for f in &self.floats_closing {
            add(f.hz);
        }
        hz
    }

    /// The bubble a panel `pv` of the card at `a` grows out of (None: it opens over the bar).
    fn origin(&self, a: &Anchor, pv: &PopView) -> Option<grow::Origin> {
        a.grow.filter(|o| !self.flat && (cfg!(test) || crate::bar::arrange::animations()) && o.window(a, (pv.w, pv.h)).is_some())
    }

    fn open(&mut self, slot: usize, a: Anchor) {
        // The quick editor holds another one open: the pointer opens nothing meanwhile.
        if self.pinned.is_some() && self.pinned_slot() != Some(slot) {
            return;
        }
        // Its panel floats on the desktop already, or its card left the bar while it was about to open.
        if self.floating(slot) || (self.pinned.is_none() && self.no_card(slot)) {
            return;
        }
        let room = Room::default();
        let Some(pv) = self.ent(slot).w.pop(&room).filter(|_| self.ent(slot).pop) else { return };
        self.acts.borrow_mut().clear(); // a closed popover's leftovers
        let grow = self.origin(&a, &pv);
        let size = (pv.w + 2.0 * POP_PAD_X, pv.h + 2.0 * POP_PAD_Y);
        let a = Anchor { pour: a.pour.filter(|(_, o)| grow.is_none() && !self.flat && pour::room(o, &a.at()).is_some_and(|r| size.0 <= r.0 && size.1 <= r.1)), ..a };
        // It was still on its way back: it turns round with the same window.
        let back = self.closing.take_if(|(p, _)| p.slot == slot && ((grow.is_some() && p.grow.is_some()) || p.pour.as_ref().zip(a.pour).is_some_and(|(q, o)| q.dock == o.1.dock)));
        let mut p = match back {
            Some((p, _)) => Pop { a, room, born: Instant::now(), grow, ..p },
            None => {
                let (ui, win) = platform::create(|| WidgetPop::new().unwrap());
                crate::ui::panel(&ui);
                ui.show().unwrap();
                ui.set_accent(self.accent);
                let q = self.acts.clone();
                ui.on_action(move |id, v| q.borrow_mut().push((id, v)));
                let gap = if self.flat { POP_GAP_FLAT } else { POP_GAP };
                if let Some(o) = grow.as_ref().or(a.pour.as_ref().map(|p| &p.1)) {
                    grow::dress(&ui, o, &a);
                }
                let mut layer = layer(win);
                layer.whole = true;
                Pop { slot, ui, layer, a, room, fresh: true, born: Instant::now(), gap, size: (0.0, 0.0), grow, pour: None, free: false }
            }
        };
        if let Some(q) = &mut p.pour {
            q.g.head(1.0);
        }
        p.set(pv, self.ent(slot).kind.clone());
        match grow {
            // Behind the bar, whose card stays on top.
            Some(o) => {
                p.layer.show_under(o.dock);
                if !self.grown.iter().any(|g| g.slot == slot) {
                    self.grown.push(grow::Grown::new(slot, &o, a.hz));
                }
            }
            None => match a.pour {
                Some((_, o)) => p.layer.show_under(o.dock),
                None => {
                    p.layer.come(p.a.edge, 8.0);
                    p.layer.show(true);
                }
            },
        }
        self.pop = Some(p);
    }

    /// Close the popover (also when the docks are rebuilt: its anchor is gone), unless the quick
    /// editor holds it open ([`Registry::pin`]).
    pub fn close(&mut self) {
        if self.pinned.is_none() {
            self.force_close();
        }
    }

    /// Close the popover, pinned or not.
    fn force_close(&mut self) {
        self.close_t.stop();
        let held = self.held();
        if let Some(mut p) = self.pop.take() {
            // `frame` drops it once it's back in its island or its bubble, or has faded out.
            if let Some(q) = &mut p.pour {
                q.g.head(0.0);
            } else if p.grow.is_none() {
                p.layer.go();
            }
            let slot = p.slot;
            self.closing = Some((p, Instant::now()));
            self.pop_left(slot);
            // The pointer left its card long ago: it hears it now (`input`).
            if held && self.hover.is_none_or(|h| h.1 != slot) {
                self.card_left(slot);
            }
        }
    }

    /// Slot `slot`'s panel went away, maybe under the pointer: its widget hears the pointer leave
    /// (no window is left to say so). Else it stayed "hovered": the player's took every Space.
    fn pop_left(&mut self, slot: usize) {
        if slot < self.count() && self.ent_mut(slot).w.pop_input(WIn::Leave) {
            self.refresh(slot);
        }
    }

    fn close_later(&mut self) {
        if self.pop.is_some() && !self.held() {
            let f = self.flags.clone();
            self.close_t.start(TimerMode::SingleShot, Duration::from_millis(CLOSE_MS), move || f.close.set(true));
        }
    }
}

/// A popover's window (in the tests, one drawn in memory only).
fn layer(win: Rc<MinimalSoftwareWindow>) -> Layered {
    #[cfg(test)]
    return Layered::headless(win);
    #[cfg(not(test))]
    Layered::new(win)
}

/* ---------------- floating panels ---------------- */

impl Registry {
    /// Card `slot`'s panel floats on the desktop.
    fn floating(&self, slot: usize) -> bool {
        slot < self.list.len() && self.floats.iter().any(|f| f.id == self.list[slot].id)
    }

    /// Card `slot` left the bar (Privacy once nothing uses the microphone, even while the pointer
    /// was on it): its panel neither opens nor stays, with nothing on the bar to hover. Not a tray
    /// icon's (no card of its own).
    fn no_card(&self, slot: usize) -> bool {
        slot < self.list.len() && self.list[slot].sys.is_none() && self.data.row_data(slot).is_some_and(|d| d.w <= 0.0)
    }

    /// The open popover becomes a floating panel where it is (its `float:detach`): the same window,
    /// now with its pin and ×, until that × puts it back on the bar.
    fn detach(&mut self) {
        // Only a card's (a tray icon's panel has no card to come back to), not one the quick editor holds.
        let Some(slot) = self.pop.as_ref().map(|p| p.slot).filter(|&s| s < self.list.len() && self.list[s].sys.is_none() && self.pinned.is_none()) else { return };
        let Some(mut p) = self.pop.take() else { return };
        // Out of its bubble, which closes without it: the window is the panel alone.
        let mut at = POINT { x: p.layer.pos.x, y: p.layer.pos.y + p.layer.size.cy };
        if p.grow.is_some() {
            let (x, y) = p.inset();
            at = POINT { x: at.x + (x * p.a.scale) as i32, y: p.layer.pos.y + ((y + p.size.1 + 2.0 * POP_PAD_Y) * p.a.scale) as i32 };
            p.ungrow();
            p.layer.show(true);
        }
        let Pop { ui, layer, a, room, .. } = p;
        self.open_t.stop();
        self.close_t.stop();
        self.pending = None;
        if self.list[slot].click && self.hover.is_none_or(|h| h.1 != slot) {
            self.card_left(slot); // as `force_close`
        }
        let id = self.list[slot].id.clone();
        let (q, fid) = (self.facts.clone(), id.clone());
        ui.on_action(move |act, v| q.borrow_mut().push((fid.clone(), act, v)));
        ui.set_floating(true);
        ui.set_pinned(true);
        let mut f = Float { id, ui, layer, room, at, mon: a.mon, work: work_area(a.mon), k: a.scale, hz: a.hz, pinned: true, press: None };
        f.locate();
        self.list[slot].w.set_float(true);
        self.floats.push(f);
        self.refresh(slot); // its pin and × instead of the detach button
        self.save_floats();
    }

    /// A panel that was floating when Z LAG Dock stopped (state.json), floating again.
    fn float_open(&mut self, slot: usize, spot: WidgetFloat) {
        let (ui, win) = platform::create(|| WidgetPop::new().unwrap());
        crate::ui::panel(&ui);
        ui.show().unwrap();
        ui.set_accent(self.accent);
        ui.set_floating(true);
        ui.set_pinned(spot.pinned);
        let (id, kind) = (self.list[slot].id.clone(), self.list[slot].kind.clone());
        let (q, fid) = (self.facts.clone(), id.clone());
        ui.on_action(move |act, v| q.borrow_mut().push((fid.clone(), act, v)));
        let zero = RECT::default();
        let mut f = Float { id, ui, layer: Layered::new(win), room: Room::default(), at: POINT { x: spot.x, y: spot.y }, mon: zero, work: zero, k: 1.0, hz: 60, pinned: spot.pinned, press: None };
        f.locate();
        self.list[slot].w.set_float(true);
        let Some(pv) = self.list[slot].w.pop(&f.room) else {
            self.list[slot].w.set_float(false);
            return;
        };
        f.set(pv, kind);
        f.layer.come(Position::Bottom, 0.0);
        f.layer.show(self.seen != Some(false));
        f.layer.set_topmost(f.pinned);
        self.floats.push(f);
    }

    /// After a settings change: floating panels whose widget left the bar (or whose panel was
    /// turned off) go back; the rest take the new options and look. At startup, the ones that were
    /// floating float again.
    fn sync_floats(&mut self) {
        let card = |r: &Registry, id: &str| r.list.iter().position(|e| e.id == id).filter(|&s| r.list[s].pop && r.list[s].sys.is_none());
        let mut gone = false;
        let mut i = 0;
        while i < self.floats.len() {
            if card(self, &self.floats[i].id).is_some() {
                i += 1;
                continue;
            }
            let mut f = self.floats.remove(i);
            f.layer.go();
            if let Some(s) = self.slot_of(&f.id) {
                self.list[s].w.set_float(false);
                self.pop_left(s);
            }
            self.floats_closing.push(f);
            gone = true;
        }
        if !std::mem::replace(&mut self.restored, true) {
            for (id, spot) in cfg::load_state().widget_floats {
                if let Some(slot) = card(self, &id) {
                    self.float_open(slot, spot);
                }
            }
        }
        for f in &self.floats {
            crate::ui::panel(&f.ui);
            f.ui.set_accent(self.accent);
        }
        self.refresh_floats();
        if gone {
            self.save_floats();
        }
    }

    /// Every floating panel's content again.
    fn refresh_floats(&mut self) {
        let slots: Vec<usize> = self.floats.iter().filter_map(|f| self.slot_of(&f.id)).collect();
        for s in slots {
            self.refresh(s);
        }
    }

    /// Its ×: the panel goes back to the bar (it fades out here; its card's hover opens it again).
    fn float_close(&mut self, i: usize) {
        let mut f = self.floats.remove(i);
        f.layer.go();
        let slot = self.slot_of(&f.id);
        self.floats_closing.push(f);
        self.save_floats();
        if let Some(s) = slot {
            self.list[s].w.set_float(false);
            self.pop_left(s);
            self.refresh(s);
        }
    }

    /// Where the floating panels are, for the next start.
    fn save_floats(&self) {
        let floats = self.floats.iter().map(|f| (f.id.clone(), WidgetFloat { x: f.at.x, y: f.at.y, pinned: f.pinned })).collect();
        // ponytail: sync write on the UI thread, a few bytes once per drop / pin / close
        _ = cfg::update_state(|st| st.widget_floats = floats);
    }

    /// Input on floating panel `i`: a press off its controls that moves drags it; the rest is its
    /// widget's, as on the popover.
    fn float_msg(&mut self, i: usize, m: Msg) {
        let Some(slot) = self.slot_of(&self.floats[i].id) else { return };
        let k = self.floats[i].k;
        self.floats[i].layer.forward(m, k); // Slint sees it too (its buttons' hover, their clicks)
        let at = |x: i32, y: i32| (x as f32 / k - POP_PAD_X, y as f32 / k - POP_PAD_Y);
        let ev = match m {
            Msg::Move(x, y) => {
                let f = &mut self.floats[i];
                if let Some((c0, a0, moved)) = f.press {
                    let c = cursor();
                    let (dx, dy) = (c.x - c0.x, c.y - c0.y);
                    if moved || dx.abs().max(dy.abs()) as f32 > DRAG_SLOP * k {
                        f.press = Some((c0, a0, true));
                        f.at = POINT { x: a0.x + dx, y: a0.y + dy };
                        let mon = f.mon;
                        if !inside(&mon, POINT { x: f.at.x + 8, y: f.at.y - 8 }) {
                            f.locate();
                        }
                        let size = f.layer.size;
                        f.place(size);
                        // Onto a monitor with another scale: drawn again at its size.
                        let moved_mon = f.mon != mon;
                        if moved_mon {
                            self.refresh(slot);
                        }
                        return;
                    }
                }
                let (x, y) = at(x, y);
                WIn::Move(x, y)
            }
            Msg::Leave => WIn::Leave,
            Msg::Down(b, x, y) => {
                let (x, y) = at(x, y);
                let grab = b == Button::Left && self.list[slot].w.pop_grab(x, y);
                let f = &mut self.floats[i];
                // It never activates: a press brings an unpinned one forward itself.
                if !f.pinned {
                    f.layer.to_front();
                }
                f.press = grab.then(|| (cursor(), f.at, false));
                WIn::Down(b, x, y)
            }
            Msg::Up(b, x, y) => {
                if b == Button::Left && matches!(self.floats[i].press.take(), Some((_, _, true))) {
                    self.save_floats(); // dropped: not a click
                    return;
                }
                let (x, y) = at(x, y);
                WIn::Up(b, x, y)
            }
            Msg::Wheel(d, x, y) => {
                let (x, y) = at(x, y);
                WIn::Wheel(d, x, y)
            }
            _ => return self.float_actions(),
        };
        if self.list[slot].w.pop_input(ev) {
            self.refresh(slot);
        }
        self.float_actions(); // what `forward` made Slint fire
    }

    /// The floating panels' Slint actions: their pin and × here, the rest to their widget.
    fn float_actions(&mut self) {
        let acts = std::mem::take(&mut *self.facts.borrow_mut());
        for (id, act, v) in acts {
            let Some(i) = self.floats.iter().position(|f| f.id == id) else { continue };
            match act.as_str() {
                "float:pin" => {
                    let f = &mut self.floats[i];
                    f.pinned = !f.pinned;
                    f.layer.set_topmost(f.pinned);
                    f.ui.set_pinned(f.pinned);
                    self.save_floats();
                }
                "float:close" => self.float_close(i),
                _ => {
                    if let Some(s) = self.slot_of(&id)
                        && self.list[s].w.pop_action(&act, v)
                    {
                        self.refresh(s);
                    }
                }
            }
        }
    }
}

impl Float {
    /// Find the monitor it's on (its bottom-left corner, a little inside; the nearest one if it's
    /// on none): its work area, scale and refresh rate.
    fn locate(&mut self) {
        let p = POINT { x: self.at.x + 8, y: self.at.y - 8 };
        let mons = crate::bar::dock::monitors();
        let far = |r: &RECT| {
            let dx = (r.left - p.x).max(p.x - r.right + 1).max(0) as i64;
            let dy = (r.top - p.y).max(p.y - r.bottom + 1).max(0) as i64;
            dx * dx + dy * dy
        };
        if let Some(m) = mons.iter().find(|m| inside(&m.rect, p)).or_else(|| mons.iter().min_by_key(|m| far(&m.rect))) {
            (self.mon, self.work, self.k, self.hz) = (m.rect, work_area(m.rect), m.scale, m.hz);
        }
    }

    /// New content: sized from it, its bottom-left corner kept.
    fn set(&mut self, pv: PopView, kind: SharedString) {
        self.ui.set_d(WData { kind, ..pv.d });
        self.ui.set_clock_at(platform::tick_ms());
        let k = self.k;
        self.place(SIZE { cx: ((pv.w + 2.0 * POP_PAD_X) * k).round() as i32, cy: ((pv.h + 2.0 * POP_PAD_Y) * k).round() as i32 });
    }

    /// At `at` with `size`, all of it inside its monitor's work area.
    fn place(&mut self, size: SIZE) {
        let w = self.work;
        if w.right > w.left {
            self.at.x = self.at.x.min(w.right - size.cx).max(w.left);
            self.at.y = self.at.y.max(w.top + size.cy).min(w.bottom);
        }
        self.layer.place(POINT { x: self.at.x, y: self.at.y - size.cy }, size, self.k);
    }
}

fn inside(r: &RECT, p: POINT) -> bool {
    p.x >= r.left && p.x < r.right && p.y >= r.top && p.y < r.bottom
}

/// The pointer, screen px.
fn cursor() -> POINT {
    let mut p = POINT::default();
    unsafe { _ = GetCursorPos(&mut p) };
    p
}

impl Pours for Registry {
    fn each(&mut self, f: &mut dyn FnMut(Seg, &mut Pour, POINT, f32)) {
        for p in self.pop.iter_mut().filter(|p| !p.fresh).chain(self.closing.as_mut().map(|c| &mut c.0)) {
            if let (Some((seg, _)), Some(q)) = (p.a.pour, &mut p.pour) {
                f(seg, q, p.layer.pos, p.a.scale);
            }
        }
    }
}

impl Pop {
    /// New content: size from it, centred over the card (below it on a top dock), inside the
    /// monitor's work area both ways: a panel that grew wide (widgets/cols.rs) slides away from the
    /// edge it would cross; one taller than the room above (below) the card stops at the far edge of
    /// the work area, over the card, rather than off screen.
    fn set(&mut self, pv: PopView, kind: SharedString) {
        self.ui.set_d(WData { kind, ..pv.d });
        self.ui.set_clock_at(platform::tick_ms());
        self.size = (pv.w, pv.h);
        self.place();
    }

    /// No longer out of its bubble or its island: an ordinary panel (its bubble goes back, [`Registry::grow`]).
    fn ungrow(&mut self) {
        (self.grow, self.pour) = (None, None);
        if self.ui.get_grow() {
            self.ui.set_grow(false);
            self.ui.set_poured(false);
            self.layer.melt.clear();
            self.layer.cast = None;
            self.ui.global::<crate::ui::Panel>().set_rim(0.0);
            crate::ui::panel(&self.ui);
        }
    }

    /// The panel on screen: its window, less the room it bounces in.
    fn rect(&self) -> RECT {
        let (pos, size) = (self.layer.pos, self.layer.size);
        let r = RECT { left: pos.x, top: pos.y, right: pos.x + size.cx, bottom: pos.y + size.cy };
        if let Some(p) = &self.pour {
            return p.rect(pos, self.size.1 + 2.0 * POP_PAD_Y, self.a.scale);
        }
        self.grow.and_then(|o| o.window(&self.a, self.size)).unwrap_or(r)
    }

    /// Where its content's box starts in the window (logical px).
    fn inset(&self) -> (f32, f32) {
        let k = self.a.scale;
        if let Some(p) = &self.pour {
            return (p.panel[0] + grow::RIM, p.top(self.size.1 + 2.0 * POP_PAD_Y));
        }
        match &self.grow {
            Some(o) => ((self.layer.size.cx as f32 / k - self.size.0) / 2.0 - POP_PAD_X, o.top(&self.a)),
            None => (0.0, 0.0),
        }
    }

    fn place(&mut self) {
        let (a, k, (w, h)) = (self.a, self.a.scale, self.size);
        if let Some(o) = self.grow {
            if let Some(r) = o.window(&a, self.size) {
                let r = grow::slack(r, o.rect, &a);
                self.ui.set_content_w(w + 2.0 * POP_PAD_X);
                self.ui.set_content_h(h + 2.0 * POP_PAD_Y);
                self.layer.place(POINT { x: r.left, y: r.top }, SIZE { cx: r.right - r.left, cy: r.bottom - r.top }, k);
                return;
            }
            self.ungrow(); // it grew past the room there is
            self.layer.raise();
        } else if let Some((_, o)) = a.pour.filter(|_| self.fresh || self.pour.is_some()) {
            let to = (w + 2.0 * POP_PAD_X, h + 2.0 * POP_PAD_Y);
            if let Some((pos, size, p)) = Pour::fit(self.pour.take(), &o, &a.at(), to, (a.card.left + a.card.right) / 2) {
                self.ui.set_content_w(to.0);
                self.ui.set_content_h(to.1);
                self.ui.set_content_x(p.panel[0] + grow::RIM);
                self.ui.set_content_y(p.top(to.1));
                self.ui.set_poured(true);
                self.layer.place(pos, size, k);
                self.pour = Some(p);
                return;
            }
            self.ungrow();
            self.layer.raise();
        }
        let size = SIZE { cx: ((w + 2.0 * POP_PAD_X) * k).round() as i32, cy: ((h + 2.0 * POP_PAD_Y) * k).round() as i32 };
        let edge = (POP_EDGE * k).round() as i32;
        let gap = (self.gap * k).round() as i32;
        let work = work_area(a.mon);
        let mut at = crate::bar::beside(a.card, size, a.edge, gap, work, edge);
        // Over the bar's band too, as Windows' flyouts: the work area's edge (the band the bar
        // reserves) `POP_WORK_GAP` away, when that's further from the card than `gap`.
        let wgap = (self.gap.min(POP_WORK_GAP) * k).round() as i32;
        match a.edge {
            Position::Top => at.y = at.y.max(work.top + wgap).min(work.bottom - edge - size.cy),
            Position::Bottom => at.y = at.y.min(work.bottom - wgap - size.cy).max(work.top + edge),
            Position::Left => at.x = at.x.max(work.left + wgap).min(work.right - edge - size.cx),
            Position::Right => at.x = at.x.min(work.right - wgap - size.cx).max(work.left + edge),
        }
        self.layer.place(at, size, k);
    }
}

/// The quick editor (logical px; taller than the work area, it's cut to it) and its space to
/// the panel it sits beside.
const QUICK_W: f32 = 380.0;
const QUICK_H: f32 = 620.0;
const QUICK_GAP: f32 = 12.0;

/// Where the quick editor goes (screen px) for a card anchored at `a`: beside `by` (its
/// open panel, else the card), right of it if there's room, else left, else over it at the right
/// edge; level with the bar's side of it, all inside the work area.
fn quick_rect(a: &Anchor, by: RECT) -> RECT {
    place_quick(work_area(a.mon), a.edge == Position::Top, a.scale, by)
}

/// [`quick_rect`] in work area `work`; `top`: the bar is at the top.
fn place_quick(work: RECT, top: bool, k: f32, by: RECT) -> RECT {
    let px = |v: f32| (v * k).round() as i32;
    let (edge, gap) = (px(POP_EDGE), px(QUICK_GAP));
    let w = px(QUICK_W).min(work.right - work.left - 2 * edge);
    let h = px(QUICK_H).min(work.bottom - work.top - 2 * edge);
    let x = if by.right + gap + w <= work.right - edge {
        by.right + gap
    } else if by.left - gap - w >= work.left + edge {
        by.left - gap - w
    } else {
        work.right - edge - w
    };
    // Its bar-side edge level with the panel's (a card's is in the bar: the work area's edge stops it).
    let y = if top { by.top } else { by.bottom - h };
    let y = y.clamp(work.top + edge, work.bottom - edge - h);
    RECT { left: x, top: y, right: x + w, bottom: y + h }
}

/// The work area of the monitor `mon` (without the bands appbars keep, ours included), or `mon`
/// itself if Windows can't tell, or that monitor isn't there any more.
fn work_area(mon: RECT) -> RECT {
    let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    // SAFETY: `mi` is a MONITORINFO with its size set, as GetMonitorInfoW wants.
    let ok = unsafe { GetMonitorInfoW(MonitorFromRect(&mon, MONITOR_DEFAULTTONEAREST), &mut mi).as_bool() };
    if ok && mi.rcMonitor == mon { mi.rcWork } else { mon }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn card_keys() {
        let w = |place, group: Option<&str>| WidgetInstance { id: "a".into(), kind: "clock".into(), place, group: group.map(Into::into), opts: Default::default() };
        assert_eq!(card_key(&w(Place::Bubble, Some("g1"))), "g:g1");
        assert_eq!(card_key(&w(Place::Bubble, None)), "w:a");
        assert_eq!(card_key(&w(Place::Dock, Some("g1"))), "w:a"); // only bubbles share cards
    }

    /// Which widgets and tray icons open their panel with a click, without and with "Open panels
    /// only on click".
    #[test]
    fn whose_click_opens_the_panel() {
        use serde_json::json;
        crate::settings_app::headless::in_memory();
        let card = |kind: &str, opts: serde_json::Value| {
            let w = WidgetInstance { id: "a".into(), kind: kind.into(), place: Place::Bubble, group: None, opts };
            [false, true].map(|on| card_click(&w, &Settings { widget_panels_on_click: on, ..Default::default() }))
        };
        assert_eq!(card("clock", json!({})), [false, true]);
        assert_eq!(card("clock", json!({ "popClick": true })), [true, true]);
        assert_eq!(card("clock", json!({ "pop": false, "popClick": true })), [false, false]);
        assert_eq!(card("desktop", json!({ "popClick": true })), [false, false]); // no panel
        // Everything in its panel off: the click stays its own.
        assert_eq!(card("system", json!({ "hover": { "metrics": [], "footer": [] } })), [false, false]);
        for k in ["media", "ai", "weather", "agenda", "display", "system", "privacy", "peripherals", "clipboard", "command"] {
            assert_eq!(card(k, json!({})), [false, true], "{k}");
        }
        let icon = |name: &str, hover: &str, click: &str| {
            let c = SysIcon { hover: hover.into(), click: click.into(), ..Default::default() };
            [false, true].map(|on| on_click(name, &Settings { widget_panels_on_click: on, tray_system: [(name.to_owned(), c.clone())].into(), ..Default::default() }))
        };
        for n in ["volume", "network", "power", "bluetooth", "keyboard", "awake"] {
            assert_eq!(icon(n, "panel", "flyout"), [false, true], "{n}");
        }
        assert_eq!(icon("volume", "tip", "panel"), [true, true]);
        assert_eq!(icon("volume", "tip", "mixer"), [false, false]);
        assert_eq!(icon("volume", "none", "flyout"), [false, false]);
        assert_eq!(icon("notifications", "panel", "flyout"), [false, false]); // no panel
        // An icon the settings don't name: as it comes, its panel on.
        assert!(on_click("network", &Settings { widget_panels_on_click: true, ..Default::default() }));
    }

    /// A widget for the panel's tests: a button on its card's first 10 px, a panel once it has
    /// data, and what it heard.
    struct Fake {
        heard: Rc<RefCell<String>>,
        data: Rc<Cell<bool>>,
    }
    impl Widget for Fake {
        fn configure(&mut self, _: &WidgetInstance, _: &Settings) {}
        fn view(&self) -> WData {
            data(50.0, &[], &[])
        }
        fn button_at(&self, x: f32, _y: f32) -> bool {
            (0.0..10.0).contains(&x)
        }
        fn input(&mut self, ev: WIn) -> bool {
            self.heard.borrow_mut().push(match ev {
                WIn::Move(..) => 'm',
                WIn::Leave => 'l',
                WIn::Down(..) => 'd',
                WIn::Up(..) => 'u',
                WIn::Wheel(..) => 'w',
            });
            false
        }
        fn pop(&self, _: &Room) -> Option<PopView> {
            self.data.get().then(|| PopView { d: data(0.0, &[], &[]), w: 100.0, h: 60.0 })
        }
    }

    const DOCK: HWND = HWND(1 as _);

    fn anchor() -> Anchor {
        let r = |left, top, right, bottom| RECT { left, top, right, bottom };
        Anchor { card: r(500, 1000, 550, 1040), mon: r(0, 0, 1920, 1080), scale: 1.0, edge: Position::Bottom, hz: 60, grow: None, pour: None }
    }

    /// Cards with a panel each: `clicks[i]`, card i opens its own with a click.
    fn cards(clicks: &[bool]) -> (Registry, Vec<Rc<RefCell<String>>>, Rc<Cell<bool>>) {
        crate::settings_app::headless::in_memory();
        let (mut r, mut heard) = (Registry { seen: Some(true), ..Default::default() }, vec![]);
        let has = Rc::new(Cell::new(true));
        for (i, &click) in clicks.iter().enumerate() {
            let h = Rc::new(RefCell::new(String::new()));
            heard.push(h.clone());
            let w = Box::new(Fake { heard: h, data: has.clone() });
            r.list.push(Entry { id: format!("w{i}"), kind: "test".into(), place: Place::Bubble, card: format!("w:w{i}"), rank: i, pop: true, click, sys: None, warned: false, w });
            r.data.push(data(50.0, &[], &[]));
        }
        (r, heard, has)
    }

    fn click(r: &mut Registry, slot: usize, x: f32) {
        for ev in [WIn::Move(x, 5.0), WIn::Down(Button::Left, x, 5.0), WIn::Up(Button::Left, x, 5.0)] {
            r.input(DOCK, Some(slot), Some(anchor()), ev);
        }
    }

    #[test]
    fn a_clicked_panel_stays_until_another_click() {
        let (mut r, heard, _) = cards(&[true, true, false]);
        let open = |r: &Registry| r.pop.as_ref().map(|p| p.slot);
        r.input(DOCK, Some(0), Some(anchor()), WIn::Move(20.0, 5.0));
        assert!(r.pending.is_none() && open(&r).is_none(), "hovering opens nothing");
        click(&mut r, 0, 20.0);
        assert!(open(&r) == Some(0) && r.held());
        // The pointer leaves, and goes over a card whose panel opens by hovering: it stays, and
        // its widget keeps reading.
        r.input(DOCK, None, None, WIn::Leave);
        r.input(DOCK, Some(2), Some(anchor()), WIn::Move(20.0, 5.0));
        assert!(open(&r) == Some(0) && r.pending.is_none() && !r.close_t.running());
        assert!(!heard[0].borrow().contains('l'));
        assert!(!heard[0].borrow().contains('u'), "its click is the panel's");
        // Another card: straight to its panel, never two.
        click(&mut r, 1, 20.0);
        assert_eq!(open(&r), Some(1));
        assert!(heard[0].borrow().ends_with('l'), "its pointer had left");
        // The same card again: closed. Once more: open.
        click(&mut r, 1, 20.0);
        assert_eq!(open(&r), None);
        click(&mut r, 1, 20.0);
        assert_eq!(open(&r), Some(1));
        // A press elsewhere on the bar, a right click on its card: closed.
        r.pressed();
        assert_eq!(open(&r), None);
        click(&mut r, 1, 20.0);
        r.input(DOCK, Some(1), Some(anchor()), WIn::Down(Button::Right, 20.0, 5.0));
        assert_eq!(open(&r), None);
        // A press on one card let go over another opens neither.
        r.input(DOCK, Some(0), Some(anchor()), WIn::Down(Button::Left, 20.0, 5.0));
        r.input(DOCK, Some(1), Some(anchor()), WIn::Up(Button::Left, 20.0, 5.0));
        assert_eq!(open(&r), None);
        // A window coming to the front closes it, once it has settled.
        click(&mut r, 1, 20.0);
        r.foreground();
        assert_eq!(open(&r), Some(1));
        r.pop.as_mut().unwrap().born -= SETTLE * 2;
        r.foreground();
        assert_eq!(open(&r), None);
    }

    #[test]
    fn a_cards_own_buttons_keep_their_click() {
        let (mut r, heard, _) = cards(&[true]);
        click(&mut r, 0, 5.0);
        assert!(r.pop.is_none());
        assert_eq!(*heard[0].borrow(), "mdu");
        // With the panel up they leave it there.
        click(&mut r, 0, 20.0);
        click(&mut r, 0, 5.0);
        assert!(r.pop.is_some());
        assert_eq!(*heard[0].borrow(), "mdummdu");
    }

    #[test]
    fn a_clicked_panel_waits_for_its_data() {
        let (mut r, _, has) = cards(&[true]);
        has.set(false);
        click(&mut r, 0, 20.0);
        assert!(r.pop.is_none() && r.wait.is_some());
        r.refresh(0); // still nothing
        assert!(r.wait.is_some());
        has.set(true);
        r.refresh(0);
        assert!(r.pop.is_some() && r.wait.is_none());
        // A press meanwhile: not wanted any more.
        r.pressed();
        has.set(false);
        click(&mut r, 0, 20.0);
        r.pressed();
        has.set(true);
        r.refresh(0);
        assert!(r.pop.is_none());
    }

    /// Hovered panels as always: after a moment, closed a moment after the pointer leaves.
    #[test]
    fn a_hovered_panel_closes_when_the_pointer_leaves() {
        let (mut r, heard, _) = cards(&[false]);
        r.input(DOCK, Some(0), Some(anchor()), WIn::Move(20.0, 5.0));
        assert!(r.pending.is_some());
        r.flags.open.set(true);
        r.frame();
        assert!(r.pop.is_some() && !r.held());
        r.input(DOCK, None, None, WIn::Leave);
        assert!(r.close_t.running() && *heard[0].borrow() == "ml");
        r.flags.close.set(true);
        r.frame();
        assert!(r.pop.is_none());
        // Its click is its own.
        click(&mut r, 0, 20.0);
        assert!(r.pop.is_none() && heard[0].borrow().ends_with("mdu"));
    }

    #[test]
    fn quick_editor_beside_the_panel() {
        let r = |left, top, right, bottom| RECT { left, top, right, bottom };
        let work = r(0, 0, 1920, 1032); // a bottom bar keeps 48 px
        // Room on the right: 12 px right of the panel, bottoms level.
        assert_eq!(place_quick(work, false, 1.0, r(800, 700, 1100, 1020)), r(1112, 400, 1492, 1020));
        // Near the right edge: on the left.
        assert_eq!(place_quick(work, false, 1.0, r(1500, 700, 1900, 1020)), r(1108, 400, 1488, 1020));
        // No panel, a card in the bar: stopped at the work area's edge.
        assert_eq!(place_quick(work, false, 1.0, r(900, 1040, 960, 1072)), r(972, 404, 1352, 1024));
        // Top bar: tops level. 150 %: sizes scale.
        assert_eq!(place_quick(r(0, 72, 2880, 1728), true, 1.5, r(100, 90, 400, 400)), r(418, 90, 988, 1020));
    }

    #[test]
    fn inbox_due_only_while_full() {
        let b: Inbox<u32> = Inbox::new();
        assert!(b.due().is_none());
        *b.clone().v.lock().unwrap_or_else(|e| e.into_inner()) = Some(7); // what `put` does, minus the wake
        assert!(b.due().is_some_and(|t| t <= Instant::now()));
        assert_eq!((b.take(), b.take(), b.due()), (Some(7), None, None));
    }

    /// A type is listed in several files (docs/architecture.md, "Cómo añadir un widget"): they agree.
    #[test]
    fn widget_types_agree() {
        use zlagdock_core::settings::WIDGET_TYPES;
        use std::path::Path;
        let kinds: Vec<&str> = TYPES.iter().map(|t| t.kind).collect();
        for (i, k) in kinds.iter().enumerate() {
            assert!(!kinds[..i].contains(k), "apps/dock/src/widgets/mod.rs: \"{k}\" is twice in TYPES");
            assert!(WIDGET_TYPES.contains(k), "crates/core/src/settings.rs: add \"{k}\" to WIDGET_TYPES");
        }
        for k in WIDGET_TYPES {
            assert!(kinds.contains(k), "apps/dock/src/widgets/mod.rs: add \"{k}\" to TYPES (or drop it from WIDGET_TYPES in crates/core/src/settings.rs)");
        }
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let slint = std::fs::read_to_string(root.join("ui/widgets/mod.slint")).unwrap();
        let options = root.join("src/widgets/options");
        for k in &kinds {
            assert!(slint.contains(&format!("from \"{k}.slint\";")), "apps/dock/ui/widgets/mod.slint: import {{ ..View, ..Pop }} from \"{k}.slint\"");
            assert_eq!(slint.matches(&format!("d.kind == \"{k}\"")).count(), 2, "apps/dock/ui/widgets/mod.slint: one `if d.kind == \"{k}\"` line in WidgetView and one in WidgetPop");
        }
        // An options file for a type that's gone: delete it with its type.
        for e in std::fs::read_dir(&options).unwrap() {
            let name = e.unwrap().file_name().to_string_lossy().into_owned();
            let kind = name.strip_suffix(".json").unwrap_or(&name);
            assert!(kinds.contains(&kind), "apps/dock/src/widgets/options/{name}: not in TYPES (apps/dock/src/widgets/mod.rs)");
        }
    }

    /// Every options.json (and the template's) passes the strict check `Schema::parse` relies on.
    #[test]
    fn widget_schemas_parse() {
        use std::path::Path;
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut files = vec![("scripts/widget-template/options.json".to_owned(), root.join("../../scripts/widget-template/options.json"))];
        for e in std::fs::read_dir(root.join("src/widgets/options")).unwrap() {
            let e = e.unwrap();
            let name = e.file_name().to_string_lossy().into_owned();
            files.push((format!("apps/dock/src/widgets/options/{name}"), e.path()));
        }
        for (name, path) in files {
            let Ok(json) = std::fs::read_to_string(&path) else { continue }; // a type without one
            if let Err(err) = schema::check(&json) {
                panic!("{name}: {err}");
            }
        }
    }
}
