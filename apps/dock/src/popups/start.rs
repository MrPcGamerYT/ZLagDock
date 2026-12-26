//! Z LAG Dock's own Start menu, drawn by us, in one of these layouts (`startMenu`):
//! - "classic": Windows 7's. A white pane: pinned programs, frequent ones, "All Programs" (the
//!   Start Menu folders, expanding in place), search results under "Programs (N)" while typing;
//!   the search line under it. On the glass to its right: the user's picture over the top edge
//!   (a hovered place's icon instead), places, shut down and its submenu. The keyboard walks both
//!   columns (Right / Left between them).
//! - "grid": a centred panel in Windows 11's two-column look: the user, the search and power on
//!   top; every app A–Z under its letter on the left (the search's results there while typing);
//!   on the right a panel of pinned apps (then the most used) and a row of folders under them.
//! - "full": the whole monitor but the dock, darkened; search, a big grid, user and power top right.
//! - "search": a search box in the middle of the screen, for the keyboard: a big field, the pins and the
//!   most used under it, the results in their place while typing; the user, "All apps" and power at
//!   the bottom. It keeps its size whatever it shows.
//! - "board": cards. On the left the clock, the month and the folders; on the right the pins over the
//!   files opened lately and the most used, or one card with every app or the results.
//! - "side": a narrow panel down the whole side of the screen, or beside a vertical bar: the pins, then
//!   every app A–Z with an index of letters to jump to.
//! - "bento": blocks the user arranges: those lists and the panels of the widgets (bento.rs).
//!   These four (`Kind::cards`) are laid out by `arrange` for what they show; the arrow keys walk
//!   everything in them (`step`), the buttons too.
//! - "win10" (`Kind::Tiles`): Windows 10's: an icon rail (user, documents, pictures, settings, power),
//!   the A–Z list under letter headings, and groups of medium tiles (pins, most used) on the right.
//! - "win8" (`Kind::Win8`): Windows 8.1's Start screen, over the whole monitor, the bar too (the
//!   pointer at the bar's edge brings the bar up over it, as 8.1 Update does): the title, the
//!   user, power and search on top, groups of tiles in 4 sizes (pins, most used), each in its
//!   icon's colour, that scroll sideways (the wheel), and under the round arrow the Apps view:
//!   every app in columns, by name or most used, typing searches it. The tiles' sizes are
//!   `DockState::start_tile_sizes`.
//!
//! Same life as the context menu (menu.rs): one `Layered` window made on open and dropped on close
//! (the full one is monitor-sized: nothing of it outlives the close); it takes the focus, so it gets
//! the keyboard and `Msg::Deactivate` (a click anywhere else, Alt+Tab...) closes it. The app list is
//! the shell's Apps folder, re-read on a worker thread at each open (classic: its pins, frequent
//! programs, folders and the user's picture too); the last ones show meanwhile.
//! Every layout is the same code: a list of cells `cols` wide (classic: 1), fixed cell sizes,
//! icons asked at once for the cells on screen, and `ahead` for the rest, before the first open.
//! The search is a real Slint `TextInput` (caret, selection, clipboard, Ctrl+A / Backspace / Home...
//! are Slint's): the window forwards the pointer and the keys to it (`Layered::key` / `text`), and
//! `msg` reads the text back after each event. Right click on an app asks app.rs for its context
//! menu (`menu::start_app_items`); while that menu has the focus this window doesn't close.
//! Grid and full fade out on close (`dying`); classic closes at once.
// ponytail: typing is plain WM_CHAR: no IME composition, surrogate pairs (emoji) dropped.
mod layout; // where each kind of Start puts things, and what is under a point
mod lists; // the lists' lines, and the data a worker reads for them
mod search; // the search: apps, settings, files
mod input; // keys and pointer
mod view; // an open Start: its state onto start.slint
mod pour; // out of its island, in the Islands design
pub mod bento; // the blocks one: the grid, editing it, the widgets' panels in it

pub use layout::icon_size;
pub use search::crawl;
use layout::*;
use lists::*;
use search::*;
use crate::apps::Apps;
use crate::platform::{self, Button, Layered, Msg, resample};
use crate::popups::menu::{self, icon};
use crate::ui::{StartCard, StartLetter, StartPlace, StartRow, StartTile, StartUi};
use crate::widgets::{clock, grow::Origin};
use zlagdock_core::settings::{Position, Settings};
use zlagdock_core::shell::apps as core;
use zlagdock_core::shell::appsearch::{Index, Picks, STRONG, fold};
use zlagdock_core::shell::winsettings::{self, Catalog, Setting};
use zlagdock_core::shell::{applook, crawl, finder};
use zlagdock_core::shell::startdata::{self, Node, Prog, Recent};
use std::rc::Rc;
use slint::{ComponentHandle, Image, Model, ModelRc, SharedString, VecModel};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HWND, POINT, RECT, SIZE};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VIRTUAL_KEY, VK_BACK, VK_CONTROL, VK_DELETE, VK_DOWN, VK_END, VK_ESCAPE, VK_HOME, VK_LEFT, VK_RETURN, VK_RIGHT, VK_SHIFT, VK_UP};

/// What a right click in Start wants a menu for: an app (key, name), a file or folder (path, name).
pub enum Ctx {
    App(String, String),
    File(String, String),
}

/* ---------------- the window ---------------- */

struct Open {
    ui: StartUi,
    layer: Layered,
    /// Out of its island, or on its way there or back.
    pour: Option<super::pour::Pour>,
    g: Geo,
    scale: f32,
    hz: u32,
    es: bool,
    lang: String,
    q: String,
    /// Indexes into `Start::apps` matching `q`, best first.
    hits: Vec<usize>,
    /// How well the best of `hits` matches (`appsearch::STRONG`: a word typed): settings that
    /// match better than every app go before the apps.
    app_score: i32,
    /// The list's cells while searching (and Windows 8.1's / the full one's always): `results`.
    res: Vec<Res>,
    /// Files, folders and programs the Windows Search index found for (about) `q`: (path, name),
    /// best first. The last ones stay until the next query's arrive (`found`).
    files: Vec<(String, String)>,
    /// `q` searches inside files (`Search::inside`): only files, in the order found.
    inside: bool,
    /// Classic, not searching: the list (home or All Programs).
    lines: Vec<Line>,
    /// Classic: in All Programs (search box and board: "All apps"); its expanded folders; the power submenu open, its row count.
    tree: bool,
    expanded: HashSet<String>,
    sub: bool,
    nsub: usize,
    /// First cell on screen (a multiple of `g.cols`); the cell Enter launches.
    top: usize,
    /// Wheel turned that doesn't make a row yet (a touchpad sends a notch in small parts).
    wheel: i32,
    /// The scroll as drawn, in rows: glides to `top`'s row (`frame`); the first cell of `rows`
    /// (the row `pos` is in); the last glide step.
    pos: f32,
    first: usize,
    tick: Instant,
    /// It was scrolling at the last step.
    gliding: bool,
    /// When it opened.
    since: Instant,
    sel: usize,
    hot: Option<Hot>,
    fresh: bool,
    /// A context menu of ours has the focus: losing the activation isn't a click elsewhere.
    ctx: bool,
    /// Windows 10: the pinned tiles (box coords) and their group headings; whether a list row is
    /// picked (hovered / keys) — nothing is until then.
    tiles: Vec<Tile>,
    picked: bool,
    /// The tiles and their headings as drawn, each row's key beside it (`keep`): rows stay while
    /// their app does, so a pin moves, fades in or out instead of everything being redrawn.
    tile_model: Rc<VecModel<StartTile>>,
    tile_keys: Vec<String>,
    head_model: Rc<VecModel<StartTile>>,
    head_keys: Vec<String>,
    /// Rows added faded out, to fade in after the next frame; since when rows are fading out.
    reveal: Vec<String>,
    purge: Option<Instant>,
    /// Windows 8.1: the screen shown; how far it is scrolled sideways as drawn and where that is
    /// gliding to (px, content coordinates); the furthest it can go; whether the Apps view offers
    /// the sort button (it needs the most used list).
    view: View,
    sx: f32,
    sx_to: f32,
    max_sx: f32,
    sortable: bool,
    /// Windows 8.1, over the bar: the dock's bar (screen px), the screen edge it is at, and
    /// whether it is brought up over Start now (`edge`).
    bar: RECT,
    edge: Position,
    peek: bool,
    /// Search box, board, side panel: what `arrange` laid out; the board's month, from this one;
    /// the side panel's letters and the row each starts at.
    cells: Cells,
    month: i32,
    letters: Vec<(String, usize)>,
    /// Blocks: them, and where they and its buttons are.
    bento: bento::Bento,
    grid: bento::Grid,
}

