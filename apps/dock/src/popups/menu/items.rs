//! The menus' contents: the commands ([`Cmd`], [`Edit`]), the row builders, the icons, and the
//! pure functions that build each menu.
use crate::apps::Apps;
use crate::bar::layout::{keep_order, laid_out};
use crate::lang::tr;
use crate::popups::osd;
use crate::tray::System;
use crate::widgets::{card_key, widget_type};
use zlagdock_core::shell::apps as core;
use zlagdock_core::settings::{self as cfg, Glass, Place, Position, Settings, WidgetInstance};
use zlagdock_core::sources::toggles::{self, Toggle};
use slint::Image;

/// "Run…" (the shell's Run dialog).
pub(super) const RUN: &str = "shell:::{2559a1f3-21d7-11d4-bdaf-00c04f60b9f0}";

/// What picking an item does.
#[derive(Clone, Debug, PartialEq)]
pub enum Cmd {
    Activate(isize),
    Launch(String),
    /// Windows' Quick Settings on `page` (core shell/flyouts: quiet tries, Win+A last).
    QuickSettings(&'static str),
    /// Windows' network list (core shell/flyouts::networks).
    Networks,
    /// Windows' notification center (core shell/flyouts::notify_center).
    NotifyCenter,
    /// A dock tile's app, as its windows ask to be started (`launch_tile`: Edge's profile).
    LaunchTile(String),
    /// Pin / unpin this app (state.json).
    TogglePin(String),
    /// (app, name, pin): Z LAG Dock's Start menu pins (state.json).
    StartPin(String, String, bool),
    Minimize(Vec<isize>),
    Close(Vec<isize>),
    /// Kill the processes owning these windows.
    EndTask(Vec<isize>),
    /// The shell's Properties dialog for this path.
    Properties(String),
    /// (app, name): pin / unpin an app with no tile (Start's menu).
    PinApp(String, String),
    /// Windows 8.1's Start screen: (app, size) the pinned tile takes ("small" | "medium" | "wide" |
    /// "large"; state.json). Like a pin change, Start stays open and shows it.
    TileSize(String, &'static str),
    /// `shell::apps::power`'s action ("signout", "sleep", "restart", "shutdown") or "hibernate".
    Power(&'static str),
    /// Show the desktop (Win+D), as the Windows 8.1 quick menu's "Desktop".
    Desktop,
    /// Run this program file as administrator / show it in Explorer.
    Admin(String),
    Locate(String),
    /// Windows' "Open with" dialog for this file.
    OpenWith(String),
    /// Empty the Recycle Bin (Windows asks first).
    EmptyBin,
    /// This file on the clipboard, to paste as Explorer's Copy does / its path, quoted, as
    /// Explorer's "Copy as path".
    Copy(String),
    CopyPath(String),
    /// Settings' Installed apps, filtered to this name.
    Uninstall(String),
    /// Windows' Start.
    Start,
    /// Z LAG Dock's own Start menu (start.rs); app.rs opens it.
    Classic,
    /// The Settings process, on this section (and widget).
    Settings(&'static str, Option<String>),
    /// Change settings.json in place; the menu stays open (unless `Edit::closes`).
    Set(Edit),
    /// Turn a switch of Windows or of the session on (true) or off: not a setting, nothing is
    /// written to settings.json. Picked on a switch row the menu stays open with its check moving
    /// (`Open::flip`); on a plain row (a status icon's menu) it closes.
    Switch(Switch, bool),
    /// The quick editor of this widget (popups/quick), beside its panel held open; app.rs does it.
    Quick(String),
    /// A folder on the bar, or an app into / out of one (apps/folder.rs; `Apps::folder_cmd`).
    Folder(crate::apps::folder::Cmd),
}

/// Switches that aren't Z LAG Dock settings: the bar menu's, and the tray status icons' menus.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Switch {
    /// Windows' dark mode (apps and Windows both).
    Dark,
    /// The desktop's icons shown (its "View > Show desktop icons").
    Icons,
    /// Keep awake (awake.rs).
    Awake,
    /// The microphones muted: every one in use (a call's), else the default one (its status
    /// icon's menu).
    Mic,
    /// Windows' Do not disturb (the bell's menu).
    Dnd,
}

/// Their states when the menu opens (None: unknown, the row is left out). Cheap reads.
#[derive(Clone, Copy, Debug, Default)]
pub struct Quick {
    pub dark: Option<bool>,
    pub icons: Option<bool>,
    pub awake: bool,
}

impl Quick {
    pub fn now() -> Quick {
        Quick { dark: toggles::dark(), icons: toggles::desktop_hidden().map(|h| !h), awake: crate::awake::on() }
    }
}

/// A quick settings change from a menu.
#[derive(Clone, Debug, PartialEq)]
pub enum Edit {
    Position(Position),
    Style(&'static str),
    /// (floating, full width, spread): Centred (true, false, false), Spread (true, false, true), Full width (true, true, false), Attached (false, true, false).
    Shape(bool, bool, bool),
    Magnify,
    StartSeparator,
    Lock,
    Place(String, Place),
    /// Widget group edits, by instance id.
    Remove(String),
    /// Join `.0` to `.1`'s group.
    Join(String, String),
    Leave(String),
    /// Swap with the neighbour in its group: right (true) or left.
    Move(String, bool),
    /// One of Windows' tray icons (its `traySystem` name) out of the tray onto the bar, or back.
    TakeOut(&'static str),
    PutBack(&'static str),
}

/// A fresh group name (`g` + the time; any unused name does).
pub(super) fn new_group() -> String {
    let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
    format!("g{ms:x}")
}

impl Edit {
    pub(crate) fn apply(&self, s: &mut Settings) {
        match self {
            Edit::Position(p) => s.position = *p,
            // As when Settings picks a style: the preset's glass comes along.
            Edit::Style(k) => (s.style, s.glass) = ((*k).into(), Glass::preset(k)),
            Edit::Shape(f, fw, sp) => (s.floating, s.full_width, s.spread) = (*f, *fw, *sp),
            // As in Settings: button tiles and the magnifier don't mix, so turning it on drops them.
            Edit::Magnify => {
                s.magnify ^= true;
                if s.magnify {
                    s.indicator = "dots".into();
                }
            }
            Edit::StartSeparator => s.start_separator ^= true,
            Edit::Lock => s.lock_bar ^= true,
            Edit::Place(id, p) => s.widgets.iter_mut().filter(|w| w.id == *id).for_each(|w| w.place = *p),
            Edit::Remove(id) => s.widgets.retain(|w| w.id != *id),
            // joinCard: to the end of the target's group (made if needed); the group keeps its spot.
            Edit::Join(id, to) => {
                let (Some(wi), Some(ti)) = (s.widgets.iter().position(|w| w.id == *id), s.widgets.iter().position(|w| w.id == *to)) else { return };
                keep_order(s);
                let old = card_key(&s.widgets[ti]);
                let t = &s.widgets[ti];
                let group = t.group.clone().filter(|g| t.place == Place::Bubble && !g.is_empty()).unwrap_or_else(new_group);
                for i in [ti, wi] {
                    (s.widgets[i].place, s.widgets[i].group) = (Place::Bubble, Some(group.clone()));
                }
                let new = card_key(&s.widgets[ti]);
                s.bubble_order.iter_mut().filter(|k| **k == old).for_each(|k| *k = new.clone());
                let w = s.widgets.remove(wi);
                let at = s.widgets.iter().rposition(|x| x.group.as_ref() == Some(&group)).map_or(s.widgets.len(), |i| i + 1);
                s.widgets.insert(at, w);
            }
            // leaveCard: a group of its own, right after the one it leaves.
            Edit::Leave(id) => {
                keep_order(s);
                let Some(w) = s.widgets.iter_mut().find(|w| w.id == *id) else { return };
                let old = card_key(w);
                w.group = None;
                let new = card_key(w);
                s.bubble_order.retain(|k| *k != new);
                if let Some(at) = s.bubble_order.iter().position(|k| *k == old) {
                    s.bubble_order.insert(at + 1, new);
                }
            }
            // A group's order is its widgets' order in the list.
            Edit::Move(id, right) => {
                let Some(w) = s.widgets.iter().find(|w| w.id == *id) else { return };
                let key = card_key(w);
                let group: Vec<usize> = (0..s.widgets.len()).filter(|&i| s.widgets[i].place == Place::Bubble && card_key(&s.widgets[i]) == key).collect();
                let Some(a) = group.iter().position(|&i| s.widgets[i].id == *id) else { return };
                let b = if *right { a + 1 } else { a.wrapping_sub(1) };
                if let Some(&j) = group.get(b) {
                    s.widgets.swap(group[a], j);
                }
            }
            Edit::TakeOut(n) => cfg::take_out(s, n),
            Edit::PutBack(n) => cfg::put_back(s, n),
        }
    }

    /// Group edits change the menu's own rows: it closes instead of staying up. So does moving an
    /// icon out of the tray or back (it goes from under the menu).
    pub(super) fn closes(&self) -> bool {
        matches!(self, Edit::Remove(_) | Edit::Join(..) | Edit::Leave(_) | Edit::Move(..) | Edit::TakeOut(_) | Edit::PutBack(_))
    }

    /// Whether this item reads as on (checked switch, ticked option) in `s`.
    pub(super) fn on(&self, s: &Settings) -> bool {
        match self {
            Edit::Position(p) => s.position == *p,
            Edit::Style(k) => s.style == *k,
            // Attached is attached whatever full_width says.
            Edit::Shape(f, fw, sp) => s.floating == *f && (!*f || (s.full_width == *fw && (*fw || s.spread == *sp))),
            Edit::Magnify => s.magnify,
            Edit::StartSeparator => s.start_separator,
            Edit::Lock => s.lock_bar,
            Edit::Place(id, p) => s.widgets.iter().any(|w| w.id == *id && w.place == *p),
            Edit::Remove(_) | Edit::Join(..) | Edit::Leave(_) | Edit::Move(..) | Edit::TakeOut(_) | Edit::PutBack(_) => false,
        }
    }
}

impl Cmd {
    /// Run it for the menu of dock `dock`. True: the dock's tiles changed.
    pub fn run(self, apps: &mut Apps, dock: &str) -> bool {
        match self {
            Cmd::Activate(h) => core::activate(h),
            Cmd::Launch(a) => core::launch(a),
            Cmd::QuickSettings(p) => zlagdock_core::shell::flyouts::quick_settings(p),
            Cmd::Networks => zlagdock_core::shell::flyouts::networks(),
            Cmd::NotifyCenter => zlagdock_core::shell::flyouts::notify_center(),
            Cmd::LaunchTile(a) => core::launch_tile(a),
            Cmd::TogglePin(a) => {
                // By app, not by index: the list may have changed while the menu was open.
                if let Some(i) = apps.view(dock).iter().position(|t| *t.app == *a) {
                    apps.toggle_pin(dock, i);
                    return true;
                }
            }
            Cmd::StartPin(a, n, on) => zlagdock_core::shell::startdata::set_start_pin(&a, &n, on),
            Cmd::Minimize(w) => w.into_iter().for_each(core::minimize),
            Cmd::Close(w) => w.into_iter().for_each(core::close_window),
            Cmd::EndTask(w) => w.into_iter().for_each(core::end_task),
            Cmd::Properties(p) => core::properties(p),
            Cmd::PinApp(a, n) => {
                apps.toggle_pin_app(a, n);
                return true;
            }
            Cmd::TileSize(a, s) => zlagdock_core::shell::startdata::set_tile_size(&a, s),
            Cmd::Power("hibernate") => zlagdock_core::shell::startdata::hibernate(),
            Cmd::Power(a) => core::power(a),
            Cmd::Desktop => core::toggle_desktop(),
            Cmd::Admin(p) => core::launch_admin(p),
            Cmd::Locate(p) => core::show_in_folder(p),
            Cmd::OpenWith(p) => core::open_with(p),
            Cmd::EmptyBin => core::empty_recycle_bin(),
            Cmd::Copy(p) => crate::platform::clipboard_files(&[p]),
            Cmd::CopyPath(p) => crate::platform::clipboard_set(&format!("\"{p}\"")),
            Cmd::Uninstall(n) => core::uninstall(n),
            Cmd::Start => core::start_menu(),
            Cmd::Classic => {}
            Cmd::Settings(section, widget) => crate::settings_proc::open_settings_at(Some(section), widget.as_deref()),
            Cmd::Set(e) => {
                if let Err(err) = cfg::update(|s| e.apply(s)) {
                    eprintln!("settings.json: {err}");
                }
            }
            // app.rs tells the tray, whose cup shows meanwhile.
            Cmd::Switch(Switch::Awake, on) => crate::awake::set(on),
            // The bell follows it: no on-screen indicator.
            Cmd::Switch(Switch::Dnd, on) => {
                std::thread::spawn(move || zlagdock_core::sources::notifications::set_dnd(on));
            }
            // Windows' own: they block (a broadcast to every window, audio COM), so on a worker.
            Cmd::Switch(w, on) => {
                let (t, v) = match w {
                    Switch::Dark => (Toggle::Dark, on),
                    Switch::Icons => (Toggle::Desktop, !on), // Desktop: hidden
                    Switch::Mic => (Toggle::Mic, on),
                    Switch::Awake | Switch::Dnd => return false, // the arms above
                };
                // The on-screen indicator says it (the microphone's comes from `Event::Sound`).
                let kind = match w {
                    Switch::Dark => Some(osd::Kind::Dark),
                    Switch::Icons => Some(osd::Kind::Icons),
                    _ => None,
                };
                std::thread::spawn(move || match toggles::toggle_set(t, v) {
                    Err(e) => eprintln!("{} → {v}: {e}", t.id()),
                    Ok(()) => {
                        if let Some(k) = kind {
                            osd::post(osd::Note::Toggle(k, on));
                        }
                    }
                });
            }
            Cmd::Quick(_) => {}
            Cmd::Folder(c) => return apps.folder_cmd(dock, c),
        }
        false
    }
}

pub enum Item {
    Sep,
    Header { title: String, sub: String, img: Image, icon: &'static str, logo: bool },
    Row(Row),
}

pub struct Row {
    pub label: String,
    /// SVG path commands ("" none).
    pub icon: &'static str,
    pub check: Option<bool>,
    pub danger: bool,
    /// A submenu (then `cmd` is None).
    pub sub: Vec<Item>,
    pub cmd: Option<Cmd>,
}

pub(super) fn entry(label: impl Into<String>, icon: &'static str, cmd: Cmd) -> Row {
    Row { label: label.into(), icon, check: None, danger: false, sub: Vec::new(), cmd: Some(cmd) }
}

pub(super) fn row(label: impl Into<String>, icon: &'static str, cmd: Cmd) -> Item {
    Item::Row(entry(label, icon, cmd))
}

pub(super) fn danger(label: &str, icon: &'static str, cmd: Cmd) -> Item {
    Item::Row(Row { danger: true, ..entry(label, icon, cmd) })
}

pub(super) fn switch(label: &str, icon: &'static str, on: bool, cmd: Cmd) -> Item {
    Item::Row(Row { check: Some(on), ..entry(label, icon, cmd) })
}

/// The menus' icons as path commands (circles and rects spelled out).
pub mod icon {
    pub const CHECK: &str = "M5 12.5l4.5 4.5L19 7.5";
    pub const SETTINGS: &str = "M9 12a3 3 0 1 0 6 0a3 3 0 1 0-6 0 M19.4 15a1.7 1.7 0 0 0 .3 1.8l.1.1a2 2 0 1 1-2.8 2.8l-.1-.1a1.7 1.7 0 0 0-1.8-.3 1.7 1.7 0 0 0-1 1.5V21a2 2 0 1 1-4 0v-.1a1.7 1.7 0 0 0-1.1-1.5 1.7 1.7 0 0 0-1.8.3l-.1.1a2 2 0 1 1-2.8-2.8l.1-.1a1.7 1.7 0 0 0 .3-1.8 1.7 1.7 0 0 0-1.5-1H3a2 2 0 1 1 0-4h.1a1.7 1.7 0 0 0 1.5-1.1 1.7 1.7 0 0 0-.3-1.8l-.1-.1a2 2 0 1 1 2.8-2.8l.1.1a1.7 1.7 0 0 0 1.8.3H9a1.7 1.7 0 0 0 1-1.5V3a2 2 0 1 1 4 0v.1a1.7 1.7 0 0 0 1 1.5 1.7 1.7 0 0 0 1.8-.3l.1-.1a2 2 0 1 1 2.8 2.8l-.1.1a1.7 1.7 0 0 0-.3 1.8V9a1.7 1.7 0 0 0 1.5 1H21a2 2 0 1 1 0 4h-.1a1.7 1.7 0 0 0-1.5 1z";
    pub const SLIDERS: &str = "M4 6h10M18 6h2M4 12h4M12 12h8M4 18h12 M14 6a2 2 0 1 0 4 0a2 2 0 1 0-4 0 M8 12a2 2 0 1 0 4 0a2 2 0 1 0-4 0 M16 18a2 2 0 1 0 4 0a2 2 0 1 0-4 0";
    /// A brush: every row that opens Z LAG Dock's own options (Settings' Personalization).
    pub const BRUSH: &str = "M20 4l-8.5 8.5M9.5 10.5l4 4M9.5 10.5c-2.4-.3-4.5 1.3-4.5 4c0 1.9-.6 3.4-2 4.5c3.9.6 9.2-.4 10.5-4.5";
    pub const INFO: &str = "M3 12a9 9 0 1 0 18 0a9 9 0 1 0-18 0 M12 11v5.5 M12 7.5h.01";
    pub const STOP: &str = "M3 12a9 9 0 1 0 18 0a9 9 0 1 0-18 0 M5.6 5.6l12.8 12.8";
    /// The bar along a screen's edge: where on it something goes.
    pub const BAR: &str = "M3.5 4.5h17v15h-17z M3.5 15h17 M7 17.25h4";
    pub const HELP: &str = "M3 12a9 9 0 1 0 18 0a9 9 0 1 0-18 0 M9.6 9.6a2.5 2.5 0 1 1 3.5 2.3c-.7.3-1.1.9-1.1 1.6 M12 17h.01";
    pub const PIN: &str = "M12 17v5M8 3h8l-1 6 3 4H6l3-4z";
    pub const UNPIN: &str = "M12 17v5M8 3h8l-1 6 3 4H6l3-4zM3 3l18 18";
    pub const PLUS: &str = "M12 5v14M5 12h14";
    pub const WINDOW: &str = "M5.5 4h13a2.5 2.5 0 0 1 2.5 2.5v11a2.5 2.5 0 0 1-2.5 2.5h-13a2.5 2.5 0 0 1-2.5-2.5v-11a2.5 2.5 0 0 1 2.5-2.5z M3 9h18";
    pub const NEW_WINDOW: &str = "M5.5 7h9a2.5 2.5 0 0 1 2.5 2.5v8a2.5 2.5 0 0 1-2.5 2.5h-9a2.5 2.5 0 0 1-2.5-2.5v-8a2.5 2.5 0 0 1 2.5-2.5z M7 7V5.5A1.5 1.5 0 0 1 8.5 4H19.5A1.5 1.5 0 0 1 21 5.5V15a1.5 1.5 0 0 1-1.5 1.5H17M10 11v5M7.5 13.5h5";
    pub const CLOSE: &str = "M6 6l12 12M18 6L6 18";
    pub const MINIMIZE: &str = "M5 12h14";
    pub const OPEN: &str = "M14 4h6v6M20 4l-9 9M18 14v4.5A1.5 1.5 0 0 1 16.5 20h-11A1.5 1.5 0 0 1 4 18.5v-11A1.5 1.5 0 0 1 5.5 6H10";
    pub const TRASH: &str = "M4 7h16M9 7V4.5h6V7M6.5 7l1 13h9l1-13";
    pub const PALETTE: &str = "M12 3a9 9 0 1 0 0 18c1.1 0 1.6-.8 1.6-1.6 0-.5-.2-.8-.4-1.1-.3-.4-.4-.7-.4-1.1 0-.9.7-1.6 1.6-1.6H16a5 5 0 0 0 5-5c0-4.2-4-7.6-9-7.6z M6.5 11.5a1 1 0 1 0 2 0a1 1 0 1 0-2 0 M9.5 7.5a1 1 0 1 0 2 0a1 1 0 1 0-2 0 M14.5 8a1 1 0 1 0 2 0a1 1 0 1 0-2 0";
    pub const WIDTH: &str = "M3 12h18M7 8l-4 4 4 4M17 8l4 4-4 4";
    pub const MAGNIFY: &str = "M4 11a7 7 0 1 0 14 0a7 7 0 1 0-14 0 M20 20l-4-4M11 8v6M8 11h6";
    pub const SHIELD: &str = "M12 3l7 3v5c0 4.5-3 8-7 10-4-2-7-5.5-7-10V6z";
    /// Start's power button (shut down, restart, sleep...).
    pub const POWER: &str = "M12 3v8M6.4 6.4a8 8 0 1 0 11.2 0";
    pub const GAUGE: &str = "M4 18a8 8 0 1 1 16 0M12 18l4-6";
    pub const COPY: &str = "M9.5 8h9A1.5 1.5 0 0 1 20 9.5v9a1.5 1.5 0 0 1-1.5 1.5h-9A1.5 1.5 0 0 1 8 18.5v-9A1.5 1.5 0 0 1 9.5 8z M16 8V5.5A1.5 1.5 0 0 0 14.5 4h-9A1.5 1.5 0 0 0 4 5.5v9A1.5 1.5 0 0 0 5.5 16H8";
    pub const PATH: &str = "M10 14a4 4 0 0 0 5.7 0l3-3a4 4 0 0 0-5.7-5.7l-1 1 M14 10a4 4 0 0 0-5.7 0l-3 3a4 4 0 0 0 5.7 5.7l1-1";
    pub const APPS: &str = "M5 4h4a1 1 0 0 1 1 1v4a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V5a1 1 0 0 1 1-1z M15 4h4a1 1 0 0 1 1 1v4a1 1 0 0 1-1 1h-4a1 1 0 0 1-1-1V5a1 1 0 0 1 1-1z M5 14h4a1 1 0 0 1 1 1v4a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1v-4a1 1 0 0 1 1-1z M15 14h4a1 1 0 0 1 1 1v4a1 1 0 0 1-1 1h-4a1 1 0 0 1-1-1v-4a1 1 0 0 1 1-1z";
    pub const FOLDER: &str ="M3 7.5A1.5 1.5 0 0 1 4.5 6H9l2 2.5h8.5A1.5 1.5 0 0 1 21 10v8.5a1.5 1.5 0 0 1-1.5 1.5h-15A1.5 1.5 0 0 1 3 18.5z";
    pub const FOLDER_ADD: &str = "M3 7.5A1.5 1.5 0 0 1 4.5 6H9l2 2.5h8.5A1.5 1.5 0 0 1 21 10v8.5a1.5 1.5 0 0 1-1.5 1.5h-15A1.5 1.5 0 0 1 3 18.5z M12 11.5v5 M9.5 14h5";
    pub const RUN: &str = "M5 6l6 6-6 6M13 18h6";
    pub const MOON: &str = "M19.5 14.5A8 8 0 0 1 9.5 4.5a8 8 0 1 0 10 10z";
    pub const DESKTOP: &str = "M3.5 4.5h17v11.5h-17z M9 20h6 M12 16v4 M7 8h2 M7 11h2 M11 8h2";
    pub const CUP: &str = "M5 9.5h11v4.5a5 5 0 0 1-5 5h-1a5 5 0 0 1-5-5z M16 11h1.5a2.5 2.5 0 0 1 0 5H16 M9 3.5c0 1.5 1.5 1.5 1.5 3.5 M12.5 3.5c0 1.5 1.5 1.5 1.5 3.5";
    pub const MIC: &str = "M12 3.5a2.5 2.5 0 0 1 2.5 2.5v5a2.5 2.5 0 0 1-5 0V6A2.5 2.5 0 0 1 12 3.5z M6.5 11a5.5 5.5 0 0 0 11 0 M12 16.5V20 M9 20h6";
    pub const WINDOWS: &str = "M3 3h8v8H3z M13 3h8v8h-8z M3 13h8v8H3z M13 13h8v8h-8z";
    /// A tray icon out of the tray onto the bar (an arrow up out of a tray), and back in.
    pub const TRAY_OUT: &str = "M4 13.5v5A1.5 1.5 0 0 0 5.5 20h13a1.5 1.5 0 0 0 1.5-1.5v-5 M12 15V4 M8 8l4-4 4 4";
    pub const TRAY_IN: &str = "M4 13.5v5A1.5 1.5 0 0 0 5.5 20h13a1.5 1.5 0 0 0 1.5-1.5v-5 M12 4v11 M8 11l4 4 4-4";
    pub const LOCK: &str = "M7.5 11h9A1.5 1.5 0 0 1 18 12.5v6a1.5 1.5 0 0 1-1.5 1.5h-9A1.5 1.5 0 0 1 6 18.5v-6A1.5 1.5 0 0 1 7.5 11z M8.5 11V8a3.5 3.5 0 0 1 7 0v3";
    pub const WIDGETS: &str ="M5 3.5h4a1.5 1.5 0 0 1 1.5 1.5v4a1.5 1.5 0 0 1-1.5 1.5H5A1.5 1.5 0 0 1 3.5 9V5A1.5 1.5 0 0 1 5 3.5z M13.5 7a3.5 3.5 0 1 0 7 0a3.5 3.5 0 1 0-7 0 M5 13.5h4a1.5 1.5 0 0 1 1.5 1.5v4a1.5 1.5 0 0 1-1.5 1.5H5A1.5 1.5 0 0 1 3.5 19v-4A1.5 1.5 0 0 1 5 13.5z M15 13.5h4a1.5 1.5 0 0 1 1.5 1.5v4a1.5 1.5 0 0 1-1.5 1.5h-4a1.5 1.5 0 0 1-1.5-1.5v-4a1.5 1.5 0 0 1 1.5-1.5z";
}

/// An app tile's menu, in the order of Windows' own menus: its windows; open it (as administrator,
/// where its file is); pin it (taskbar, Start, a folder: app.rs adds that after the Start row);
/// its look and properties; and last, nearest the bar as Windows' taskbar has it, close it.
/// `wins`: (hwnd, title).
pub fn app_items(es: bool, app: &str, name: &str, img: Image, pinned: bool, wins: &[(isize, String)], s: &Settings) -> Vec<Item> {
    let t = tr(es);
    let n = wins.len();
    let sub = match n {
        0 => t("Not running", "No está abierta").to_string(),
        1 => t("1 window", "1 ventana").to_string(),
        _ => format!("{n} {}", t("windows", "ventanas")),
    };
    let all = || wins.iter().map(|w| w.0).collect::<Vec<_>>();
    let mut m = vec![Item::Header { title: name.into(), sub, img, icon: "", logo: false }, Item::Sep];
    // Several windows: jump straight to one.
    if n > 1 {
        m.extend(wins.iter().map(|(h, title)| row(if title.is_empty() { name } else { title }, icon::WINDOW, Cmd::Activate(*h))));
        m.push(Item::Sep);
    }
    m.push(if n > 0 {
        row(t("New window", "Nueva ventana"), icon::NEW_WINDOW, Cmd::LaunchTile(app.into()))
    } else {
        row(t("Open", "Abrir"), icon::OPEN, Cmd::LaunchTile(app.into()))
    });
    // A file (not a Store app): what Windows' own menus offer for it; programs run as administrator.
    if !app.starts_with("shell:") && std::path::Path::new(app).is_file() {
        if is_program(app) {
            m.push(row(t("Run as administrator", "Ejecutar como administrador"), icon::SHIELD, Cmd::Admin(app.into())));
        }
        m.push(row(t("Open file location", "Abrir ubicación del archivo"), icon::FOLDER, Cmd::Locate(app.into())));
    }
    // The Recycle Bin pinned: what its desktop icon's menu offers.
    if core::canonical_app(app).eq_ignore_ascii_case(core::RECYCLE_BIN) {
        m.push(row(t("Empty Recycle Bin", "Vaciar Papelera de reciclaje"), icon::TRASH, Cmd::EmptyBin));
    }
    m.push(Item::Sep);
    m.push(taskbar_pin_row(es, pinned, Cmd::TogglePin(app.into())));
    // ponytail: reads state.json per menu open (tiny); a caller-passed flag if it ever shows.
    m.push(start_pin_row(es, app, name));
    m.push(Item::Sep);
    m.push(row(t("Customize icon and name…", "Personalizar icono y nombre…"), icon::BRUSH, Cmd::Settings("icons", Some(app.into()))));
    // Store apps have no exe key: use the first window's process.
    let target = if app.starts_with("shell:") {
        wins.first().and_then(|w| core::exe_path(windows::Win32::Foundation::HWND(w.0 as _)))
    } else {
        Some(app.to_string())
    };
    if let (true, Some(p)) = (s.menu_properties, target) {
        m.push(row(t("Properties", "Propiedades"), icon::INFO, Cmd::Properties(p)));
    }
    // Closing last, End task just above it, as on Windows' taskbar.
    if n > 0 {
        m.push(Item::Sep);
        if n > 1 {
            m.push(row(t("Minimize all", "Minimizar todas"), icon::MINIMIZE, Cmd::Minimize(all())));
        }
        if s.menu_end_task {
            m.push(danger(t("End task", "Finalizar tarea"), icon::STOP, Cmd::EndTask(all())));
        }
        let label = if n > 1 { t("Close all windows", "Cerrar todas las ventanas") } else { t("Close window", "Cerrar ventana") };
        m.push(danger(label, icon::CLOSE, Cmd::Close(all())));
    }
    m
}

/// A folder tile's menu: open it, its colour and look, its name and picture (Settings), and
/// ungroup it or take it off the bar. `n`: how many apps it holds; `open`: on the bar now;
/// `panel`: folders open as a panel (a click does it: no Open row).
pub fn folder_items(es: bool, f: &cfg::Folder, name: &str, img: Image, open: bool, panel: bool) -> Vec<Item> {
    use crate::apps::folder::Cmd as F;
    let t = tr(es);
    let n = f.apps.len();
    let sub = match n {
        0 => t("Empty", "Vacía").to_string(),
        1 => "1 app".to_string(),
        _ => format!("{n} apps"),
    };
    let id = || f.id.clone();
    let mut m = vec![Item::Header { title: name.into(), sub, img, icon: "", logo: false }, Item::Sep];
    if !panel {
        m.push(if open { row(t("Close", "Cerrar"), icon::CLOSE, Cmd::Folder(F::Toggle(id()))) } else { row(t("Open", "Abrir"), icon::OPEN, Cmd::Folder(F::Toggle(id()))) });
    }
    // Its page in Settings, where its app list takes more.
    m.push(row(t("Add apps…", "Añadir apps…"), icon::PLUS, Cmd::Settings("folders", Some(id()))));
    let tick = |on: bool| if on { icon::CHECK } else { "" };
    let colours = [
        ("", t("No color", "Sin color")),
        ("accent", t("Accent color", "Color de énfasis")),
        ("#3b82f6", t("Blue", "Azul")),
        ("#22c55e", t("Green", "Verde")),
        ("#f59e0b", t("Orange", "Naranja")),
        ("#ef4444", t("Red", "Rojo")),
        ("#a855f7", t("Purple", "Morado")),
        ("#ec4899", t("Pink", "Rosa")),
    ];
    m.push(Item::Row(Row {
        sub: colours.iter().map(|&(c, label)| row(label, tick(f.color.eq_ignore_ascii_case(c)), Cmd::Folder(F::Color(id(), c.into())))).collect(),
        cmd: None,
        ..entry(t("Color", "Color"), icon::PALETTE, Cmd::Start)
    }));
    let looks = [("", t("Like the others", "Como las demás")), ("grid", t("Grid", "Cuadrícula")), ("stack", t("Stack", "Pila")), ("fan", t("Fan", "Abanico")), ("icon", t("Icon", "Icono"))];
    m.push(Item::Row(Row {
        sub: looks.iter().map(|&(l, label)| row(label, tick(f.look == l), Cmd::Folder(F::Look(id(), l.into())))).collect(),
        cmd: None,
        ..entry(t("Look", "Aspecto"), icon::APPS, Cmd::Start)
    }));
    m.push(row(t("Customize icon and name…", "Personalizar icono y nombre…"), icon::BRUSH, Cmd::Settings("folders", Some(id()))));
    m.push(Item::Sep);
    m.push(row(t("Ungroup", "Desagrupar"), icon::TRAY_OUT, Cmd::Folder(F::Ungroup(id()))));
    m.push(danger(t("Remove from the taskbar", "Quitar de la barra de tareas"), icon::UNPIN, Cmd::Folder(F::Remove(id()))));
    m
}

/// An app tile's rows about folders, after its pin row: out of the folder it's in, or into one
/// of `folders` ((id, name)) or a new one.
pub fn folder_app_rows(es: bool, app: &str, in_folder: bool, folders: &[(String, String)]) -> Vec<Item> {
    use crate::apps::folder::Cmd as F;
    let t = tr(es);
    if in_folder {
        return vec![row(t("Take out of the folder", "Sacar de la carpeta"), icon::TRAY_OUT, Cmd::Folder(F::TakeOut(app.into())))];
    }
    let mut sub: Vec<Item> = folders.iter().map(|(id, name)| row(name.as_str(), icon::FOLDER, Cmd::Folder(F::AddTo(app.into(), Some(id.clone()))))).collect();
    if !sub.is_empty() {
        sub.push(Item::Sep);
    }
    sub.push(row(t("New folder", "Nueva carpeta"), icon::PLUS, Cmd::Folder(F::AddTo(app.into(), None))));
    vec![Item::Row(Row { sub, cmd: None, ..entry(t("Add to a folder", "Añadir a una carpeta"), icon::FOLDER_ADD, Cmd::Start) })]
}

/// "Resize ▸" for pinned tile `key` (Windows 8.1's Start screen): its four sizes, the current one
/// ticked. `sizes`: state.json's `start_tile_sizes`.
fn resize_row(es: bool, key: &str, sizes: &std::collections::BTreeMap<String, String>) -> Item {
    let t = tr(es);
    let cur = zlagdock_core::shell::startdata::tile_size(sizes, key);
    let all = [("small", t("Small", "Pequeña")), ("medium", t("Medium", "Mediana")), ("wide", t("Wide", "Ancha")), ("large", t("Large", "Grande"))];
    Item::Row(Row {
        sub: all.iter().map(|&(k, name)| row(name, if k == cur { icon::CHECK } else { "" }, Cmd::TileSize(key.into(), k))).collect(),
        cmd: None,
        ..entry(t("Resize", "Cambiar tamaño"), icon::WIDTH, Cmd::Start)
    })
}

/// The menu of an app row in Z LAG Dock's Start menu (`key`: its app key). Programs have a file to
/// act on; packaged apps only get what needs no path.
pub fn start_app_items(es: bool, key: &str, name: &str, img: Image, apps: &Apps) -> Vec<Item> {
    let t = tr(es);
    let path = zlagdock_core::shell::startdata::app_path(key);
    // A document or folder pinned to Start (from its search results): a file's rows, nothing to uninstall.
    let doc = path.is_none() && std::path::Path::new(key).is_absolute() && std::path::Path::new(key).exists();
    let dock_key = zlagdock_core::shell::apps::dock_key(key);
    let mut m = vec![Item::Header { title: name.into(), sub: String::new(), img, icon: "", logo: false }, Item::Sep, row(t("Open", "Abrir"), icon::OPEN, Cmd::Launch(key.into()))];
    if doc {
        if std::path::Path::new(key).is_file() {
            m.push(row(t("Open with…", "Abrir con…"), icon::APPS, Cmd::OpenWith(key.into())));
        }
        // "Open file location" opens Documents, as asked: not the file's own folder.
        let docs = zlagdock_core::shell::startdata::documents().unwrap_or_else(|| key.into());
        m.push(row(t("Open file location", "Abrir ubicación del archivo"), icon::FOLDER, Cmd::Locate(docs)));
    }
    // A shell item, not an app (the Recycle Bin, This PC), however Windows' Start named it.
    let item = core::canonical_app(key);
    if item.eq_ignore_ascii_case(core::RECYCLE_BIN) {
        m.push(row(t("Empty Recycle Bin", "Vaciar Papelera de reciclaje"), icon::TRASH, Cmd::EmptyBin));
    }
    if let Some(p) = &path {
        m.push(row(t("Run as administrator", "Ejecutar como administrador"), icon::SHIELD, Cmd::Admin(p.clone())));
        // "Open file location" opens Documents, as asked: not the program's own folder.
        let docs = zlagdock_core::shell::startdata::documents().unwrap_or_else(|| key.into());
        m.push(row(t("Open file location", "Abrir ubicación del archivo"), icon::FOLDER, Cmd::Locate(docs)));
    }
    m.push(Item::Sep);
    let st = cfg::load_state();
    let pinned = st.start_pins.iter().any(|k| k.eq_ignore_ascii_case(key));
    m.push(start_pin_row(es, key, name));
    // Windows 8.1's Start screen: a pinned tile has 4 sizes (the order of its own menu).
    if pinned && cfg::get().start_menu == "win8" {
        m.push(resize_row(es, key, &st.start_tile_sizes));
    }
    m.push(taskbar_pin_row(es, apps.is_pinned(&dock_key), Cmd::PinApp(dock_key, name.into())));
    if let Some(p) = path.or_else(|| doc.then(|| key.to_string())) {
        m.push(row(t("Properties", "Propiedades"), icon::INFO, Cmd::Properties(p)));
    }
    // Not an app (the Recycle Bin, This PC, a document): nothing to uninstall.
    if !item.starts_with("::{") && !doc {
        m.push(Item::Sep);
        m.push(danger(t("Uninstall", "Desinstalar"), icon::TRASH, Cmd::Uninstall(name.into())));
    }
    m
}

/// "Pin to taskbar" / "Unpin from taskbar", as Windows says it.
fn taskbar_pin_row(es: bool, pinned: bool, cmd: Cmd) -> Item {
    let t = tr(es);
    match pinned {
        true => row(t("Unpin from taskbar", "Desanclar de la barra de tareas"), icon::UNPIN, cmd),
        false => row(t("Pin to taskbar", "Anclar a la barra de tareas"), icon::PIN, cmd),
    }
}

/// "Pin to Start" / "Unpin from Start" for `key` (state.json's `start_pins`).
fn start_pin_row(es: bool, key: &str, name: &str) -> Item {
    let t = tr(es);
    match cfg::load_state().start_pins.iter().any(|k| k.eq_ignore_ascii_case(key)) {
        true => row(t("Unpin from Start", "Desanclar de Inicio"), icon::UNPIN, Cmd::StartPin(key.into(), name.into(), false)),
        false => row(t("Pin to Start", "Anclar a Inicio"), icon::PIN, Cmd::StartPin(key.into(), name.into(), true)),
    }
}

/// A file Windows runs as a program (and can run as administrator).
fn is_program(path: &str) -> bool {
    let ext = std::path::Path::new(path).extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    matches!(ext.as_str(), "exe" | "bat" | "cmd" | "msi" | "com")
}

/// The menu of a file or folder among Start's search results, in the order of Windows' own menus:
/// open it, then where it is; pin it to Start or the taskbar; copy it or its path; its properties.
/// `pins`: (its key as pinned, its name, whether it is on the taskbar), when it can be pinned.
pub fn start_file_items(es: bool, path: &str, name: &str, img: Image, pins: Option<(String, String, bool)>) -> Vec<Item> {
    let t = tr(es);
    let dir = std::path::Path::new(path).is_dir();
    let program = is_program(path);
    let parent = std::path::Path::new(path).parent().map(|p| p.display().to_string()).unwrap_or_default();
    let mut m = vec![Item::Header { title: name.into(), sub: parent, img, icon: "", logo: false }, Item::Sep, row(t("Open", "Abrir"), icon::OPEN, Cmd::Launch(path.into()))];
    if program {
        m.push(row(t("Run as administrator", "Ejecutar como administrador"), icon::SHIELD, Cmd::Admin(path.into())));
    } else if !dir {
        m.push(row(t("Open with…", "Abrir con…"), icon::APPS, Cmd::OpenWith(path.into())));
    }
    m.push(row(t("Open file location", "Abrir ubicación del archivo"), icon::FOLDER, Cmd::Locate(path.into())));
    if let Some((key, pin_name, on_bar)) = pins {
        m.push(Item::Sep);
        m.push(start_pin_row(es, &key, &pin_name));
        m.push(taskbar_pin_row(es, on_bar, Cmd::PinApp(key, pin_name)));
    }
    m.push(Item::Sep);
    m.push(row(t("Copy", "Copiar"), icon::COPY, Cmd::Copy(path.into())));
    m.push(row(t("Copy as path", "Copiar como ruta de acceso"), icon::PATH, Cmd::CopyPath(path.into())));
    m.push(Item::Sep);
    m.push(row(t("Properties", "Propiedades"), icon::INFO, Cmd::Properties(path.into())));
    m
}

/// The menu of one of Explorer's tray icons, with Windows 11's rows (the URIs its own icons open),
/// the most used first, or of one of Z LAG Dock's status icons; then Z LAG Dock's rows about the icon. `out`: the icon is taken out onto the bar (its card's menu).
/// `on`: its state now (the microphone muted, keep awake or Do not disturb on), for the row that turns it.
/// `panel`: its click opens its panel, so what the click opens in Windows is here instead.
pub fn system_items(es: bool, s: System, out: bool, on: bool, panel: bool) -> Vec<Item> {
    let t = tr(es);
    let launch = |a: &str| Cmd::Launch(a.into());
    let mut m = match s {
        System::Volume => vec![
            row(t("Open volume mixer", "Abrir el mezclador de volumen"), icon::SLIDERS, launch("ms-settings:apps-volume")),
            row(t("Sound settings", "Configuración de sonido"), icon::SETTINGS, launch("ms-settings:sound")),
            row(t("Troubleshoot sound problems", "Solucionar problemas de sonido"), icon::HELP, launch("ms-contact-support://windows-speaker-icon//?Product=Windows&SearchKey=Audio%20Issues")),
        ],
        System::Network => vec![
            row(t("Network and Internet settings", "Configuración de red e Internet"), icon::SETTINGS, launch("ms-settings:network")),
            row(t("Diagnose network problems", "Diagnosticar problemas de red"), icon::HELP, launch("ms-contact-support://?ActivationType=NetworkDiagnostics&invoker=NetworkConnections")),
        ],
        System::Power => vec![row(t("Power & battery settings", "Configuración de energía y batería"), icon::SETTINGS, launch("ms-settings:powersleep"))],
        // Z LAG Dock's status icons: what a click does, then where the thing lives in Windows.
        System::Mic => vec![
            if on {
                row(t("Unmute the microphone", "Activar el micrófono"), icon::MIC, Cmd::Switch(Switch::Mic, false))
            } else {
                row(t("Mute the microphone", "Silenciar el micrófono"), icon::MIC, Cmd::Switch(Switch::Mic, true))
            },
            row(t("Sound settings", "Configuración de sonido"), icon::SETTINGS, launch("ms-settings:sound")),
        ],
        System::Awake => vec![
            switch(t("Keep awake", "No suspender el PC"), icon::CUP, on, Cmd::Switch(Switch::Awake, !on)),
            row(t("Power & battery settings", "Configuración de energía y batería"), icon::SETTINGS, launch("ms-settings:powersleep")),
        ],
        // Windows' own Bluetooth icon's first and last rows.
        System::Bluetooth => vec![
            row(t("Add a Bluetooth device", "Agregar un dispositivo Bluetooth"), icon::PLUS, launch("ms-settings-connectabledevices:devicediscovery")),
            row(t("Bluetooth & devices settings", "Configuración de Bluetooth y dispositivos"), icon::SETTINGS, launch("ms-settings:bluetooth")),
        ],
        System::Keyboard => vec![row(t("Language & region settings", "Configuración de idioma y región"), icon::SETTINGS, launch("ms-settings:regionlanguage"))],
        System::Notifications => vec![
            row(t("Open notification center", "Abrir el centro de notificaciones"), icon::OPEN, Cmd::NotifyCenter),
            switch(t("Do not disturb", "No molestar"), icon::MOON, on, Cmd::Switch(Switch::Dnd, !on)),
            row(t("Notification settings", "Configuración de notificaciones"), icon::SETTINGS, launch("ms-settings:notifications")),
        ],
    };
    if panel && matches!(s, System::Volume | System::Network | System::Power | System::Bluetooth) {
        m.insert(0, row(t("Open Quick settings", "Abrir Configuración rápida"), icon::OPEN, match s {
            System::Volume => Cmd::QuickSettings("volume"),
            System::Bluetooth => Cmd::QuickSettings("bluetooth"),
            System::Network => Cmd::Networks,
            _ => Cmd::QuickSettings(""),
        }));
    }
    // Z LAG Dock's own: its options in Settings' Tray page (the icon's, and its panel's: the editor's
    // two tabs); then all but the microphone can
    // leave the tray for a place of their own on the bar (arranged like a widget) and come back.
    m.push(Item::Sep);
    m.push(row(t("Customize icon…", "Personalizar icono…"), icon::BRUSH, Cmd::Settings("tray", Some(s.name().into()))));
    if crate::widgets::has_panel(s.name()) {
        m.push(row(t("Customize panel…", "Personalizar panel…"), icon::WINDOW, Cmd::Settings("tray", Some(format!("{}#panel", s.name())))));
    }
    if cfg::kind_of(s.name()).is_some() {
        m.push(if out {
            row(t("Move to the tray", "Mover a la bandeja"), icon::TRAY_IN, Cmd::Set(Edit::PutBack(s.name())))
        } else {
            row(t("Move to the bar", "Mover a la barra"), icon::TRAY_OUT, Cmd::Set(Edit::TakeOut(s.name())))
        });
    }
    m
}

/// Windows 8.1's quick menu (Win+X, the one a right click on its Start button opens), in 8.1's
/// own groups and order, every row opening what Windows has: System in Settings (its System
/// panel is gone), the rest the tools themselves. No Search (typing in Start searches). The
/// Mobility Center only on a machine with a battery (`mobile`), Hibernate only while it is on.
pub fn win_x_items(es: bool, mobile: bool, hibernate: bool) -> Vec<Item> {
    let t = tr(es);
    let launch = |label: &str, what: &str| row(label, "", Cmd::Launch(what.into()));
    let mut m = vec![launch(t("Programs and Features", "Programas y características"), "appwiz.cpl")];
    if mobile {
        m.push(launch(t("Mobility Center", "Centro de movilidad"), "mblctr.exe"));
    }
    m.extend([
        launch(t("Power Options", "Opciones de energía"), "powercfg.cpl"),
        launch(t("Event Viewer", "Visor de eventos"), "eventvwr.msc"),
        launch(t("System", "Sistema"), "ms-settings:about"),
        launch(t("Device Manager", "Administrador de dispositivos"), "devmgmt.msc"),
        launch(t("Network Connections", "Conexiones de red"), "ncpa.cpl"),
        launch(t("Disk Management", "Administración de discos"), "diskmgmt.msc"),
        launch(t("Computer Management", "Administración de equipos"), "compmgmt.msc"),
        launch(t("Command Prompt", "Símbolo del sistema"), "cmd.exe"),
        row(t("Command Prompt (Admin)", "Símbolo del sistema (administrador)"), "", Cmd::Admin("cmd.exe".into())),
        Item::Sep,
        launch(t("Task Manager", "Administrador de tareas"), "taskmgr.exe"),
        launch(t("Control Panel", "Panel de control"), "control.exe"),
        launch(t("File Explorer", "Explorador de archivos"), "explorer.exe"),
        launch(t("Run", "Ejecutar"), RUN),
        Item::Sep,
    ]);
    let mut off = vec![
        row(t("Sign out", "Cerrar sesión"), "", Cmd::Power("signout")),
        row(t("Sleep", "Suspender"), "", Cmd::Power("sleep")),
    ];
    if hibernate {
        off.push(row(t("Hibernate", "Hibernar"), "", Cmd::Power("hibernate")));
    }
    off.push(row(t("Shut down", "Apagar"), "", Cmd::Power("shutdown")));
    off.push(row(t("Restart", "Reiniciar"), "", Cmd::Power("restart")));
    m.push(Item::Row(Row { sub: off, cmd: None, ..entry(t("Shut down or sign out", "Apagar o cerrar sesión"), "", Cmd::Start) }));
    m.push(row(t("Desktop", "Escritorio"), "", Cmd::Desktop));
    m
}

/// The Start tile's menu. With Windows 8.1's Start screen, Windows 8.1's quick menu instead.
pub fn start_items(es: bool, s: &Settings) -> Vec<Item> {
    if s.start_menu == "win8" {
        return win_x_items(es, zlagdock_core::sources::battery::battery().present, zlagdock_core::shell::startdata::can_hibernate());
    }
    let t = tr(es);
    let launch = |a: &str| Cmd::Launch(a.into());
    let own = s.start_menu != "windows";
    // Windows' logo on Windows' own Start.
    let mut m = vec![if own { row(t("Open Start", "Abrir Inicio"), icon::APPS, Cmd::Classic) } else { row(t("Open Start", "Abrir Inicio"), icon::WINDOWS, Cmd::Start) }];
    if own {
        m.push(row(t("Open Windows Start", "Abrir Inicio de Windows"), icon::WINDOWS, Cmd::Start));
    }
    m.extend([
        Item::Sep,
        row(t("Windows settings", "Configuración de Windows"), icon::SETTINGS, launch("ms-settings:")),
        row(t("Task Manager", "Administrador de tareas"), icon::GAUGE, launch("taskmgr.exe")),
        row(t("File Explorer", "Explorador de archivos"), icon::FOLDER, launch("explorer.exe")),
        row(t("Run…", "Ejecutar…"), icon::RUN, launch(RUN)),
        Item::Sep,
    ]);
    // Only a centred dock splits Start off (dock.rs `configure`).
    if !(s.split_start && s.floating && !s.full_width) {
        m.push(switch(t("Line after Start", "Línea tras Inicio"), "", s.start_separator, Cmd::Set(Edit::StartSeparator)));
    }
    m.push(row(t("Customize Start…", "Personalizar Inicio…"), icon::BRUSH, Cmd::Settings("start", None)));
    m
}

/// The bar's own menu (its background): what's on it, its look, Windows' switches, and last, as on
/// Windows 11's taskbar, Task Manager and the settings. `q`: the states of its Windows / session switches.
pub fn dock_items(es: bool, s: &Settings, q: Quick) -> Vec<Item> {
    let t = tr(es);
    let look = || Cmd::Settings("look", None);
    let dock = || Cmd::Settings("dock", None);
    let styles = [
        ("glass", t("Liquid Glass", "Cristal líquido")),
        ("clear", t("Clear", "Transparente")),
        ("frosted", t("Frosted", "Esmerilado")),
        ("midnight", t("Midnight", "Medianoche")),
        ("black", t("Black", "Negro")),
        ("white", t("White", "Blanco")),
    ];
    let positions = [
        (Position::Bottom, t("Bottom", "Abajo")),
        (Position::Top, t("Top", "Arriba")),
        (Position::Left, t("Left", "Izquierda")),
        (Position::Right, t("Right", "Derecha")),
    ];
    // The four shapes of Settings' Bar page; Islands only has those with bubbles.
    let shapes = [(true, false, false, t("Centered", "Centrada")), (true, false, true, t("Spread out", "Separada")), (true, true, false, t("Full width", "Ancho completo")), (false, true, false, t("Attached to the edge", "Pegada al borde"))];
    let mut m = vec![
        Item::Header { title: "Z LAG Dock".into(), sub: String::new(), img: Image::default(), icon: "", logo: true },
        Item::Sep,
        switch(t("Lock the bar", "Bloquear la barra"), icon::LOCK, s.lock_bar, Cmd::Set(Edit::Lock)),
        row(t("Add or remove widgets…", "Añadir o quitar widgets…"), icon::WIDGETS, Cmd::Settings("widgets", None)),
        Item::Sep,
        Item::Row(Row {
            sub: positions.iter().map(|&(p, name)| row(name, if s.position == p { icon::CHECK } else { "" }, Cmd::Set(Edit::Position(p)))).collect(),
            cmd: None,
            ..entry(t("Bar position", "Posición de la barra"), icon::BAR, dock())
        }),
        Item::Row(Row {
            sub: styles.iter().map(|&(k, name)| row(name, if s.style == k { icon::CHECK } else { "" }, Cmd::Set(Edit::Style(k)))).collect(),
            cmd: None,
            ..entry(t("Bar style", "Estilo de la barra"), icon::PALETTE, look())
        }),
        Item::Row(Row {
            sub: shapes.iter().filter(|x| !s.islands() || (x.0 && !x.1)).map(|&(f, fw, sp, name)| row(name, if Edit::Shape(f, fw, sp).on(s) { icon::CHECK } else { "" }, Cmd::Set(Edit::Shape(f, fw, sp)))).collect(),
            cmd: None,
            ..entry(t("Bar shape", "Forma de la barra"), icon::WIDTH, dock())
        }),
        switch(t("Enlarge icons on hover", "Agrandar iconos al pasar el ratón"), icon::MAGNIFY, s.magnify, Cmd::Set(Edit::Magnify)),
        Item::Sep,
    ];
    // Windows' and the session's own switches (`Cmd::Switch`, not settings); one it can't read is left out.
    let switches = [
        (q.dark, t("Windows dark mode", "Modo oscuro de Windows"), icon::MOON, Switch::Dark),
        (q.icons, t("Show desktop icons", "Mostrar iconos del escritorio"), icon::DESKTOP, Switch::Icons),
        (Some(q.awake), t("Keep awake", "No suspender el PC"), icon::CUP, Switch::Awake),
    ];
    m.extend(switches.into_iter().filter_map(|(on, label, ic, w)| on.map(|on| switch(label, ic, on, Cmd::Switch(w, !on)))));
    m.extend([
        Item::Sep,
        row(t("Task Manager", "Administrador de tareas"), icon::GAUGE, Cmd::Launch("taskmgr.exe".into())),
        row(t("Z LAG Dock settings", "Ajustes de Z LAG Dock"), icon::SETTINGS, dock()),
    ]);
    m
}

/// Widget instance `id`'s menu. Empty: no such widget.
pub fn widget_items(es: bool, s: &Settings, id: &str) -> Vec<Item> {
    let s = &*laid_out(s);
    let t = tr(es);
    // Types the dock has (widgets::TYPES); parse already dropped the rest.
    let known = |w: &&WidgetInstance| widget_type(&w.kind).is_some();
    let Some(w) = s.widgets.iter().filter(known).find(|w| w.id == id) else { return Vec::new() };
    let card_of = |w: &WidgetInstance| -> Vec<&WidgetInstance> {
        s.widgets.iter().filter(|x| if w.place == Place::Bubble { x.place == Place::Bubble && card_key(x) == card_key(w) } else { x.id == w.id }).collect()
    };
    let name = |w: &WidgetInstance| widget_type(&w.kind).map_or("", |d| if es { d.es } else { crate::lang::en(d.en) });
    let edit = || Cmd::Settings("widgets", Some(w.id.clone()));
    let card = card_of(w);
    let at = card.iter().position(|x| x.id == w.id).unwrap_or(0);
    // Settings' names for them (ui/quick/sheet.slint).
    let places = [
        (Place::BeforeStart, t("Before Start", "Antes de Inicio")),
        (Place::Dock, t("After the apps", "Después de las apps")),
        (Place::Bubble, t("In a bubble", "En una burbuja")),
        (Place::Tray, t("In the tray", "En la bandeja")),
    ];
    let mut m = vec![
        Item::Header { title: name(w).into(), sub: String::new(), img: Image::default(), icon: widget_type(&w.kind).map_or("", |d| d.icon), logo: false },
        Item::Sep,
        row(t("Customize widget…", "Personalizar widget…"), icon::BRUSH, Cmd::Quick(w.id.clone())),
    ];
    // In the Islands design every widget is in one.
    if !s.islands() {
        m.push(Item::Row(Row {
            sub: places.iter().map(|&(p, name)| row(name, if w.place == p { icon::CHECK } else { "" }, Cmd::Set(Edit::Place(w.id.clone(), p)))).collect(),
            cmd: None,
            ..entry(t("Placement", "Ubicación"), icon::BAR, edit())
        }));
    }
    m.push(Item::Sep);
    if card.len() > 1 {
        if at > 0 {
            m.push(row(t("Move left in the group", "Mover a la izquierda en el grupo"), "M20 12H4m7-7-7 7 7 7", Cmd::Set(Edit::Move(w.id.clone(), false))));
        }
        if at + 1 < card.len() {
            m.push(row(t("Move right in the group", "Mover a la derecha en el grupo"), "M4 12h16m-7-7 7 7-7 7", Cmd::Set(Edit::Move(w.id.clone(), true))));
        }
        m.push(row(t("Take out of the group", "Sacar del grupo"), icon::TRAY_OUT, Cmd::Set(Edit::Leave(w.id.clone()))));
    }
    // Every other group (or lone widget) this one could join.
    let mut targets: Vec<(String, &WidgetInstance)> = Vec::new();
    for x in s.widgets.iter().filter(known).filter(|x| !card.iter().any(|c| c.id == x.id)) {
        let k = if x.place == Place::Bubble { card_key(x) } else { x.id.clone() };
        match targets.iter_mut().find(|t| t.0 == k) {
            Some(t) => t.1 = x,
            None => targets.push((k, x)),
        }
    }
    if !targets.is_empty() {
        let mut sub = Vec::with_capacity(targets.len());
        let mut counts = std::collections::HashMap::new();
        for (_, x) in targets {
            let members = card_of(x);
            let label = match members.as_slice() {
                [a, b] => format!("{} + {}", name(a), name(b)),
                [a, _, _, ..] => format!("{} + {}", name(a), members.len() - 1),
                _ => name(x).to_owned(),
            };
            let count = counts.entry(label.clone()).or_insert(0);
            *count += 1;
            let label = if *count > 1 { format!("{count} · {label}") } else { label };
            let icon = if members.len() > 1 { icon::WIDGETS } else { widget_type(&x.kind).map_or("", |d| d.icon) };
            sub.push(row(label, icon, Cmd::Set(Edit::Join(w.id.clone(), x.id.clone()))));
        }
        m.push(Item::Row(Row { sub, cmd: None, ..entry(t("Group with", "Agrupar con"), icon::WIDGETS, edit()) }));
    }
    // (Two separators in a row with nothing between them: one is enough.)
    if !matches!(m.last(), Some(Item::Sep)) {
        m.push(Item::Sep);
    }
    m.push(danger(t("Remove widget", "Quitar widget"), icon::TRASH, Cmd::Set(Edit::Remove(w.id.clone()))));
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(m: &[Item]) -> Vec<&str> {
        m.iter()
            .map(|i| match i {
                Item::Sep => "-",
                Item::Header { title, .. } => title,
                Item::Row(r) => &r.label,
            })
            .collect()
    }

    #[test]
    fn file_menus() {
        let m = start_file_items(true, r"C:\x\app.exe", "app.exe", Image::default(), None);
        assert_eq!(labels(&m), ["app.exe", "-", "Abrir", "Ejecutar como administrador", "Abrir ubicación del archivo", "-", "Copiar", "Copiar como ruta de acceso", "-", "Propiedades"]);
        // Pinnable: Windows' order, the pins between where it is and copying it.
        let m = start_file_items(true, r"C:\x\app.exe", "app.exe", Image::default(), Some((r"C:\x\app.exe".into(), "app".into(), true)));
        assert_eq!(
            labels(&m),
            ["app.exe", "-", "Abrir", "Ejecutar como administrador", "Abrir ubicación del archivo", "-", "Anclar a Inicio", "Desanclar de la barra de tareas", "-", "Copiar", "Copiar como ruta de acceso", "-", "Propiedades"]
        );
        let m = start_file_items(false, r"C:\x\notes.txt", "notes.txt", Image::default(), None);
        assert!(labels(&m).contains(&"Open with…") && !labels(&m).contains(&"Run as administrator"));
    }

    #[test]
    fn tray_icon_menus() {
        let m = system_items(true, System::Volume, false, false, false);
        assert_eq!(labels(&m), ["Abrir el mezclador de volumen", "Configuración de sonido", "Solucionar problemas de sonido", "-", "Personalizar icono…", "Personalizar panel…", "Mover a la barra"]);
        assert!(matches!(&m[5], Item::Row(r) if r.cmd == Some(Cmd::Settings("tray", Some("volume#panel".into())))));
        // Out on the bar: back. The bell has no panel; the microphone's icon stays in the tray.
        // Its click opens its panel: Windows' Quick settings are here.
        let l = system_items(true, System::Volume, false, false, true);
        assert!(matches!(&l[0], Item::Row(r) if r.label == "Abrir Configuración rápida" && r.cmd == Some(Cmd::QuickSettings("volume"))));
        let l = system_items(true, System::Notifications, true, false, false);
        assert!(labels(&l).contains(&"Mover a la bandeja") && !labels(&l).contains(&"Personalizar panel…"));
        assert_eq!(labels(&system_items(true, System::Mic, false, false, false)).last(), Some(&"Personalizar icono…"));
        // Windows' Do not disturb, as it is: a switch that keeps the menu up.
        let l = system_items(true, System::Notifications, false, true, false);
        assert!(l.iter().any(|i| matches!(i, Item::Row(r) if r.label == "No molestar" && r.check == Some(true) && r.cmd == Some(Cmd::Switch(Switch::Dnd, false)))));
        // An icon says one thing: no two rows of a menu share one.
        for s in [System::Volume, System::Network, System::Power, System::Bluetooth, System::Notifications, System::Mic, System::Awake, System::Keyboard] {
            let m = system_items(false, s, false, false, true);
            let icons: Vec<&str> = m.iter().filter_map(|i| if let Item::Row(r) = i { Some(r.icon) } else { None }).collect();
            assert_eq!(icons.iter().collect::<std::collections::HashSet<_>>().len(), icons.len(), "{:?}", labels(&m));
        }
    }

    #[test]
    fn windows81_quick_menu_and_tile_sizes() {
        // Windows 8.1's Win+X: its three groups in its order; Mobility Center and Hibernate only where they exist.
        let m = win_x_items(false, true, true);
        assert_eq!(
            labels(&m),
            ["Programs and Features", "Mobility Center", "Power Options", "Event Viewer", "System", "Device Manager", "Network Connections", "Disk Management", "Computer Management", "Command Prompt", "Command Prompt (Admin)", "-", "Task Manager", "Control Panel", "File Explorer", "Run", "-", "Shut down or sign out", "Desktop"]
        );
        let plain = win_x_items(false, false, false);
        assert_eq!(plain.len() + 1, m.len());
        assert!(!labels(&plain).contains(&"Mobility Center"));
        // Command Prompt (Admin) runs elevated; the power row is a submenu of Windows 8.1's order.
        assert!(matches!(&m[10], Item::Row(r) if r.cmd == Some(Cmd::Admin("cmd.exe".into()))));
        let Some(Item::Row(off)) = m.iter().rev().nth(1) else { panic!("no power row") };
        assert!(off.cmd.is_none());
        assert_eq!(labels(&off.sub), ["Sign out", "Sleep", "Hibernate", "Shut down", "Restart"]);
        let Some(Item::Row(off)) = plain.iter().rev().nth(1) else { panic!("no power row") };
        assert_eq!(labels(&off.sub), ["Sign out", "Sleep", "Shut down", "Restart"]);
        // The Start tile's menu is that one with the Windows 8.1 Start screen, the usual one otherwise.
        let w8 = Settings { start_menu: "win8".into(), ..Default::default() };
        assert!(!labels(&start_items(false, &w8)).contains(&"Open Start"));
        assert!(labels(&start_items(false, &Settings::default())).contains(&"Open Start"));
        // Resize: four sizes, the current one ticked (a size nobody stored is medium).
        let sizes: std::collections::BTreeMap<String, String> = [("a.exe".to_string(), "wide".to_string())].into_iter().collect();
        let Item::Row(r) = resize_row(false, "A.exe", &sizes) else { panic!("no row") };
        assert_eq!(labels(&r.sub), ["Small", "Medium", "Wide", "Large"]);
        let ticks: Vec<bool> = r.sub.iter().map(|i| matches!(i, Item::Row(x) if x.icon == icon::CHECK)).collect();
        assert_eq!(ticks, [false, false, true, false]);
        assert!(matches!(&r.sub[3], Item::Row(x) if x.cmd == Some(Cmd::TileSize("A.exe".into(), "large"))));
        let Item::Row(r) = resize_row(false, "b.exe", &sizes) else { panic!("no row") };
        assert!(matches!(&r.sub[1], Item::Row(x) if x.icon == icon::CHECK));
    }
}