#[derive(Default)]
pub struct Start {
    open: Option<Open>,
    /// A closed grid / full menu fading out, and since when.
    dying: Option<Open>,
    /// (name, key, folded name), A–Z: the last list read, kept between opens.
    apps: Vec<(String, String, String)>,
    /// `apps` as the search reads it (names, keywords, aliases), built with it.
    index: Index,
    /// What was picked from the search for each query (search.json), for its ranking.
    picks: Picks,
    /// The settings the search finds: Windows' own once they are read (winsettings.rs); until
    /// then, and on a Windows that keeps none, finder.rs' short table.
    sets: Option<Sets>,
    /// The settings' glyphs drawn so far (`set_icon`).
    glyphs: HashMap<(String, u32, u32), Image>,
    /// How the file search goes (the settings).
    search: Search,
    /// Classic's, kept between opens too: pins, frequent programs, All Programs, the user's
    /// picture (RGBA) and name.
    pins: Vec<Prog>,
    freq: Vec<Prog>,
    tree: Vec<Node>,
    pic: Option<(u32, u32, Vec<u8>)>,
    name: String,
    closed: Option<Instant>,
    /// The last closed window, hidden, for the next open (`park`).
    spare: Option<(StartUi, Layered)>,
    /// Windows 8.1's: the pinned tiles' sizes (state.json), the Apps view sorted by use (kept
    /// between opens).
    sizes: BTreeMap<String, String>,
    /// Apps added lately (startdata::recently_added), newest first: a group atop the lists, marked
    /// where they show.
    recent: Vec<Prog>,
    /// The board's: the files opened lately, newest first.
    files: Vec<Recent>,
    by_use: bool,
    /// Its list is `tree`, not `apps` (`warm`, `read`): whose icons to have ready.
    by_tree: bool,
    /// Windows 8.1: the bar is to come up over Start (true) or went back under it (false), for
    /// app.rs (`take_peek`).
    peeked: Option<bool>,
}

impl Start {
    /// The Start tile was clicked, on the dock whose bar is at `bar` (screen px): open or close.
    /// `from`: the island it pours out of.
    pub fn toggle(&mut self, apps: &mut Apps, bar: RECT, from: Option<Origin>, tile_x: i32, at: &menu::At, s: &Settings) {
        // The press on the tile already closed it (app.rs closes popups on any press on a dock):
        // that click, and only that one, must not open it again. (A window of time alone made the
        // next quick clicks do nothing until it ran out.)
        let just_closed = self.closed.take().is_some_and(|t| t.elapsed() < Duration::from_millis(500));
        if self.open.is_some() {
            self.close();
            self.closed = None;
            return;
        }
        if just_closed {
            return;
        }
        self.show(apps, bar, from, tile_x, at, s);
    }

    pub fn show(&mut self, apps: &mut Apps, bar: RECT, from: Option<Origin>, tile_x: i32, at: &menu::At, s: &Settings) {
        self.close();
        // Still on its way out: the same window comes back, from where it is in its island. Not hidden
        // meanwhile: it may still have the focus, and losing it (`Msg::Deactivate`, heard once open
        // again) closed it.
        let mut back = None;
        if let Some(mut d) = self.dying.take() {
            back = d.pour.take().map(|p| (p.dock, p.g));
            self.keep(d);
        }
        self.read(s, at.scale);
        self.build(apps, bar, from, tile_x, at, s);
        // Drawn before it shows: a kept window must not flash what it showed last time.
        let Some(o) = &mut self.open else { return };
        if let Some(p) = &mut o.pour {
            if let Some((_, g)) = back.filter(|b| b.0 == p.dock) {
                p.g = g;
                p.g.head(1.0);
            }
        }
        o.pour_on(0.0);
        o.layer.render();
        o.layer.show(true);
        o.layer.take_focus();
        o.layer.activate();
        o.tuck();
    }

    /// Before the first open: what it lists is read, and its icons (`ahead`), so that one is as
    /// quick as the rest. Read with nothing cached, 135 apps' icons took 5-10 s to appear.
    pub fn warm(&mut self, s: &Settings, scale: f32) {
        if s.start_menu != "windows" && self.open.is_none() {
            self.read(s, scale);
        }
    }

    /// Ask for the icons of everything it lists, behind any that is on screen.
    fn ahead(&self, apps: &mut Apps) {
        fn walk(nodes: &[Node], apps: &mut Apps) {
            for n in nodes {
                match n {
                    Node::Item(p) => apps.ahead(&p.key),
                    Node::Folder { kids, .. } => walk(kids, apps),
                }
            }
        }
        self.pins.iter().chain(&self.freq).chain(&self.recent).for_each(|p| apps.ahead(&p.key));
        if self.by_tree {
            walk(&self.tree, apps);
        } else {
            self.apps.iter().for_each(|a| apps.ahead(&a.1));
        }
    }

    /// Has a worker read what it lists: `frame` picks it up.
    fn read(&mut self, s: &Settings, scale: f32) {
        #[cfg(test)]
        if !self.apps.is_empty() {
            return; // invented ones: never this PC's
        }
        let kind = Kind::of(s);
        self.by_tree = matches!(kind, Kind::Classic | Kind::Tiles | Kind::Grid | Kind::Side | Kind::Bento);
        let pic_px = (48.0 * scale).round();
        // The blocks say themselves which lists there are.
        let blocks = if kind == Kind::Bento { bento::load(s) } else { Vec::new() };
        let has = |k: &str| blocks.iter().any(|b| b.kind == k);
        let frequent = if kind == Kind::Bento { has("used") || has("pins") } else { s.start_frequent };
        let recent = s.start_recent;
        if !frequent {
            self.freq.clear(); // not even until the worker's data arrives
        }
        let files = kind == Kind::Board && s.start_files || has("files");
        if !files {
            self.files.clear();
        }
        // Windows 8.1's Apps view sorts by use: it wants more of them than a menu's list. The three
        // of cards leave out those pinned.
        let want = if kind == Kind::Win8 { 30 } else if kind.cards() { 20 } else { 10 };
        std::thread::spawn(move || {
            // Only what changed since the last open is read again (startdata's stamps, a few ms):
            // the Apps folder and the Start Menu trees (~250 ms together) almost never have.
            let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
            let (stamp, used) = (startdata::apps_stamp(), startdata::used_stamp());
            let (mut c, fresh) = match cache.take() {
                Some(c) if c.stamp == stamp => (c, false),
                _ => {
                    let (all, targets): (Vec<(String, String)>, Vec<String>) = core::all_apps_targets().into_iter().map(|(n, k, t)| ((n, k), t)).unzip();
                    (Cache { stamp, used: None, all, targets, freq: Vec::new(), n: 0 }, true)
                }
            };
            let tree = fresh.then(|| startdata::programs_tree(&c.all));
            if frequent && (c.used != Some(used) || fresh || c.n != want) {
                (c.freq, c.used, c.n) = (startdata::frequent(want, &c.all), Some(used), want);
            }
            let freq = if frequent { c.freq.clone() } else { Vec::new() };
            // Windows' "Recently added": up to 3, new for a week.
            let recent = if recent { startdata::recently_added(&c.all, 7, 3) } else { Vec::new() };
            let d = Data { pins: startdata::start_pins(&c.all), freq, tree, pic: startdata::user_picture(pic_px as _), name: startdata::display_name(), sizes: startdata::tile_sizes(), picks: startdata::search_picks(), recent, files: if files { startdata::recent_files(10) } else { Vec::new() } };
            let list = fresh.then(|| (c.all.clone(), Index::new(c.all.iter().zip(&c.targets).map(|((n, k), t)| (n.as_str(), k.as_str(), t.as_str())))));
            *cache = Some(c);
            drop(cache);
            *DATA.lock().unwrap_or_else(|e| e.into_inner()) = Some(d);
            if list.is_some() {
                *LIST.lock().unwrap_or_else(|e| e.into_inner()) = list;
            }
            _ = slint::invoke_from_event_loop(|| {}); // wakes the UI thread: `frame` picks it up
        });
    }

    /// The window, laid out and filled with what the last open left, not shown yet.
    fn build(&mut self, apps: &mut Apps, bar: RECT, from: Option<Origin>, tile_x: i32, at: &menu::At, s: &Settings) {
        let (kind, frequent) = (Kind::of(s), s.start_frequent);
        // The last window, kept hidden, when there is one: no new window, DIB or Slint tree.
        let (ui, mut layer) = match self.spare.take() {
            Some(w) => w,
            None => {
                let (ui, win) = platform::create(|| StartUi::new().unwrap());
                ui.show().unwrap();
                #[cfg(not(test))]
                let layer = Layered::new(win);
                #[cfg(test)]
                let layer = Layered::headless(win);
                (ui, layer)
            }
        };
        let accent = crate::widgets::util::accent(&s);
        // The full one is always dark: light text over its dark backdrop; classic too (Windows 7's
        // glass is dark, its right column white text).
        crate::ui::panel(&ui);
        let flat = kind.cards() && crate::ui::flat(s); // the panels' flat look: dark, framed in the accent
        let user = core::user_name();
        // Windows 8.1 writes the name big and light (start.slint); the others 14 px semibold.
        let (name_px, name_wt) = if kind == Kind::Win8 { (20.0, 300) } else { (14.0, 600) };
        let name_w = crate::widgets::text_w(&user, name_px, name_wt).ceil().min(260.0);
        let from = from.filter(|_| !crate::ui::flat(s));
        let poured = from.and_then(|o| pour::fit(kind, &s.start_position, &o, at, name_w));
        // (Poured out, it's the panels' dark: glass.rs `surface`.)
        // (The widgets' panels are always dark: so are the blocks.)
        let light = (kind == Kind::Grid || kind.cards()) && kind != Kind::Bento && !flat && poured.is_none() && crate::bar::glass::is_light(&s.glass);
        ui.set_colors(menu::colors(light, accent));
        let es = crate::lang::is_es(&s.lang);
        let t = crate::lang::tr(es);
        // Windows' settings: read again if they changed (on a thread; here by the first keys).
        winsettings::refresh();
        self.load_sets(es);
        if self.glyphs.len() > 256 {
            self.glyphs.clear();
        }
        self.search = Search::new(s);
        ui.set_hint(if kind == Kind::Classic { t("Search programs and files", "Buscar programas y archivos") } else { t("Type to search", "Escribe para buscar") }.into());
        ui.set_user(user.into());
        // Hibernate only while it's on (powercfg /h): one quick powrprof call.
        let nsub = SUB.len() - !startdata::can_hibernate() as usize;
        let shut_label = t("Shut down", "Apagar");
        let shut_w = (10.0 + crate::widgets::text_w(shut_label, 12.0, 400) + 12.0).ceil();
        if kind == Kind::Classic {
            ui.set_pane_x(PANE[0]);
            ui.set_pane_y(PANE[1]);
            ui.set_pane_w(PANE[2]);
            ui.set_pane_h(PANE[3]);
            ui.set_more_y(MORE_Y);
            ui.set_places_x(PLACE_X);
            ui.set_places_w(PLACE_W);
            ui.set_seps(ModelRc::new(VecModel::from(PLACE_SEPS.iter().map(|&j| place_y(j) - 5.0).collect::<Vec<_>>())));
            ui.set_shut_label(shut_label.into());
            ui.set_shut_w(shut_w);
            ui.set_arrow_w(ARROW_W);
            let sub = SUB[..nsub].iter().enumerate().map(|(k, p)| StartPlace { y: sub_row(k), label: t(p.0, p.1).into(), icon: "".into() });
            ui.set_sub(ModelRc::new(VecModel::from(sub.collect::<Vec<_>>())));
            ui.set_sub_sep(sub_row(SUB_SEP) - 4.0);
            let [x, y, h] = Geo { shut_w, ..Geo::CLASSIC }.sub(nsub);
            ui.set_sub_x(x);
            ui.set_sub_y(y);
            ui.set_sub_w(SUB_W);
            ui.set_sub_h(h);
        }
        if kind == Kind::Grid {
            ui.set_pane_x(G_PANEL[0]);
            ui.set_pane_y(G_PANEL[1]);
            ui.set_pane_w(G_PANEL[2]);
            ui.set_pane_h(G_PANEL[3]);
            ui.set_places_x(g_places_x());
        }
        if kind.cards() {
            ui.set_empty(t("Nothing pinned yet. Right-click an app and choose Pin to Start.", "Aún no hay nada anclado. Haz clic derecho en una app y elige Anclar a Inicio.").into());
        }
        if matches!(kind, Kind::Tiles | Kind::Grid) || kind.cards() {
            let ([x, y, w, h], row) = if kind == Kind::Tiles { Geo::TILES } else { Geo::GRID }.tsub(); // (the cards' place: `lay`)
            let top = if kind == Kind::Tiles { 0.0 } else { 4.0 };
            let sub = flyout(kind).iter().enumerate().map(|(k, p)| StartPlace { y: top + k as f32 * row, label: t(p.0, p.1).into(), icon: p.2.into() });
            ui.set_sub(ModelRc::new(VecModel::from(sub.collect::<Vec<_>>())));
            ui.set_sub_x(x);
            ui.set_sub_y(y);
            ui.set_sub_w(w);
            ui.set_sub_h(h);
        }
        ui.set_power(ModelRc::new(VecModel::from(POWER.iter().map(|p| SharedString::from(p.2)).collect::<Vec<_>>())));
        let k = at.scale;
        ui.set_poured(poured.is_some());
        layer.cast = poured.as_ref().map(|p| p.3.closed());
        let (mut g, pos, size, pour) = match poured {
            Some((g, pos, size, p)) => (g, pos, size, Some(p)),
            None => {
                let (g, pos, size) = layout_at(kind, &s.start_position, tile_x, bar, at.edge, at.mon, k, name_w);
                (g, pos, size, None)
            }
        };
        g.shut_w = if kind == Kind::Classic { shut_w } else { 0.0 };
        // Windows 8.1's power menu: under its button, which depends on the screen's width.
        if kind == Kind::Win8 {
            let ([x, y, w, h], row) = g.tsub();
            let sub = TSUB.iter().enumerate().map(|(k, p)| StartPlace { y: 8.0 + k as f32 * row, label: t(p.0, p.1).into(), icon: p.2.into() });
            ui.set_sub(ModelRc::new(VecModel::from(sub.collect::<Vec<_>>())));
            ui.set_sub_x(x);
            ui.set_sub_y(y);
            ui.set_sub_w(w);
            ui.set_sub_h(h);
        }
        ui.set_kind(kind as i32);
        // Grid, board and Windows 10 rise a little from the dock's side as they fade in, the search box
        // from under it; the side panel comes in from its side of the screen. (Classic is there at once.)
        let left = pos.x + size.cx / 2 < (at.mon.left + at.mon.right) / 2;
        let from = if at.up { Position::Bottom } else { Position::Top };
        let (from, way) = match kind {
            Kind::Grid | Kind::Board | Kind::Bento => (from, 40.0),
            Kind::Tiles => (from, 14.0),
            Kind::Search => (Position::Bottom, 14.0),
            Kind::Side => (if left { Position::Left } else { Position::Right }, 24.0),
            _ => (from, 0.0),
        };
        ui.set_box_x(g.pad);
        ui.set_box_y(g.pad_y);
        ui.set_box_w(g.w);
        ui.set_box_h(g.h);
        ui.set_search_x(g.search[0]);
        ui.set_search_y(g.search[1]);
        ui.set_search_w(g.search[2]);
        ui.set_cell_w(g.cell_w);
        ui.set_cell_h(g.cell_h);
        ui.set_icon_size(g.icon);
        ui.set_thumb_x(match kind {
            Kind::Tiles => T_X - 10.0,
            Kind::Grid => g.list_x + g.cell_w + 2.0,
            _ => g.list_x + g.cols as f32 * g.cell_w + 4.0,
        });
        ui.set_power_x(g.power_x);
        ui.set_power_y(g.power_y);
        ui.set_user_x(g.user[0]);
        ui.set_user_y(g.user[1]);
        ui.set_user_w(g.user[2]);
        ui.set_label_x(g.label[0]);
        ui.set_label_y(g.label[1]);
        ui.set_label_w(g.label[2]);
        // Windows 8.1: the Start screen first, not scrolled, nothing pressed; (a kept window shows
        // what the last open left in these).
        ui.set_view(0);
        ui.set_scroll(0.0);
        ui.set_tile_down(-1);
        ui.set_arrow_lit(false);
        ui.set_bar_w(0.0);
        ui.set_more_label("".into());
        layer.place(pos, size, k);
        layer.solid(); // a kept window last faded out letting clicks through
        if pour.is_some() || kind == Kind::Classic { layer.here() } else { layer.come(from, way) }
        // Lower than the room it has, it stands on the bar.
        let sit = match at.edge {
            Position::Bottom => 1.0,
            Position::Top => 0.0,
            _ => match s.start_position.as_str() {
                "left" => 0.0,
                "right" => 1.0,
                _ => 0.5,
            },
        };
        let bento = bento::Bento::new(&ui, if kind == Kind::Bento { bento::load(s) } else { Vec::new() }, sit);
        let (tile_model, head_model) = (Rc::new(VecModel::default()), Rc::new(VecModel::default()));
        ui.set_tiles(ModelRc::from(tile_model.clone()));
        ui.set_tile_heads(ModelRc::from(head_model.clone()));
        self.open = Some(Open { ui, layer, pour, g, scale: k, hz: at.hz, es, lang: s.lang.clone(), q: String::new(), hits: Vec::new(), app_score: 0, res: Vec::new(), files: Vec::new(), inside: false, lines: Vec::new(), tree: false, expanded: HashSet::new(), sub: false, nsub: if kind == Kind::Classic { nsub } else { flyout(kind).len() }, top: 0, wheel: 0, pos: 0.0, first: 0, tick: Instant::now(), gliding: false, since: Instant::now(), sel: 0, hot: None, fresh: true, ctx: false, tiles: Vec::new(), picked: false, tile_model: tile_model.clone(), tile_keys: Vec::new(), head_model: head_model.clone(), head_keys: Vec::new(), reveal: Vec::new(), purge: None, view: View::Start, sx: 0.0, sx_to: 0.0, max_sx: 0.0, sortable: frequent, bar, edge: at.edge, peek: false, cells: Cells::default(), month: 0, letters: Vec::new(), bento, grid: Default::default() });
        self.peeked = None;
        self.face();
        self.filter(apps);
    }

    pub fn close(&mut self) {
        stop_finding();
        self.blocks_done(); // closed while editing: what was done stays
        if let Some(mut o) = self.open.take() {
            self.closed = Some(Instant::now());
            // Grid and full fade out first (the window lets clicks through meanwhile).
            if let Some(p) = &mut o.pour {
                p.g.head(0.0);
                o.layer.click_through();
                self.dying = Some(o);
            } else if o.g.kind != Kind::Classic && !o.fresh {
                o.ui.set_leaving(true);
                o.ui.set_shown(false);
                o.layer.go();
                self.dying = Some(o);
            } else {
                self.park(o);
            }
        }
    }

    /// Hide a closed window and keep it for the next open.
    fn park(&mut self, o: Open) {
        o.layer.show(false);
        self.keep(o);
    }

    /// Keep a closed window for the next open, back at its starting point. The full one is dropped:
    /// its monitor-sized DIB is too much memory to keep for a rare open.
    fn keep(&mut self, o: Open) {
        if matches!(o.g.kind, Kind::Full | Kind::Win8) {
            return;
        }
        o.layer.forward(Msg::Leave, o.scale); // no hover left over from the last pointer
        // `leaving` off first: with both off nothing animates (start.slint).
        o.ui.set_leaving(false);
        o.ui.set_shown(false);
        let Open { ui, mut layer, .. } = o;
        layer.uncast();
        self.spare = Some((ui, layer));
    }

    /// Start pins changed (its context menu): read them again and redraw the list.
    pub fn reload_pins(&mut self, apps: &mut Apps) {
        let all: Vec<(String, String)> = self.apps.iter().map(|(n, k, _)| (n.clone(), k.clone())).collect();
        self.pins = startdata::start_pins(&all);
        self.sizes = startdata::tile_sizes();
        self.lay();
        self.relist();
        self.rows(apps);
    }

    /// The context menu this window asked for is gone: after a pick, close. Dismissed by a click
    /// outside Start, Start goes too (as Windows'); by Esc or a click on Start, it takes the focus
    /// back. Without the focus it would never hear the next click elsewhere (`Msg::Deactivate`)
    /// and stay open: if Windows doesn't give it back, close.
    pub fn menu_done(&mut self, picked: bool) {
        use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_ESCAPE};
        use windows::Win32::UI::WindowsAndMessaging::{GetCursorPos, GetForegroundWindow};
        let Some(o) = self.open.as_mut().filter(|o| o.ctx) else { return };
        o.ctx = false;
        let mut p = POINT::default();
        unsafe { _ = GetCursorPos(&mut p) };
        let g = o.g;
        let (x, y) = ((p.x - o.layer.pos.x) as f32 / o.scale - g.pad, (p.y - o.layer.pos.y) as f32 / o.scale - g.pad_y);
        let on_start = o.on_box(x, y);
        let esc = unsafe { GetAsyncKeyState(VK_ESCAPE.0 as i32) } != 0;
        if picked || !(on_start || esc) {
            return self.close();
        }
        o.layer.take_focus();
        o.tuck();
        if unsafe { GetForegroundWindow() } != o.layer.hwnd {
            self.close();
        }
    }

    /// Back above the dock (which raises itself on pointer entry), for the layouts that sit on the
    /// bar or cover it (Windows 10's, 8.1's, the full one): the dock's window would draw over their
    /// edge. The others stand clear of the bar and stay under the dock, so the hovered app's name
    /// shows over them as the previews do. Not while Windows 8.1's lets the bar up over it.
    pub fn raise(&self) {
        if let Some(o) = self.open.as_ref().filter(|o| !o.peek && o.pour.is_none() && matches!(o.g.kind, Kind::Tiles | Kind::Win8 | Kind::Full)) {
            o.layer.raise();
        }
    }

    /// Windows 8.1: Some(true) when the bar is to be brought up over Start now (the pointer reached
    /// the bar's edge of the screen). Start goes back over it by itself.
    pub fn take_peek(&mut self) -> Option<bool> {
        self.peeked.take()
    }

    /// The poured one a frame further (the docks' step comes next, with [`Start::poured`]).
    pub fn grow(&mut self, now: Instant) {
        if let Some(p) = self.open.as_mut().or(self.dying.as_mut()).and_then(|o| o.pour.as_mut()) {
            p.g.step(now);
        }
    }

    fn pouring(&self) -> Option<&super::pour::Pour> {
        self.open.as_ref().or(self.dying.as_ref())?.pour.as_ref()
    }

    /// How far out of dock `dock`'s island it is.
    pub fn poured(&self, dock: HWND) -> f32 {
        self.pouring().filter(|p| p.dock == dock).map_or(0.0, |p| p.g.t().max(0.0))
    }

    /// It's on its way out, or back.
    pub fn growing(&self) -> bool {
        self.pouring().is_some_and(|p| p.g.moving())
    }

    /// After dock `d`'s step: where its island is now.
    pub fn follow(&mut self, d: &crate::bar::dock::Dock) {
        for o in self.open.iter_mut().chain(&mut self.dying) {
            if let Some(p) = o.pour.as_mut().filter(|p| p.dock == d.hwnd())
                && let Some(r) = d.start_origin()
            {
                p.follow(r.rect, o.layer.pos, o.scale);
            }
        }
    }

    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// Its windows, the one closing first.
    pub fn layers(&self) -> impl Iterator<Item = &Layered> {
        self.dying.iter().chain(&self.open).map(|o| &o.layer)
    }

    /// The name of an app it lists, to search for.
    pub fn a_name(&self) -> &str {
        self.pins.first().map(|p| p.name.as_str()).or(self.apps.first().map(|a| a.0.as_str())).unwrap_or_default()
    }

    pub fn owns(&self, h: HWND) -> bool {
        self.open.as_ref().is_some_and(|o| o.layer.hwnd == h)
    }

    /// Icons arrived (`Apps::take_icons`): show them.
    pub fn icons(&mut self, apps: &mut Apps) {
        self.rows(apps);
    }

    /// Classic's list while not searching: home, or All Programs with its expanded folders.
    /// Windows 10's and the grid's: every app under its letter.
    fn relist(&mut self) {
        let Some(o) = &mut self.open else { return };
        match o.g.kind {
            Kind::Classic => {
                o.lines = if o.tree { Vec::new() } else { home(&self.pins, &self.freq) };
                if o.tree {
                    flat(&self.tree, "", 0, &o.expanded, &mut o.lines);
                }
            }
            Kind::Tiles | Kind::Grid | Kind::Side | Kind::Bento => {
                o.lines = if o.q.is_empty() { lettered(&self.tree, &o.expanded, &self.recent, if o.es { "Agregadas recientemente" } else { crate::lang::en("Recently added") }) } else { Vec::new() };
                // A folder opening keeps the selection on it (`filter` sends it to the top first).
                o.sel = o.sel.min(o.lines.len().saturating_sub(1));
                o.skip_heads(true);
                if o.g.kind == Kind::Side {
                    // The letters' headings, not "Recently added".
                    let mut heads = o.lines.iter().enumerate().filter(|(_, l)| l.head && l.name.chars().count() == 1);
                    o.letters = std::iter::from_fn(|| heads.next().map(|(i, l)| (l.name.clone(), i))).collect();
                }
            }
            _ => {}
        }
    }

    /// Search box, board, side panel: laid out for what they show now (`arrange`), on start.slint.
    fn lay(&mut self) {
        let Some(o) = self.open.as_mut().filter(|o| o.g.kind.cards()) else { return };
        let t = crate::lang::tr(o.es);
        let show = if !o.q.is_empty() { Show::Found } else if o.tree { Show::All } else { Show::Home };
        let more = if show == Show::All { t("Back", "Atrás") } else { t("All apps", "Todas las apps") };
        let more_w = crate::widgets::text_w(more, 13.0, 400) + 40.0; // its arrow and padding
        let files: Vec<Prog> = self.files.iter().map(|r| r.prog.clone()).filter(|f| !self.pins.iter().any(|p| p.key.eq_ignore_ascii_case(&f.key))).collect();
        let names = [t("Pinned", "Fijadas"), t("Most used", "Más usadas"), t("Recent files", "Archivos recientes")];
        let lists = Lists { pins: &self.pins, freq: &self.freq, files: &files, names };
        if o.g.kind == Kind::Bento {
            (o.g, o.cells, o.grid) = bento::arrange(&o.g, show, &lists, more_w, &o.bento, o.bento.btns(o.es));
            if o.pour.is_none() {
                o.g.pad_y = (PAD + (o.g.tall - o.g.h) * o.bento.sit).round();
                o.ui.set_box_y(o.g.pad_y);
            }
            o.tiles = o.cells.tiles.clone();
            o.bento_chrome();
        } else {
            (o.g, o.cells) = arrange(&o.g, show, &lists, more_w);
        }
        if let Some(p) = &o.pour {
            o.g.pad_y = pour::top(p, &o.g);
            o.ui.set_box_y(o.g.pad_y);
        }
        let (g, c, ui) = (o.g, &o.cells, &o.ui);
        let card = |[x, y, w, h]: [f32; 4]| StartCard { x, y, w, h };
        ui.set_home(show == Show::Home);
        ui.set_box_h(g.h);
        ui.set_cards(ModelRc::new(VecModel::from(c.cards.iter().copied().map(card).collect::<Vec<_>>())));
        ui.set_clock_card(card(c.clock));
        ui.set_cal_card(card(c.cal));
        ui.set_empty_card(card(c.empty));
        ui.set_more_card(card(c.at(Hot::More)));
        ui.set_more_label(more.into());
        ui.set_more_kind((show == Show::All) as i32);
        ui.set_all_label(if show == Show::All { t("All apps", "Todas las apps") } else { t("Results", "Resultados") }.into());
        (ui.set_cell_w(g.cell_w), ui.set_cell_h(g.cell_h), ui.set_icon_size(g.icon));
        (ui.set_user_y(g.user[1]), ui.set_power_y(g.power_y));
        let ([x, y, ..], _) = g.tsub();
        (ui.set_sub_x(x), ui.set_sub_y(y));
        ui.set_thumb_x(match g.kind {
            Kind::Side => g.w - 9.0,
            Kind::Search => g.w - 8.0,
            Kind::Bento if show == Show::Home => g.list_x + g.cell_w + 6.0,
            _ => g.w - B_PAD - 8.0,
        });
        // The board's folders: as many as it has room for.
        let places = c.controls.iter().filter_map(|(h, r)| match h {
            Hot::Rail(k) => Some(StartPlace { y: r[1], label: t(G_PLACES[*k].0, G_PLACES[*k].1).into(), icon: G_PLACES[*k].2.into() }),
            _ => None,
        });
        ui.set_places(ModelRc::new(VecModel::from(places.collect::<Vec<_>>())));
        o.calendar();
    }

    /// The user's picture (or their initial); classic: and name in its right column.
    fn face(&self) {
        let Some(o) = &self.open else { return };
        let px = ((match o.g.kind {
            Kind::Classic => 48.0,
            Kind::Win8 => 40.0,
            _ => 30.0,
        }) * o.scale)
            .round() as u32;
        let pic = self.pic.as_ref().filter(|(w, h, p)| *w > 0 && *h > 0 && p.len() >= (w * h * 4) as usize);
        o.ui.set_pic(pic.map_or_else(Image::default, |(w, h, p)| Image::from_rgba8(resample::resize(p, *w, *h, px, px))));
        let name = if self.name.is_empty() { core::user_name() } else { self.name.clone() };
        o.ui.set_initial(name.chars().next().map(|c| c.to_uppercase().collect::<String>()).unwrap_or_default().into());
        if matches!(o.g.kind, Kind::Tiles | Kind::Grid) {
            // The grid's sit in a row (start.slint places them by index); the rail's at their y.
            let y = |k: usize| if o.g.kind == Kind::Tiles { rail_y(k + 1) } else { G_PLACES_Y };
            let rail = launchers(o.g.kind).iter().enumerate().map(|(k, p)| StartPlace { y: y(k), label: if o.es { p.1 } else { crate::lang::en(p.0) }.into(), icon: p.2.into() });
            o.ui.set_places(ModelRc::new(VecModel::from(rail.collect::<Vec<_>>())));
            return;
        }
        if o.g.kind != Kind::Classic {
            return;
        }
        let places: Vec<StartPlace> = PLACES.iter().enumerate().map(|(j, p)| StartPlace { y: place_y(j), label: if j == 0 { name.as_str() } else if o.es { p.1 } else { crate::lang::en(p.0) }.into(), icon: "".into() }).collect();
        o.ui.set_places(ModelRc::new(VecModel::from(places)));
    }

    /// The cells on screen (icons asked only for these), the scrollbar, the highlights.
    fn rows(&mut self, apps: &mut Apps) {
        let Some(o) = &mut self.open else { return };
        let g = o.g;
        if g.kind == Kind::Win8 {
            return self.win8_view(apps);
        }
        let px = (g.icon * o.scale).round() as u32;
        let n = o.total();
        let (es, listing) = (o.es, o.listing());
        let lang = o.lang.clone();
        let t = crate::lang::tr(es);
        let search = match (self.search.inside(&o.q), es) {
            (Some(t), true) => format!("Buscar dentro de archivos: “{t}”"),
            (Some(t), false) => format!("Search inside files for “{t}”"),
            (None, true) => format!("Buscar archivos: “{}”", o.q),
            (None, false) => format!("Search files for “{}”", o.q),
        };
        let (list, sets, glyphs) = (&self.apps, self.sets.as_ref().map(|s| &s.cat.list), &mut self.glyphs);
        // A setting's glyph, in the rows' text colour: black on classic's white pane.
        let fg = if g.kind == Kind::Classic { slint::Color::from_rgb_u8(0, 0, 0) } else { o.ui.get_colors().fg };
        let small = g.icon <= 20.0;
        let is_new = |k: &str| self.recent.iter().any(|p| p.key == k); // "Recently added"
        // From the row `pos` is in, one more than fit: while gliding the next one comes in (the
        // list is clipped to its rows in start.slint).
        o.first = o.pos.floor() as usize * g.cols;
        let pos = o.pos;
        let v: Vec<StartRow> = (o.first..n.min(o.first + g.cols * (g.rows + 1)))
            .map(|i| {
                let (x, y) = (g.list_x + (i % g.cols) as f32 * g.cell_w, g.list_y + ((i / g.cols) as f32 - pos) * g.cell_h);
                let row = |label: &str, img| StartRow { x, y, indent: 0.0, label: label.into(), sub: Default::default(), img, search: false, folder: false, open: false, sep: false, head: false, recent: false };
                if listing {
                    let l = &o.lines[i];
                    let img = if l.folder.is_some() || l.head { Image::default() } else { apps.icon_at(&l.key, px) };
                    // Programs_indent=-5: a level is the icon's 20 px less 5.
                    return StartRow { indent: l.depth as f32 * 15.0, folder: l.folder.is_some(), open: l.folder == Some(true), sep: l.sep, head: l.head, recent: !l.head && l.folder.is_none() && is_new(&l.key), ..row(&l.name, img) };
                }
                match &o.res[i] {
                    Res::Head(h) => StartRow { head: true, ..row(h, Image::default()) },
                    &Res::App(a) => StartRow { recent: is_new(&list[a].1), ..row(&list[a].0, apps.icon_at(&list[a].1, px)) },
                    // A setting: its own glyph, as Windows shows it (`set_icon`).
                    &Res::Page(p) => match sets.and_then(|l| l.get(p)) {
                        Some(s) => row(&s.name, set_icon(s, px, small, fg, glyphs, apps)),
                        None => row("", Image::default()),
                    },
                    &Res::File(f) => StartRow { sub: if matches!(g.kind, Kind::Search | Kind::Board) { folder_of(&o.files[f].0).into() } else { Default::default() }, ..row(&o.files[f].1, apps.icon_at(&o.files[f].0, px)) },
                    Res::More => StartRow { search: true, ..row(&search, Image::default()) },
                }
            })
            .collect();
        o.ui.set_rows(ModelRc::new(VecModel::from(v)));
        o.ui.set_list_top(g.list_y);
        o.ui.set_list_h(g.rows as f32 * g.cell_h);
        // (Those of cards keep theirs while the list is in their place.)
        // When a file was opened, beside its name.
        let when = |k: &str| self.files.iter().find(|r| r.prog.key == k).map(|r| clock::stamp(&lang, &r.when).into()).unwrap_or_default();
        if g.kind == Kind::Bento {
            if o.home() {
                o.blocks(apps, !self.pins.is_empty(), &when);
            }
        } else if matches!(g.kind, Kind::Tiles | Kind::Grid) || (g.kind.cards() && o.home()) {
            let (tiles, heads) = if g.kind.cards() {
                (o.cells.tiles.clone(), o.cells.heads.clone())
            } else {
                let tg = if g.kind == Kind::Grid { &G_GEO } else { &T_GEO };
                let (tiles, heads) = tile_cells(tg, &self.pins, &self.freq, t("Pinned", "Fijadas"), t("Most used", "Más usadas"));
                (tiles, heads.into_iter().map(|(y, l)| (0.0, y, l)).collect())
            };
            let cell = |c: &Tile| StartTile { x: c.x, y: c.y, w: c.w, h: c.h, label: c.name.as_str().into(), sub: when(&c.key), ..Default::default() };
            let cells = tiles.iter().map(|c| (c.key.clone(), cell(c))).collect();
            let heads = heads.into_iter().map(|(x, y, l)| (l.clone(), StartTile { x, y, label: l.into(), ..Default::default() })).collect();
            let fading = keep(&o.tile_model, &mut o.tile_keys, &mut o.reveal, cells) | keep(&o.head_model, &mut o.head_keys, &mut o.reveal, heads);
            if fading && o.purge.is_none() {
                o.purge = Some(Instant::now());
            }
            // Icons: asked for each tile still without one (they arrive later: `icons`).
            for (i, k) in o.tile_keys.iter().enumerate() {
                let r = o.tile_model.row_data(i).unwrap();
                if r.img.size().width == 0 {
                    // 32 px over its name, 24 in a row (start.slint `AppCell`).
                    let img = apps.icon_at(k, ((if r.w > 2.0 * r.h { 24.0 } else { 32.0 }) * o.scale).round() as u32);
                    if img.size().width > 0 {
                        o.tile_model.set_row_data(i, StartTile { img, ..r });
                    }
                }
            }
            o.retile();
        }
        if o.ui.get_query().as_str() != o.q {
            o.ui.set_query(o.q.as_str().into()); // the × / a new search: the field follows
        }
        // Classic's bottom row: ▸ "All Programs", ◂ "Back", or (typing) 🔍 "See more results".
        let (more, kind) = if g.kind != Kind::Classic { ("", 0) } else if !listing { (t("See more results", "Ver más resultados"), 2) } else if o.tree { (t("Back", "Atrás"), 1) } else { (t("All Programs", "Todos los programas"), 0) };
        if !g.kind.cards() {
            o.ui.set_more_label(more.into());
            o.ui.set_all_label(if listing { t("All", "Todas") } else { t("Results", "Resultados") }.into());
            o.ui.set_more_kind(kind);
        }
        // The side panel's letters, the one the list is at marked; they are its scrollbar.
        let rail = g.rail(o.letters.len()).filter(|_| listing);
        if let Some([x, y, h]) = rail {
            let at = o.letters.iter().rposition(|l| l.1 as f32 <= o.pos + 0.5).unwrap_or(0);
            let letters = o.letters.iter().enumerate().map(|(i, l)| StartLetter { x, y: y + i as f32 * h, h, label: l.0.as_str().into(), on: i == at });
            o.ui.set_letters(ModelRc::new(VecModel::from(letters.collect::<Vec<_>>())));
        } else {
            o.ui.set_letters(Default::default());
        }
        let rows = n.div_ceil(g.cols);
        let h = g.rows as f32 * g.cell_h;
        let thumb = if rows > g.rows && rail.is_none() { (h * g.rows as f32 / rows as f32).max(24.0) } else { 0.0 };
        o.ui.set_thumb_h(thumb);
        o.ui.set_thumb_y(g.list_y + if rows > g.rows { (h - thumb) * o.pos / (rows - g.rows) as f32 } else { 0.0 });
        o.sync(apps);
    }

    /// Windows 8.1: draw the screen shown, scrolled `sx`. The Start screen: the tiles in content
    /// coordinates (start.slint scrolls them; `keep` glides one that moves or changes size), their
    /// logos, the scrollbar. Apps: the columns on screen, their x already scrolled.
    fn win8_view(&mut self, apps: &mut Apps) {
        let Some(o) = &mut self.open else { return };
        let (g, sc) = (o.g, o.scale);
        let t = crate::lang::tr(o.es);
        let n = o.total();
        if o.ui.get_query().as_str() != o.q {
            o.ui.set_query(o.q.as_str().into()); // the arrow / Esc: the field follows
        }
        let start = o.view == View::Start;
        o.ui.set_view(o.view as i32);
        o.ui.set_heading(if start { t("Start", "Inicio") } else { t("Apps", "Aplicaciones") }.into());
        let right = if start {
            let (tiles, heads, right) = w8_cells(&g, &self.pins, &self.freq, &self.sizes, t("Pinned", "Fijadas"), t("Most used", "Más usadas"));
            let cell = |c: &Tile| StartTile { x: c.x, y: c.y, w: c.w, h: c.h, label: c.name.as_str().into(), ..Default::default() };
            let cells = tiles.iter().map(|c| (c.key.clone(), cell(c))).collect();
            let heads = heads.into_iter().map(|(x, y, l)| (l.clone(), StartTile { x, y, label: l.into(), ..Default::default() })).collect();
            let fading = keep(&o.tile_model, &mut o.tile_keys, &mut o.reveal, cells) | keep(&o.head_model, &mut o.head_keys, &mut o.reveal, heads);
            if fading && o.purge.is_none() {
                o.purge = Some(Instant::now());
            }
            // Logos: asked for each tile whose own isn't the size its tile wants (they arrive
            // later: `icons`; a tile that was resized wants another size).
            for (i, k) in o.tile_keys.iter().enumerate() {
                let r = o.tile_model.row_data(i).unwrap();
                let px = ((if r.w < 100.0 { W8_ICON_S } else { W8_ICON }) * sc).round() as u32;
                if r.img.size().width != px {
                    let img = apps.icon_at(k, px);
                    if img.size().width > 0 {
                        // Its colour from its icon (Windows 8.1's desktop tiles); the accent for a grey one.
                        let bg = w8_color(&img);
                        o.tile_model.set_row_data(i, StartTile { bg: bg.unwrap_or_default(), tinted: bg.is_some(), img, ..r });
                    }
                }
            }
            o.retile();
            right
        } else {
            let pitch = W8_APP_W + W8_APP_GAP;
            let first = ((o.sx - W8_LEFT) / pitch).floor().max(0.0) as usize * g.rows;
            let last = n.min(first + ((g.w / pitch).ceil() as usize + 2) * g.rows);
            o.first = first;
            let px = (W8_APP_ICON * sc).round() as u32;
            let (list, sets, glyphs) = (&self.apps, self.sets.as_ref().map(|s| &s.cat.list), &mut self.glyphs);
            let fg = slint::Color::from_rgb_u8(255, 255, 255); // on the accent: white, as the names
            let is_new = |k: &str| self.recent.iter().any(|p| p.key == k); // "Recently added"
            let v: Vec<StartRow> = (first..last)
                .filter_map(|i| {
                    // No headings nor "search files" cell here: apps, settings and files in a row.
                    let (label, key, setting) = match *o.res.get(i)? {
                        Res::App(a) => (list[a].0.as_str(), list[a].1.as_str(), None),
                        Res::Page(p) => {
                            let s = sets?.get(p)?;
                            (s.name.as_str(), "", Some(s))
                        }
                        Res::File(f) => (o.files[f].1.as_str(), o.files[f].0.as_str(), None),
                        _ => return None,
                    };
                    let img = match setting {
                        Some(s) => set_icon(s, px, false, fg, glyphs, apps),
                        None => apps.icon_at(key, px),
                    };
                    let (x, y) = (W8_LEFT + (i / g.rows) as f32 * pitch - o.sx, g.list_y + (i % g.rows) as f32 * g.cell_h);
                    Some(StartRow { x, y, indent: 0.0, label: label.into(), sub: Default::default(), img, search: false, folder: false, open: false, sep: false, head: false, recent: matches!(o.res[i], Res::App(_)) && is_new(key) })
                })
                .collect();
            o.ui.set_rows(ModelRc::new(VecModel::from(v)));
            o.ui.set_list_top(g.list_y);
            o.ui.set_list_h(g.rows as f32 * g.cell_h);
            W8_LEFT + n.div_ceil(g.rows) as f32 * pitch - W8_APP_GAP
        };
        // How far it scrolls: to the last column, with the left margin on its right too.
        o.max_sx = (right + W8_LEFT - g.w).max(0.0);
        (o.sx_to, o.sx) = (o.sx_to.min(o.max_sx), o.sx.min(o.max_sx));
        o.ui.set_scroll(o.sx);
        // The thin scrollbar along the bottom, between the margins.
        let track = g.w - 2.0 * W8_LEFT;
        let thumb = if o.max_sx > 0.0 && track > 0.0 { (track * g.w / (o.max_sx + g.w)).max(24.0).min(track) } else { 0.0 };
        o.ui.set_bar_w(thumb);
        o.ui.set_bar_x(W8_LEFT + if o.max_sx > 0.0 { (track - thumb) * o.sx / o.max_sx } else { 0.0 });
        // The sort button's label (Apps view; with the most used list on).
        let label = match (start, o.sortable, self.by_use) {
            (false, true, true) => t("by most used", "por más usadas"),
            (false, true, false) => t("by name", "por nombre"),
            _ => "",
        };
        o.ui.set_more_label(label.into());
        o.sync(apps);
    }

    /// After Slint's timers ran: fresh data, then draw.
    pub fn frame(&mut self, apps: &mut Apps) {
        // The scroll glides to its row: ~95 % of the way in 130 ms, at any frame rate.
        let glide = self.open.as_mut().is_some_and(|o| {
            let target = (o.top / o.g.cols) as f32;
            // (The first step after a rest is one refresh; after that, however long the last took.)
            let dt = o.tick.elapsed().as_secs_f32().min(if o.gliding { 0.05 } else { 1.0 / o.hz.max(30) as f32 });
            o.tick = Instant::now();
            o.gliding = o.sx != o.sx_to || o.pos != target;
            // Windows 8.1 scrolls sideways, in px: the same glide, a little slower.
            let side = o.sx != o.sx_to;
            if side {
                o.sx = o.sx_to + (o.sx - o.sx_to) * (-dt / 0.06).exp();
                if (o.sx - o.sx_to).abs() < 0.5 {
                    o.sx = o.sx_to;
                }
            }
            if o.pos == target {
                return side;
            }
            o.pos = target + (o.pos - target) * (-dt / 0.045).exp();
            if (o.pos - target).abs() < 0.005 {
                o.pos = target;
            }
            true
        });
        if glide {
            self.rows(apps);
        }
        let data = DATA.lock().unwrap_or_else(|e| e.into_inner()).take();
        let mut read = data.is_some();
        if let Some(d) = data {
            (self.pins, self.freq, self.pic, self.name, self.sizes, self.recent, self.files) = (d.pins, d.freq, d.pic, d.name, d.sizes, d.recent, d.files);
            // Read once: after that this process is the only one writing them.
            if self.picks.0.is_empty() {
                self.picks = d.picks;
            }
            if let Some(t) = d.tree {
                self.tree = t;
            }
            self.face();
            self.filter(apps);
        }
        let fresh = LIST.lock().unwrap_or_else(|e| e.into_inner()).take();
        read |= fresh.is_some();
        if let Some((list, index)) = fresh {
            self.index = index;
            self.apps = list
                .into_iter()
                .map(|(n, k)| {
                    let f = fold(&n);
                    (n, k, f)
                })
                .collect();
            // Classic's list doesn't show these until something is typed (and that re-filters):
            // don't send it back to the top meanwhile.
            if !self.open.as_ref().is_some_and(|o| o.listing() && o.g.kind == Kind::Classic) {
                self.filter(apps);
            }
        }
        if read {
            self.ahead(apps); // after what's on screen asked for its own
        }
        self.found(apps);
        let faded = self.dying.as_mut().is_some_and(|d| {
            d.pour_on(d.pour.as_ref().map_or(0.0, |p| p.dt));
            d.layer.render();
            d.pour.as_ref().map_or(!d.layer.passing(), |p| p.g.gone())
        });
        if let Some(d) = self.dying.take_if(|_| faded) {
            self.park(d);
        }
        let Some(o) = &mut self.open else { return };
        o.time();
        o.pour_on(o.pour.as_ref().map_or(0.0, |p| p.dt));
        // Poured, the whole of it comes in: its tiles are there from the start.
        if o.fresh && o.pour.is_some() {
            o.fade_in();
        }
        o.layer.render();
        if std::mem::take(&mut o.fresh) {
            o.ui.set_shown(true);
        }
        // Windows may have kept the app in front all the same: again while it comes up, so what's
        // typed goes to the search.
        if !o.ctx && o.since.elapsed() < Duration::from_millis(600) && !o.layer.focused() {
            o.layer.take_focus();
            o.tuck();
        }
        // Drawn faded out once: now they fade in. Gone ones done fading: dropped.
        o.fade_in();
        if o.purge.is_some_and(|t| t.elapsed() >= Duration::from_millis(220)) {
            o.purge = None;
            o.drop_gone();
        }
    }

    /// The refresh rate to animate at while it fades in or out (None: still).
    pub fn animating(&self) -> Option<u32> {
        self.open.as_ref().filter(|o| o.fresh || !o.reveal.is_empty() || o.purge.is_some() || o.pos != (o.top / o.g.cols) as f32 || o.sx != o.sx_to || o.pouring() || o.layer.passing() || o.layer.win.has_active_animations()).map(|o| o.bento.fps.filter(|_| o.idle() && !o.layer.passing()).map_or(o.hz, |f| f.min(o.hz))).or(self.dying.as_ref().map(|d| d.hz))
    }
}

#[cfg(test)]
pub(crate) mod tests;
