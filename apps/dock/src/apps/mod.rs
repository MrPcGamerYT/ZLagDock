//! The dock's app icons: pinned apps (state.json) + running ones (zlagdock-core's window list,
//! re-read on `Event::Windows`, never polled), one list per dock (`perMonitor`), the user's order,
//! icons extracted on a worker thread, the Start button's look, and what a click does.
//! The rows themselves (animation, drag, the Slint model) live in tiles.rs.
//! Folders (settings `folders`): a folder is one tile in the order (`folder:<id>`); open on the
//! bar, its apps follow it as tiles of their own (`AppTile::inside`), in a capsule the dock draws;
//! its face and the requests from timers are folder.rs.
pub mod folder;
pub mod tiles;
use crate::bar::dock::Monitor;
use zlagdock_core::shell::apps::{self, Win};
use zlagdock_core::shell::{flyouts, taskband, tray::Rgba};
use zlagdock_core::bus::{Event, emit};
use zlagdock_core::settings::{self, AppLook, DockState, Folder, Pin, Settings, load_state, update_state};
use std::collections::BTreeMap;
use slint::{Color, Image, Rgba8Pixel, SharedPixelBuffer, Timer, TimerMode};
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock, mpsc};
use std::time::{Duration, Instant};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};

/// A closed app's tile shrinks away this long before it leaves the list.
const LEAVE: Duration = Duration::from_millis(260);
/// How long the pointer rests on a folder before `folderHover` opens it.
const HOVER_OPEN: Duration = Duration::from_millis(180);
/// Extra px between the Start button and the first app when the separator shows
/// (the 1 px line + 2 × 6 px margin + 2 × 4 px flex gap, minus the usual single gap).
pub const SEP_EXTRA: f32 = 17.0;

/// One window of an app.
#[derive(Clone)]
pub struct Wn {
    pub hwnd: isize,
    pub minimized: bool,
    pub title: String,
    /// Top-left of its monitor (physical px).
    pub mon: (i32, i32),
}

pub struct AppTile {
    /// Stable per app for the session: the row keeps its animation when the list reorders.
    pub id: u32,
    /// `shell:AppsFolder\<AUMID>` or the exe path: groups windows and launches the app.
    pub app: Rc<str>,
    /// Pin name, else its first window's title, else the exe name.
    pub name: Rc<str>,
    pub img: Image,
    /// How much bigger than the tile `img` draws: a styled icon has room for its effects
    /// around it (core applook `ROOM`), else 1.
    pub room: f32,
    /// Bumped when `img` changed.
    pub rev: u32,
    /// Its windows on this dock's monitor, in a stable order (by HWND): one dot each, and the
    /// lit dot moves to whichever is in front without the others reshuffling.
    pub wins: Vec<Wn>,
    /// Its front-most window (what a click on a background app brings up).
    pub recent: isize,
    /// Closed and unpinned: shrinking away.
    pub leaving: bool,
    pub band: Band,
    /// A folder's tile: its id (`app` is then `folder:<id>`, `img` its face, `wins` its apps' windows).
    pub folder: Option<Rc<str>>,
    /// An app shown out of this open folder (in its capsule).
    pub inside: Option<Rc<str>>,
    /// A folder's tile: its apps are out on the bar.
    pub open: bool,
    /// A folder's tile: how many apps it holds, for its badge (0: no badge).
    pub count: usize,
    /// Asked to start, no window yet (a folder's tile: one of its apps).
    pub starting: bool,
    /// A folder's colour, also on its apps' tiles while it's open (alpha 0: the bar's own).
    pub tint: Color,
}

impl AppTile {
    /// A folder's tile, closed or open.
    pub fn is_folder(&self) -> bool {
        self.folder.is_some()
    }
}

/// Taskbar button state (core `taskband`): a window's, or a tile's from its windows'.
#[derive(Clone, Default, PartialEq)]
pub struct Band {
    /// TBPFLAG (0: no progress).
    pub state: u32,
    pub progress: f32,
    /// An overlay is set; `overlay` is empty when its icon couldn't be read (the tile draws a dot).
    pub badge: bool,
    pub overlay: Image,
    /// The number on the badge (core `Button::label`; "": the overlay, or a dot).
    pub label: String,
    pub flash: bool,
}

impl Band {
    /// A tile from its windows: flashing if any is, the first one's progress and the first badge.
    fn of<'a>(wins: impl Iterator<Item = &'a Band> + Clone) -> Band {
        let mut t = Band { flash: wins.clone().any(|b| b.flash), ..Band::default() };
        if let Some(b) = wins.clone().find(|b| b.state != 0) {
            (t.state, t.progress) = (b.state, b.progress);
        }
        if let Some(b) = wins.clone().find(|b| b.badge) {
            (t.badge, t.overlay, t.label) = (true, b.overlay.clone(), b.label.clone());
        }
        t
    }
}

/// The Start button's look, from the settings.
pub struct Start {
    /// A glyph of ui/apps/start.slint, "Z LAG Dock" or "custom" (with `image`).
    pub icon: String,
    pub image: Image,
    pub color: Color,
    pub accent: Color,
    /// A line between Start and the apps.
    pub separator: bool,
    /// Bumped when anything here changed.
    pub rev: u32,
    data: String,
}

struct Meta {
    id: u32,
    img: Image,
    room: f32,
    rev: u32,
    ask: Ask,
}

/// Whether an icon was requested from the worker.
#[derive(Clone, Copy, PartialEq)]
enum Ask {
    No,
    /// Before anything shows it (`Apps::ahead`): behind those on screen.
    Ahead,
    Yes,
}

impl Meta {
    /// Request `app`'s icon if it isn't yet; one requested ahead goes first once it's to be shown (`now`).
    fn ask(&mut self, app: &str, px: i32, looks: &BTreeMap<String, AppLook>, accent: &str, now: bool) {
        if self.ask == Ask::No || now && self.ask == Ask::Ahead {
            self.ask = if now { Ask::Yes } else { Ask::Ahead };
            request(app, px, drawn_look(looks, app).as_ref(), accent, now);
        }
    }
}

/// What one dock shows.
struct View {
    key: String,
    /// Its monitor's top-left, to match `Win::monitor`.
    origin: (i32, i32),
    tiles: Vec<AppTile>,
    leaving: Vec<(Rc<str>, Instant)>,
}

pub struct Apps {
    views: Vec<View>,
    /// Every open window, all monitors.
    wins: Vec<(Rc<str>, Wn)>,
    pub active: isize,
    state: DockState,
    per_monitor: bool,
    pub start: Start,
    meta: HashMap<Rc<str>, Meta>,
    next_id: u32,
    /// Icon size to extract, physical px (the largest a magnified icon gets).
    icon_px: i32,
    /// HWND → app key: the AUMID lookup costs ~ms per window, the list is re-read on every title change.
    keys: HashMap<isize, String>,
    /// HWND → fallback key when `app_key` returned `None` (avoids re-running Toolhelp32 on every title change).
    fallbacks: HashMap<isize, String>,
    /// Re-reads the list once the first leaving tile is due.
    timer: Timer,
    /// HWND → its taskbar button state (only windows that have one).
    bands: HashMap<isize, Band>,
    /// Per app: the user's name and icon (settings `appLooks`), and the accent "accent" means there.
    looks: BTreeMap<String, AppLook>,
    accent: String,
    /// Settings `folders` and how they behave (`folder*`); texts in Spanish.
    folders: Vec<Folder>,
    fcfg: folder::Cfg,
    es: bool,
    /// Folders open on the bar: (dock key, folder id).
    open: Vec<(String, String)>,
    /// Folders closing: their apps shrink back into them until `LEAVE` has passed.
    closing: Vec<(String, String, Instant)>,
    /// Each folder's face and what it was made from (`face_sig`), by folder id; its own picture
    /// decoded, with the data URL it came from.
    faces: HashMap<String, (u64, Image)>,
    ficons: HashMap<String, (String, Image)>,
    /// `apps::program_of` per key (lowercase), asked once: `link_windows`.
    progs: HashMap<String, Option<String>>,
    /// Hover mode: opens the folder under the pointer / closes the open ones once it rests / left.
    hover_t: Timer,
    /// A folder the pointer rested on, to open as a panel (dock key, folder id): app.rs takes it.
    panel_asked: Option<(String, String)>,
    /// An app dragged out of a folder's panel, not let go yet (`carry`): the folders, pins and
    /// orders before it, to put it back.
    carried: Option<(Vec<Folder>, DockState)>,
}

/// `app`'s look, if the user gave it one (keys compared as app keys are). Not "All apps"'s.
fn look_of<'a>(looks: &'a BTreeMap<String, AppLook>, app: &str) -> Option<&'a AppLook> {
    looks.iter().find(|(k, _)| *k != settings::ALL_APPS && same(k, app)).map(|(_, l)| l)
}

/// The look `app`'s icon is drawn with: its own when it changes the icon, else "All apps"'s
/// (`appLooks["*"]`: effects and size, never an image), else none.
fn drawn_look(looks: &BTreeMap<String, AppLook>, app: &str) -> Option<AppLook> {
    match look_of(looks, app).filter(|l| l.draws()) {
        Some(l) => Some(l.clone()),
        None => looks.get(settings::ALL_APPS).filter(|g| g.draws()).map(|g| AppLook { name: String::new(), image: String::new(), ..g.clone() }),
    }
}

fn same(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

fn basename(app: &str) -> &str {
    let app = app.strip_prefix("proc:").unwrap_or(app);
    let f = app.rsplit(['\\', '/']).next().unwrap_or(app);
    f.strip_suffix(".exe").or_else(|| f.strip_suffix(".EXE")).unwrap_or(f)
}

impl Apps {
    pub fn new(icon_px: i32) -> Self {
        let mut a = Apps {
            views: Vec::new(),
            wins: Vec::new(),
            active: 0,
            state: load_state(),
            per_monitor: false,
            start: Start { icon: "grid".into(), image: Image::default(), color: Color::from_argb_u8(0xeb, 255, 255, 255), accent: Color::from_rgb_u8(0x4f, 0x9d, 0xff), separator: true, rev: 0, data: String::new() },
            meta: HashMap::new(),
            next_id: 0,
            icon_px,
            keys: HashMap::new(),
            fallbacks: HashMap::new(),
            timer: Timer::default(),
            bands: HashMap::new(),
            looks: BTreeMap::new(),
            accent: String::new(),
            folders: Vec::new(),
            fcfg: folder::Cfg::default(),
            es: false,
            open: Vec::new(),
            closing: Vec::new(),
            faces: HashMap::new(),
            ficons: HashMap::new(),
            progs: HashMap::new(),
            hover_t: Timer::default(),
            panel_asked: None,
            carried: None,
        };
        a.set_settings(&settings::get());
        a
    }

    /// `pins` (name, key) on a bar of its own, without this PC's windows.
    #[cfg(test)]
    pub fn invented(icon_px: i32, pins: &[(String, String)]) -> Self {
        let mut a = Apps::new(icon_px);
        a.state = DockState { pins: pins.iter().map(|p| zlagdock_core::settings::Pin { app: p.1.clone(), name: p.0.clone() }).collect(), ..Default::default() };
        // The first three open.
        a.wins = pins.iter().take(3).enumerate().map(|(i, p)| (intern(&mut a.meta, &mut a.next_id, &p.1), Wn { hwnd: i as isize + 1, minimized: false, title: p.0.clone(), mon: (0, 0) })).collect();
        a.active = 1;
        a.views = vec![View { key: "main".into(), origin: (0, 0), tiles: Vec::new(), leaving: Vec::new() }];
        a.rebuild();
        a
    }

    /// The docks that exist (one per monitor, from `dock::monitors()`).
    pub fn set_docks(&mut self, mons: &[Monitor]) {
        self.views = mons.iter().map(|m| View { key: m.key.clone(), origin: (m.rect.left, m.rect.top), tiles: Vec::new(), leaving: Vec::new() }).collect();
        self.refresh();
    }

    /// Keep each view's monitor origin in sync when a monitor's bounds change without its key changing.
    pub fn update_origins(&mut self, mons: &[Monitor]) {
        let mut changed = false;
        for m in mons {
            if let Some(v) = self.views.iter_mut().find(|v| v.key == m.key) {
                let origin = (m.rect.left, m.rect.top);
                if v.origin != origin {
                    v.origin = origin;
                    changed = true;
                }
            }
        }
        if changed {
            self.rebuild();
        }
    }

    /// New icon size (settings / DPI changed): extract again when it grows (old ones stay until then).
    pub fn set_icon_px(&mut self, px: i32) {
        if px > self.icon_px {
            self.icon_px = px;
            for (k, m) in self.meta.iter_mut().filter(|(_, m)| m.ask != Ask::No) {
                m.ask = Ask::No;
                m.ask(k, px, &self.looks, &self.accent, false); // the tiles' go first: `rebuild`
            }
            self.rebuild();
        }
    }

    /// `perMonitor` and the Start button's look.
    pub fn set_settings(&mut self, s: &Settings) {
        let accent = hex(&s.accent).unwrap_or(self.start.accent);
        let color = match s.start_color.as_str() {
            // The bar's text colour, so it's seen on a light glass too.
            "auto" if crate::bar::glass::is_light(&s.glass) => Color::from_argb_u8(0xeb, 0x15, 0x17, 0x1c),
            "auto" => Color::from_argb_u8(0xeb, 255, 255, 255),
            "accent" => accent,
            c => hex(c).unwrap_or(accent),
        };
        let new_image = s.start_image != self.start.data;
        if new_image {
            self.start.data = s.start_image.clone();
            self.start.image = data_url_image(&s.start_image).unwrap_or_default();
        }
        // "custom" without a usable image shows the logo, like startImage().
        let icon = if s.start_icon == "custom" && self.start.image.size().width == 0 { "Z LAG Dock" } else { &s.start_icon };
        let sep = s.start_separator && !(s.split_start && s.floating && !s.full_width); // only centred docks split Start off
        if new_image || icon != self.start.icon || color != self.start.color || accent != self.start.accent || sep != self.start.separator {
            self.start.icon = icon.into();
            (self.start.color, self.start.accent, self.start.separator) = (color, accent, sep);
            self.start.rev += 1;
        }
        if s.per_monitor != self.per_monitor {
            self.per_monitor = s.per_monitor;
            self.rebuild();
        }
        if s.app_looks != self.looks || s.accent != self.accent {
            // Icons drawn again where their look (or the accent it may use) changed; names on rebuild.
            let mut again = Vec::new();
            for (k, m) in self.meta.iter_mut().filter(|(_, m)| m.ask != Ask::No) {
                let (new, old) = (drawn_look(&s.app_looks, k), drawn_look(&self.looks, k));
                if new != old || (s.accent != self.accent && new.is_some()) {
                    m.ask = Ask::No;
                    again.push(k.clone());
                }
            }
            (self.looks, self.accent) = (s.app_looks.clone(), s.accent.clone());
            again.iter().for_each(|k| self.ahead(k)); // the tiles' go first: `rebuild`
            self.rebuild();
        }
        let (fc, es) = (folder::Cfg::of(s), crate::lang::is_es(&s.lang));
        if s.folders != self.folders || fc != self.fcfg || es != self.es {
            // Apps no folder holds any more (taken out or their folder deleted in Settings) go
            // back on the bar as pins, where their folder was: nothing pinned is lost.
            let freed: Vec<(String, String)> = self
                .folders
                .iter()
                .flat_map(|f| f.apps.iter().map(move |a| (a.clone(), f.id.clone())))
                .filter(|(a, _)| !s.folders.iter().any(|f| f.apps.iter().any(|x| same(x, a))))
                .collect();
            (self.folders, self.fcfg, self.es) = (s.folders.clone(), fc, es);
            let folders = &self.folders;
            self.open.retain(|(_, id)| !fc.panel && folders.iter().any(|f| f.id == *id));
            self.closing.retain(|(_, id, _)| folders.iter().any(|f| f.id == *id));
            self.faces.retain(|id, _| folders.iter().any(|f| f.id == *id));
            self.ficons.retain(|id, _| folders.iter().any(|f| f.id == *id));
            if !freed.is_empty() {
                self.unfold(&freed);
                self.save();
            }
            self.rebuild();
        }
    }

    /// Pin `apps` that left their folder ((app, folder id)) where the folder is (or was) on the bar.
    fn unfold(&mut self, apps: &[(String, String)]) {
        // Each right after the folder: the last first, so they keep their order.
        for (a, fid) in apps.iter().rev() {
            if !self.state.pins.iter().any(|p| same(&p.app, a)) {
                let name = self.name_of(a);
                self.state.pins.push(Pin { app: a.clone(), name });
            }
            let key = format!("{}{fid}", folder::KEY);
            let place = |l: &mut Vec<String>| {
                l.retain(|x| !same(x, a));
                let at = l.iter().position(|x| *x == key).map_or(l.len(), |i| i + 1);
                l.insert(at, a.clone());
            };
            place(&mut self.state.layout);
            self.state.layouts.values_mut().for_each(place);
        }
    }

    /// What to call `app` when it has no tile to read it from: the user's name for it, its pin's,
    /// Start's, else its file.
    fn name_of(&self, app: &str) -> String {
        if let Some(n) = look_of(&self.looks, app).map(|l| l.name.as_str()).filter(|n| !n.is_empty()) {
            return n.to_string();
        }
        if let Some(p) = self.state.pins.iter().find(|p| same(&p.app, app)) {
            return p.name.clone();
        }
        listed_name(app).unwrap_or_else(|| basename(app).to_string())
    }

    /// This dock's tiles, in order (apps only; Start is the dock's own).
    pub fn view(&self, key: &str) -> &[AppTile] {
        self.views.iter().find(|v| v.key == key).map_or(&[], |v| &v.tiles)
    }

    /// Re-read the window list (on `Event::Windows`). True if what the docks show changed.
    pub fn refresh(&mut self) -> bool {
        // What the folders' timers asked (folder.rs `ask`): they wake the loop this way.
        for a in folder::take() {
            match a {
                folder::Ask::Open(k, id) => self.set_open(&k, &id, true),
                folder::Ask::OpenAt(k, i) => {
                    if let Some(id) = self.view(&k).get(i).and_then(|t| t.folder.as_deref().map(str::to_string)) {
                        self.set_open(&k, &id, true);
                    }
                }
                folder::Ask::Panel(k, id) => self.panel_asked = Some((k, id)),
                folder::Ask::Close(k) => {
                    let ids: Vec<String> = self.open.iter().filter(|(d, _)| *d == k).map(|(_, id)| id.clone()).collect();
                    ids.iter().for_each(|id| self.set_open(&k, id, false));
                }
            }
        }
        let keys = &mut self.keys;
        let fallbacks = &mut self.fallbacks;
        let snap = apps::list_windows_with(|h| {
            let k = h.0 as isize;
            if let Some(s) = keys.get(&k) {
                return Some(s.clone());
            }
            if let Some(s) = apps::app_key(h) {
                fallbacks.remove(&k);
                keys.insert(k, s.clone());
                return Some(s);
            }
            Some(fallbacks.entry(k).or_insert_with(|| apps::fallback_key(h)).clone())
        });
        keys.retain(|k, _| snap.windows.iter().any(|w| w.hwnd == *k));
        fallbacks.retain(|k, _| snap.windows.iter().any(|w| w.hwnd == *k));
        if snap.windows.iter().any(|w| !self.wins.iter().any(|(_, o)| o.hwnd == w.hwnd)) {
            apps::started(true);
        }
        self.active = snap.active;
        self.wins = snap.windows.into_iter().map(|w: Win| (intern(&mut self.meta, &mut self.next_id, &w.app), Wn { hwnd: w.hwnd, minimized: w.minimized, title: w.title, mon: w.monitor })).collect();
        self.link_windows();
        self.rebuild()
    }

    /// Windows whose app no pin or folder names, while a pin or a folder's app that names the same
    /// program another way has none: they're that one's (an app put in a folder from Start's list,
    /// by its Apps-folder entry, and its window, by its program file). Same program: `program_of`.
    fn link_windows(&mut self) {
        let named: Vec<String> = self.state.pins.iter().map(|p| p.app.clone()).chain(self.folders.iter().flat_map(|f| f.apps.iter().cloned())).collect();
        let lonely: Vec<usize> = (0..self.wins.len()).filter(|&i| !named.iter().any(|n| same(n, &self.wins[i].0))).collect();
        if lonely.is_empty() {
            return;
        }
        let free: Vec<String> = named.into_iter().filter(|n| !self.wins.iter().any(|(w, _)| same(w, n))).collect();
        if free.is_empty() {
            return;
        }
        let progs = &mut self.progs;
        let mut prog = |k: &str| progs.entry(k.to_ascii_lowercase()).or_insert_with(|| apps::program_of(k)).clone();
        for i in lonely {
            let Some(pw) = prog(&self.wins[i].0) else { continue };
            if let Some(m) = free.iter().find(|m| prog(m).is_some_and(|pm| apps::same_program(&pw, &pm))) {
                self.wins[i].0 = intern(&mut self.meta, &mut self.next_id, m);
            }
        }
    }

    /// `Event::Taskband`: read the windows' button states again. True if a tile changed.
    pub fn set_bands(&mut self) -> bool {
        let image = |i: Rgba| Image::from_rgba8(SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(&i.px, i.w, i.h));
        self.bands = taskband::buttons()
            .into_iter()
            .map(|(h, b)| (h, Band { state: b.state, progress: b.progress, badge: b.badge, overlay: b.overlay.map(image).unwrap_or_default(), label: b.label, flash: b.flash }))
            .collect();
        self.rebuild()
    }

    /// The lists from the windows, pins, folders and layouts. Doesn't save:
    /// order is only persisted when the user changes it.
    fn rebuild(&mut self) -> bool {
        let now = Instant::now();
        let (per, px) = (self.per_monitor && self.views.len() > 1, self.icon_px);
        let mut changed = false;
        // Folders whose apps finished shrinking back in.
        self.closing.retain(|c| now.duration_since(c.2) < LEAVE);
        let mut wake: Option<Duration> = self.closing.iter().map(|c| LEAVE.saturating_sub(now.duration_since(c.2)) + Duration::from_millis(5)).min();
        let wins = &self.wins;
        let bands = &self.bands;
        let (looks, accent) = (&self.looks, &self.accent);
        let (folders, fc, es) = (&self.folders, self.fcfg, self.es);
        let (open, closing) = (&self.open, &self.closing);
        let st = &mut self.state;
        let pins = &st.pins;
        let in_folder = |a: &str| folders.iter().any(|f| f.apps.iter().any(|x| same(x, a)));
        let folder_of = |a: &str| a.strip_prefix(folder::KEY).and_then(|id| folders.iter().find(|f| f.id == id));
        for v in &mut self.views {
            let layout = if per && v.key != "main" { st.layouts.entry(v.key.clone()).or_default() } else { &mut st.layout };
            let origin = v.origin;
            let mine = |m: (i32, i32)| !per || m == origin;
            let running = |a: &str| wins.iter().any(|(k, w)| mine(w.mon) && same(k, a));
            // A folder's place is its key; the apps in it have none of their own (they leave at
            // once: they went into the folder, they didn't close). A folder deleted goes at once too.
            layout.retain(|a| if a.starts_with(folder::KEY) { folder_of(a).is_some() } else { !in_folder(a) });
            v.leaving.retain(|(a, _)| !in_folder(a));
            let keep = |a: &str| a.starts_with(folder::KEY) || pins.iter().any(|p| same(&p.app, a)) || running(a);
            v.leaving.retain(|(a, t)| {
                if keep(a) {
                    return false; // reopened mid-exit
                }
                if now.duration_since(*t) < LEAVE {
                    return true;
                }
                layout.retain(|x| !same(x, a)); // done shrinking
                false
            });
            for a in layout.iter() {
                if !keep(a) && !v.leaving.iter().any(|(l, _)| same(l, a)) {
                    v.leaving.push((a.as_str().into(), now));
                }
            }
            wake = v.leaving.iter().map(|(_, t)| LEAVE.saturating_sub(now.duration_since(*t)) + Duration::from_millis(5)).chain(wake).min();
            let mut next: Vec<String> = layout.iter().filter(|a| keep(a) || v.leaving.iter().any(|(l, _)| same(l, a))).cloned().collect();
            for a in pins.iter().map(|p| &*p.app).chain(wins.iter().filter(|(_, w)| mine(w.mon)).map(|(k, _)| &**k)) {
                if !in_folder(a) && !next.iter().any(|n| same(n, a)) {
                    next.push(a.into());
                }
            }
            // A folder not on this bar yet (made in Settings): after the pinned apps.
            for f in folders {
                let k = format!("{}{}", folder::KEY, f.id);
                if !next.contains(&k) {
                    let at = next.iter().rposition(|n| n.starts_with(folder::KEY) || pins.iter().any(|p| same(&p.app, n))).map_or(0, |i| i + 1);
                    next.insert(at, k);
                }
            }
            if *layout != next {
                *layout = next;
            }

            // One app's tile (`inside`: shown out of that open folder).
            let tile = |meta: &mut HashMap<Rc<str>, Meta>, next_id: &mut u32, a: &str, inside: Option<Rc<str>>, leaving: bool, tint: Color| -> AppTile {
                let app = intern(meta, next_id, a);
                let m = meta.get_mut(&app).unwrap();
                m.ask(a, px, looks, accent, true);
                // EnumWindows order: front-most first.
                let mut ws: Vec<Wn> = wins.iter().filter(|(k, w)| mine(w.mon) && same(k, a)).map(|(_, w)| w.clone()).collect();
                let own = look_of(looks, a).map(|l| l.name.as_str()).filter(|n| !n.is_empty());
                let name: Rc<str> = match (own, pins.iter().find(|p| same(&p.app, a))) {
                    (Some(n), _) => n.into(),
                    (None, Some(p)) => p.name.as_str().into(),
                    (None, None) => match ws.first().map(|w| w.title.as_str()).filter(|t| !t.is_empty()) {
                        Some(t) => t.into(),
                        None => listed_name(a).unwrap_or_else(|| basename(a).to_string()).into(),
                    },
                };
                let recent = ws.first().map_or(0, |w| w.hwnd);
                ws.sort_by_key(|w| w.hwnd);
                let band = Band::of(ws.iter().filter_map(|w| bands.get(&w.hwnd)));
                let starting = ws.is_empty() && apps::starting(a);
                AppTile { id: m.id, app, name, img: m.img.clone(), room: m.room, rev: m.rev, wins: ws, recent, leaving, band, folder: None, inside, open: false, count: 0, starting, tint }
            };
            let clear = Color::from_argb_u8(0, 0, 0, 0);
            let mut tiles = Vec::with_capacity(layout.len());
            for a in layout.iter() {
                let Some(f) = folder_of(a) else {
                    let leaving = v.leaving.iter().any(|(l, _)| same(l, a));
                    tiles.push(tile(&mut self.meta, &mut self.next_id, a, None, leaving, clear));
                    continue;
                };
                let fid: Rc<str> = f.id.as_str().into();
                let is_open = open.iter().any(|(k, id)| *k == v.key && *id == f.id);
                let is_closing = !is_open && closing.iter().any(|(k, id, _)| *k == v.key && *id == f.id);
                let tint = folder::tint(&f.color, accent);
                // With `out`, its running apps sit after it, not in it.
                let members: Vec<&String> = f.apps.iter().filter(|x| !(fc.out && running(x))).collect();
                let mut minis = Vec::with_capacity(4);
                let mut sig = std::hash::DefaultHasher::new();
                for x in members.iter().take(4) {
                    let k = intern(&mut self.meta, &mut self.next_id, x);
                    let m = self.meta.get_mut(&k).unwrap();
                    m.ask(x, px, looks, accent, true);
                    std::hash::Hash::hash(&(m.id, m.rev), &mut sig);
                    // The icon itself: the folder's face gets the effects as a whole.
                    minis.push(inner(m.img.clone(), m.room));
                }
                let look = if f.look.is_empty() { fc.look } else { folder::Look::parse(&f.look) };
                // The look for all apps' outline, glow and shadow go around folders too.
                let all = looks.get(settings::ALL_APPS);
                let fx = all.map(|g| (&g.outline, g.outline_width.to_bits(), &g.glow, g.glow_size.to_bits(), g.shadow));
                std::hash::Hash::hash(&(look, &f.color, accent, &f.icon, px, fx), &mut sig);
                let sig = std::hash::Hasher::finish(&sig);
                let made = self.faces.get(&f.id).filter(|(s, _)| *s == sig).map(|(_, img)| img.clone());
                let img = match made {
                    Some(img) => img,
                    None => {
                        let decoded = self.ficons.get(&f.id).filter(|(url, _)| *url == f.icon).map(|(_, img)| img.clone());
                        let icon = match decoded {
                            Some(img) => Some(img),
                            None => {
                                let img = data_url_image(&f.icon);
                                if let Some(img) = &img {
                                    self.ficons.insert(f.id.clone(), (f.icon.clone(), img.clone()));
                                }
                                img
                            }
                        };
                        let n = px.clamp(16, 512) as u32;
                        let img = folder::compose(&folder::Face { look, minis: &minis, icon: icon.as_ref(), tint }, n);
                        let lit = all.zip(img.to_rgba8()).and_then(|(g, b)| zlagdock_core::shell::applook::effects(&(b.width(), b.height(), b.as_bytes().to_vec()), g, n, accent));
                        let img = lit.map_or(img, |(w, h, p)| Image::from_rgba8(SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(&p, w, h)));
                        self.faces.insert(f.id.clone(), (sig, img.clone()));
                        img
                    }
                };
                // Its apps' windows: their dots, the active mark, their taskbar button states.
                let mut ws: Vec<Wn> = wins.iter().filter(|(k, w)| mine(w.mon) && members.iter().any(|x| same(x, k))).map(|(_, w)| w.clone()).collect();
                let recent = ws.first().map_or(0, |w| w.hwnd);
                ws.sort_by_key(|w| w.hwnd);
                let band = Band::of(ws.iter().filter_map(|w| bands.get(&w.hwnd)));
                let app = intern(&mut self.meta, &mut self.next_id, a);
                let id = self.meta[&app].id;
                let name: Rc<str> = if f.name.trim().is_empty() { (if es { "Carpeta" } else { crate::lang::en("Folder") }).into() } else { f.name.as_str().into() };
                tiles.push(AppTile {
                    id,
                    app,
                    name,
                    room: img.size().width as f32 / px.clamp(16, 512) as f32,
                    img,
                    rev: sig as u32,
                    wins: ws,
                    recent,
                    leaving: false,
                    band,
                    folder: Some(fid.clone()),
                    inside: None,
                    open: is_open,
                    count: if fc.count { f.apps.len() } else { 0 },
                    starting: !is_open && members.iter().any(|x| !running(x) && apps::starting(x)),
                    tint,
                });
                if is_open || is_closing {
                    for x in &members {
                        tiles.push(tile(&mut self.meta, &mut self.next_id, x, Some(fid.clone()), is_closing, tint));
                    }
                }
                if fc.out {
                    for x in f.apps.iter().filter(|x| running(x)) {
                        tiles.push(tile(&mut self.meta, &mut self.next_id, x, None, false, clear));
                    }
                }
            }
            let same_view = tiles.len() == v.tiles.len()
                && tiles.iter().zip(&v.tiles).all(|(n, o)| {
                    n.id == o.id
                        && n.rev == o.rev
                        && n.leaving == o.leaving
                        && n.name == o.name
                        && n.band == o.band
                        && (n.open, n.count, n.starting, n.tint, &n.inside) == (o.open, o.count, o.starting, o.tint, &o.inside)
                        && n.wins.iter().map(|w| w.hwnd).eq(o.wins.iter().map(|w| w.hwnd))
                });
            changed |= !same_view;
            v.tiles = tiles;
        }
        // An app that never shows a window stops looking as if it were starting.
        match wake.into_iter().chain(apps::started(false)).min() {
            Some(d) => self.timer.start(TimerMode::SingleShot, d, || emit(Event::Windows)),
            None => self.timer.stop(),
        }
        changed
    }

    /// `Event::Foreground`: true if a dock's active mark moves.
    pub fn set_active(&mut self, h: isize) -> bool {
        let old = std::mem::replace(&mut self.active, h);
        old != h && self.views.iter().any(|v| v.tiles.iter().any(|t| t.wins.iter().any(|w| w.hwnd == old || w.hwnd == h)))
    }

    /// Icons the worker finished: put them on their tiles. True if the docks need to refresh.
    pub fn take_icons(&mut self) -> bool {
        if !READY.swap(false, Ordering::AcqRel) {
            return false;
        }
        let mut shown = false;
        for (app, buf, room) in std::mem::take(&mut *DONE.lock().unwrap_or_else(|e| e.into_inner())) {
            if let Some(m) = self.meta.get_mut(app.as_str()) {
                // A first one that came ahead isn't anywhere yet: nothing to draw again.
                shown |= m.ask != Ask::Ahead || m.img.size().width > 0;
                if m.ask == Ask::Ahead {
                    m.ask = Ask::Yes;
                }
                m.img = buf.map(Image::from_rgba8).unwrap_or_default();
                m.room = room;
                m.rev += 1;
            }
        }
        if shown {
            self.rebuild();
        }
        shown
    }

    /// Left click on tile `i` of dock `key`: a folder opens or closes (on the bar; its panel is
    /// app.rs'); an app starts, comes up, cycles its windows, or minimizes when already in front,
    /// and its open folder closes after it (`folderCloseOnLaunch`). True if the docks must refresh.
    pub fn click(&mut self, key: &str, i: usize) -> bool {
        let Some(t) = self.views.iter().find(|v| v.key == key).and_then(|v| v.tiles.get(i)) else { return false };
        if t.leaving {
            return false;
        }
        if let Some(fid) = t.folder.clone() {
            let on = !self.is_open(key, &fid);
            self.set_open(key, &fid, on);
            self.rebuild();
            return true;
        }
        let inside = t.inside.clone().filter(|_| self.fcfg.close_launch);
        let moved = self.click_app(key, i);
        if let Some(fid) = inside {
            self.set_open(key, &fid, false);
            self.rebuild();
            return true;
        }
        moved
    }

    fn click_app(&mut self, key: &str, i: usize) -> bool {
        let Some(t) = self.views.iter().find(|v| v.key == key).and_then(|v| v.tiles.get(i)) else { return false };
        if t.wins.is_empty() {
            apps::launch_tile(t.app.to_string());
            return false;
        }
        // With a Windows flyout open none was in front: the click brings the app up, as on Windows'
        // taskbar, never minimizes it.
        let front = t.wins.iter().find(|w| w.hwnd == self.active && !w.minimized).filter(|_| flyouts::pressed().is_none());
        let target = match front {
            // Not in front: its most recent window (the others are a hover away in the previews).
            None => t.recent,
            Some(f) if t.wins.len() == 1 => {
                apps::minimize(f.hwnd);
                self.active = 0; // a quick second click must not minimize twice
                return true;
            }
            Some(f) => next_win(t.wins.iter().map(|w| w.hwnd), f.hwnd).unwrap_or(f.hwnd),
        };
        apps::activate(target);
        self.active = target;
        true
    }

    /// The user dragged tile `from` to slot `to` of dock `key` (live, each time the slot changes).
    /// Where it lands says its folder: right after an open folder or before one of its apps, in
    /// it; anywhere else, on the bar (pinned). An open folder dragged closes, its apps going along.
    pub fn reorder(&mut self, key: &str, from: usize, to: usize) {
        let Some(v) = self.views.iter_mut().find(|v| v.key == key) else { return };
        if from >= v.tiles.len() || to >= v.tiles.len() {
            return;
        }
        let mut to = to;
        if let Some(fid) = v.tiles[from].folder.clone() {
            let n = v.tiles.iter().skip(from + 1).take_while(|t| t.inside.as_deref() == Some(&*fid)).count();
            if n > 0 {
                v.tiles.drain(from + 1..from + 1 + n);
                if to > from {
                    to = to.saturating_sub(n).max(from);
                }
                to = to.min(v.tiles.len() - 1);
            }
            self.open.retain(|(k, id)| !(k == key && **id == *fid));
            self.closing.retain(|(k, id, _)| !(k == key && **id == *fid));
        }
        let mut t = v.tiles.remove(from);
        // In a folder before (on the bar, a running app shown out of its folder is not).
        let old_inside = t.inside.clone();
        if t.folder.is_none() {
            let prev = to.checked_sub(1).and_then(|i| v.tiles.get(i));
            t.inside = match (prev, v.tiles.get(to)) {
                (Some(p), _) if p.open => p.folder.clone(),
                (_, Some(n)) if n.inside.is_some() && !n.leaving => n.inside.clone(),
                // After an open folder's last app: still in it (one slot further it leaves).
                (Some(p), _) if p.inside.is_some() && !p.leaving => p.inside.clone(),
                _ => None,
            };
        }
        let (app, name, inside) = (t.app.to_string(), t.name.to_string(), t.inside.clone());
        let was_in = self.folders.iter().any(|f| f.apps.iter().any(|x| same(x, &app)));
        v.tiles.insert(to, t);
        // The order of the bar (folders and apps on it), and of each open folder's apps.
        let order: Vec<String> = v.tiles.iter().filter(|t| t.inside.is_none()).map(|t| t.app.to_string()).collect();
        let shown: Vec<(Rc<str>, String)> = v.tiles.iter().filter_map(|t| Some((t.inside.clone()?, t.app.to_string()))).collect();
        if self.per_monitor && v.key != "main" {
            self.state.layouts.insert(v.key.clone(), order);
        } else {
            self.state.layout = order;
        }
        // Moved along the bar only (a running app shown out of its folder included): folders untouched.
        let on_bar = old_inside.is_none() && inside.is_none();
        for f in self.folders.iter_mut().filter(|_| !on_bar) {
            let mine: Vec<String> = shown.iter().filter(|(id, _)| **id == *f.id).map(|(_, a)| a.clone()).collect();
            if mine.is_empty() && inside.as_deref() != Some(&*f.id) {
                f.apps.retain(|x| !same(x, &app));
                continue;
            }
            // Those not shown (running ones that sit outside it) keep their place at the end.
            let rest: Vec<String> = f.apps.iter().filter(|x| !mine.iter().any(|m| same(m, x)) && !same(x, &app)).cloned().collect();
            f.apps = mine.into_iter().chain(rest).collect();
        }
        // Out of a folder onto the bar: pinned there (it was, by being in the folder).
        if !on_bar && inside.is_none() && was_in && !self.state.pins.iter().any(|p| same(&p.app, &app)) {
            self.state.pins.push(Pin { app, name });
        }
        self.rebuild();
    }

    /// The drag ended: persist the order (state.json) and the folders (settings.json) if they changed.
    pub fn save(&self) {
        // Only its own fields: the tray keeps others in the same file.
        // ponytail: sync write on the UI thread, a few hundred bytes once per drop / pin
        if let Err(e) = update_state(|s| (s.pins, s.layout, s.layouts) = (self.state.pins.clone(), self.state.layout.clone(), self.state.layouts.clone())) {
            eprintln!("state.json: {e}");
        }
        if settings::get().folders != self.folders {
            let f = self.folders.clone();
            if let Err(e) = settings::update(move |s| s.folders = f) {
                eprintln!("settings.json: {e}");
            }
        }
    }

    /// Pin / unpin tile `i` (the context menu).
    pub fn toggle_pin(&mut self, key: &str, i: usize) {
        let Some(t) = self.views.iter().find(|v| v.key == key).and_then(|v| v.tiles.get(i)) else { return };
        let (app, name) = (t.app.to_string(), t.name.to_string());
        self.toggle_pin_app(app, name);
    }

    /// Pin / unpin an app that may have no tile (Start's menu). Unpinning one in a folder takes it
    /// out of the folder.
    pub fn toggle_pin_app(&mut self, app: String, name: String) {
        if self.folders.iter().any(|f| f.apps.iter().any(|x| same(x, &app))) {
            self.folders.iter_mut().for_each(|f| f.apps.retain(|x| !same(x, &app)));
            self.state.pins.retain(|p| !same(&p.app, &app));
        } else {
            match self.state.pins.iter().position(|p| same(&p.app, &app)) {
                Some(p) => _ = self.state.pins.remove(p),
                None => self.state.pins.push(Pin { app, name }),
            }
        }
        self.rebuild();
        self.save();
    }

    /* ---------------- folders ---------------- */

    pub fn is_open(&self, key: &str, fid: &str) -> bool {
        self.open.iter().any(|(k, id)| k == key && id == fid)
    }

    /// Folders open as a panel instead of on the bar (`folderOpen: "panel"`).
    pub fn folder_panel(&self) -> bool {
        self.fcfg.panel
    }

    /// Open or close folder `fid` on dock `key`, without rebuilding. With `folderSingle` opening
    /// one closes the others there; a folder closing keeps its apps a moment, shrinking back in.
    fn set_open(&mut self, key: &str, fid: &str, on: bool) {
        if on == self.is_open(key, fid) || (on && (self.fcfg.panel || !self.folders.iter().any(|f| f.id == fid))) {
            return;
        }
        let now = Instant::now();
        if on {
            if self.fcfg.single {
                let others: Vec<String> = self.open.iter().filter(|(k, _)| k == key).map(|(_, id)| id.clone()).collect();
                self.open.retain(|(k, _)| k != key);
                self.closing.extend(others.into_iter().map(|id| (key.to_string(), id, now)));
            }
            self.closing.retain(|(k, id, _)| !(k == key && id == fid));
            self.open.push((key.to_string(), fid.to_string()));
        } else {
            self.open.retain(|(k, id)| !(k == key && id == fid));
            self.closing.push((key.to_string(), fid.to_string(), now));
        }
    }

    /// A folder the pointer rested on, to open as a panel (dock key, folder id), once.
    pub fn take_panel(&mut self) -> Option<(String, String)> {
        self.panel_asked.take()
    }

    /// The pointer moved onto tile `i` of dock `key` (None: off the tiles). With `folderHover`,
    /// resting on a closed folder opens it, and leaving the open ones closes them.
    pub fn hover(&mut self, key: &str, i: Option<usize>) {
        if !self.fcfg.hover {
            return;
        }
        let k = key.to_string();
        // As a panel: resting on a folder opens it (it closes as a clicked one does: a click
        // elsewhere, Esc).
        if self.fcfg.panel {
            match i.and_then(|i| self.view(key).get(i)).and_then(|t| t.folder.clone()) {
                Some(fid) => {
                    let fid = fid.to_string();
                    self.hover_t.start(TimerMode::SingleShot, HOVER_OPEN, move || folder::ask(folder::Ask::Panel(k.clone(), fid.clone())));
                }
                None => self.hover_t.stop(),
            }
            return;
        }
        let on = i.and_then(|i| self.view(key).get(i)).and_then(|t| t.folder.clone().or_else(|| t.inside.clone()));
        match on {
            Some(fid) if self.is_open(key, &fid) => self.hover_t.stop(),
            Some(fid) => {
                let fid = fid.to_string();
                self.hover_t.start(TimerMode::SingleShot, HOVER_OPEN, move || folder::ask(folder::Ask::Open(k.clone(), fid.clone())));
            }
            None if self.open.iter().any(|(d, _)| d == key) => {
                self.hover_t.start(TimerMode::SingleShot, Duration::from_millis(650), move || folder::ask(folder::Ask::Close(k.clone())));
            }
            None => self.hover_t.stop(),
        }
    }

    /// A tile dragged from `from` and dropped on tile `onto` (held there: dock.rs `merge`): into
    /// that folder (or the open folder that app is in, before it); onto an app on the bar, a new
    /// folder of the two where that app was, opened. True if anything changed.
    pub fn merge(&mut self, key: &str, from: usize, onto: usize) -> bool {
        let Some(v) = self.views.iter().find(|v| v.key == key) else { return false };
        let (Some(a), Some(b)) = (v.tiles.get(from), v.tiles.get(onto)) else { return false };
        if a.is_folder() || a.leaving || b.leaving || from == onto {
            return false;
        }
        let (app, other) = (a.app.to_string(), b.app.to_string());
        // Onto a folder, an app in an open one, or a running app shown out of its folder: that folder.
        let target: Option<String> = b
            .folder
            .clone()
            .or_else(|| b.inside.clone())
            .map(|f| f.to_string())
            .or_else(|| self.folders.iter().find(|f| f.apps.iter().any(|x| same(x, &other))).map(|f| f.id.clone()));
        let before = b.inside.as_ref().map(|_| other.clone());
        if target.as_ref().is_some_and(|fid| !self.folders.iter().any(|f| f.id == *fid)) {
            return false;
        }
        self.folders.iter_mut().for_each(|f| f.apps.retain(|x| !same(x, &app)));
        match target {
            Some(fid) => {
                let Some(f) = self.folders.iter_mut().find(|f| f.id == fid) else { return false };
                let at = before.and_then(|o| f.apps.iter().position(|x| same(x, &o))).unwrap_or(f.apps.len());
                f.apps.insert(at, app.clone());
            }
            None => {
                let id = new_folder_id();
                let name = if self.es { "Nueva carpeta" } else { crate::lang::en("New folder") };
                self.folders.push(Folder { id: id.clone(), name: name.into(), apps: vec![other.clone(), app.clone()], ..Default::default() });
                let fkey = format!("{}{id}", folder::KEY);
                for l in std::iter::once(&mut self.state.layout).chain(self.state.layouts.values_mut()) {
                    if let Some(i) = l.iter().position(|x| same(x, &other)) {
                        l[i] = fkey.clone();
                    }
                }
                self.set_open(key, &id, true);
            }
        }
        for l in std::iter::once(&mut self.state.layout).chain(self.state.layouts.values_mut()) {
            l.retain(|x| !same(x, &app));
        }
        self.rebuild();
        self.save();
        true
    }

    /// A folder command from a menu (folder.rs `Cmd`). True if the docks must refresh.
    pub fn folder_cmd(&mut self, key: &str, c: folder::Cmd) -> bool {
        use folder::Cmd;
        let find = |fs: &mut Vec<Folder>, id: &str| fs.iter().position(|f| f.id == id);
        match c {
            Cmd::Toggle(id) => {
                let on = !self.is_open(key, &id);
                self.set_open(key, &id, on);
                self.rebuild();
                return true;
            }
            Cmd::Color(id, c) => {
                let Some(i) = find(&mut self.folders, &id) else { return false };
                self.folders[i].color = c;
            }
            Cmd::Look(id, l) => {
                let Some(i) = find(&mut self.folders, &id) else { return false };
                self.folders[i].look = l;
            }
            Cmd::Ungroup(id) => {
                let Some(i) = find(&mut self.folders, &id) else { return false };
                let freed: Vec<(String, String)> = self.folders[i].apps.iter().map(|a| (a.clone(), id.clone())).collect();
                self.unfold(&freed);
                self.folders.remove(i);
            }
            Cmd::Remove(id) => {
                let Some(i) = find(&mut self.folders, &id) else { return false };
                let f = self.folders.remove(i);
                self.state.pins.retain(|p| !f.apps.iter().any(|a| same(a, &p.app)));
            }
            Cmd::TakeOut(app) => {
                if !self.take_out(&app) {
                    return false;
                }
            }
            Cmd::AddTo(app, to) => {
                self.folders.iter_mut().for_each(|f| f.apps.retain(|x| !same(x, &app)));
                match to.and_then(|id| find(&mut self.folders, &id)) {
                    Some(i) => self.folders[i].apps.push(app.clone()),
                    None => {
                        // A new folder with only this app, where the app was.
                        let id = new_folder_id();
                        let name = if self.es { "Nueva carpeta" } else { crate::lang::en("New folder") };
                        self.folders.push(Folder { id: id.clone(), name: name.into(), apps: vec![app.clone()], ..Default::default() });
                        let fkey = format!("{}{id}", folder::KEY);
                        for l in std::iter::once(&mut self.state.layout).chain(self.state.layouts.values_mut()) {
                            if let Some(i) = l.iter().position(|x| same(x, &app)) {
                                l[i] = fkey.clone();
                            }
                        }
                        self.set_open(key, &id, true);
                    }
                }
                for l in std::iter::once(&mut self.state.layout).chain(self.state.layouts.values_mut()) {
                    l.retain(|x| !same(x, &app));
                }
            }
        }
        self.rebuild();
        self.save();
        true
    }

    /// `app` out of its folder, onto the bar after it (no rebuild).
    fn take_out(&mut self, app: &str) -> bool {
        let Some(id) = self.folders.iter().find(|f| f.apps.iter().any(|x| same(x, app))).map(|f| f.id.clone()) else { return false };
        self.unfold(&[(app.to_string(), id)]);
        self.folders.iter_mut().for_each(|f| f.apps.retain(|x| !same(x, app)));
        true
    }

    /// `app` is dragged out of its folder's panel: on the bar from now on, but nothing is saved until
    /// it is let go (`carry_end`). Its tile on dock `key`.
    pub fn carry(&mut self, key: &str, app: &str) -> Option<usize> {
        let before = (self.folders.clone(), self.state.clone());
        if !self.take_out(app) {
            return None;
        }
        self.carried = Some(before);
        self.rebuild();
        self.view(key).iter().position(|t| !t.leaving && same(&t.app, app))
    }

    pub fn carrying(&self) -> bool {
        self.carried.is_some()
    }

    /// The app carried is let go: it stays where it is, or goes back into its folder (`back`).
    pub fn carry_end(&mut self, back: bool) {
        if let Some((folders, state)) = self.carried.take().filter(|_| back) {
            (self.folders, self.state) = (folders, state);
            self.rebuild();
        }
    }

    /// Folder `fid`'s apps in the order they were left in its panel.
    pub fn order_folder(&mut self, fid: &str, order: &[String]) {
        let Some(f) = self.folders.iter_mut().find(|f| f.id == fid) else { return };
        f.apps.sort_by_key(|a| order.iter().position(|o| same(o, a)).unwrap_or(usize::MAX));
        self.rebuild();
        self.save();
    }

    pub fn folder(&self, id: &str) -> Option<&Folder> {
        self.folders.iter().find(|f| f.id == id)
    }

    /// In a folder (shown in it or not).
    pub fn in_folder(&self, app: &str) -> bool {
        self.folders.iter().any(|f| f.apps.iter().any(|x| same(x, app)))
    }

    /// The folders, for menus: (id, name).
    pub fn folder_list(&self) -> Vec<(String, String)> {
        let unnamed = if self.es { "Carpeta" } else { crate::lang::en("Folder") };
        self.folders.iter().map(|f| (f.id.clone(), if f.name.trim().is_empty() { unnamed.to_string() } else { f.name.clone() })).collect()
    }

    /// Folder `fid` and its apps as the panel shows them: (app key, name, icon for a `px` box, its windows: (hwnd, title)).
    pub fn folder_apps(&mut self, key: &str, fid: &str, px: u32) -> Vec<(String, String, Image, Vec<(isize, String)>)> {
        let Some(f) = self.folders.iter().find(|f| f.id == fid) else { return Vec::new() };
        let apps = f.apps.clone();
        apps.iter()
            .map(|a| {
                let img = self.icon_at(a, px);
                (a.clone(), self.name_of(a), img, self.wins_of(key, a))
            })
            .collect()
    }

    /// `app`'s windows on dock `key`, front-most first: (hwnd, title). Also of an app without a
    /// tile there (in a folder's panel).
    pub fn wins_of(&self, key: &str, app: &str) -> Vec<(isize, String)> {
        let origin = self.views.iter().find(|v| v.key == key).map(|v| v.origin);
        let per = self.per_monitor && self.views.len() > 1;
        self.wins.iter().filter(|(k, w)| same(k, app) && (!per || Some(w.mon) == origin)).map(|(_, w)| (w.hwnd, w.title.clone())).collect()
    }

    /// Every open window with its app's key, front-most first as of the last reading.
    pub fn windows(&self) -> &[(Rc<str>, Wn)] {
        &self.wins
    }

    /// `app`'s name as its tile has it.
    pub fn label(&self, app: &str) -> String {
        let tile = self.views.iter().flat_map(|v| &v.tiles).find(|t| *t.app == *app);
        tile.map_or_else(|| self.name_of(app), |t| t.name.to_string())
    }

    /// `app`'s icon as extracted, as its tile has it (empty: not extracted yet).
    pub fn img(&self, app: &str) -> Image {
        self.meta.get(app).map(|m| m.img.clone()).unwrap_or_default()
    }

    /// `app`'s icon from the tiles' cache, asked from the worker the first time (start.rs: at once
    /// for the rows on screen, the rest `ahead`). Arrives through `take_icons` like a tile's.
    // ponytail: cached for the session like the tiles' (~13 KB per app scrolled past).
    fn canvas(&mut self, app: &str) -> (Image, f32) {
        let k = intern(&mut self.meta, &mut self.next_id, app);
        let m = self.meta.get_mut(&k).unwrap();
        m.ask(app, self.icon_px, &self.looks, &self.accent, true);
        (m.img.clone(), m.room)
    }

    /// Have `app`'s icon ready before anything shows it (Start's apps).
    pub fn ahead(&mut self, app: &str) {
        let k = intern(&mut self.meta, &mut self.next_id, app);
        self.meta.get_mut(&k).unwrap().ask(app, self.icon_px, &self.looks, &self.accent, false);
    }

    /// `app`'s icon at the size of its box: a styled one's effects (drawn in room around it) cut
    /// at the edge. For small icons drawn into a box (menu and notification headings).
    pub fn icon(&mut self, app: &str) -> Image {
        let (img, room) = self.canvas(app);
        inner(img, room)
    }

    /// `app`'s icon resampled for a `px` box, to draw 1:1 centred on it: a styled one with
    /// effects is that much bigger (`with_room`), so the icon itself keeps the box's size.
    pub fn icon_at(&mut self, app: &str, px: u32) -> Image {
        let (img, room) = self.canvas(app);
        crate::platform::resample::square(&img, with_room(px, room))
    }

    /// Pin what was dropped on the dock `key` (programs, shortcuts, folders, documents), the first at
    /// app slot `at` and the rest after it. What's pinned already stays where it is. True if any was added.
    pub fn pin_files(&mut self, key: &str, files: &[String], at: usize) -> bool {
        // A slot among the tiles; the order counts what's on the bar itself (not open folders' apps).
        let at = self.views.iter().find(|v| v.key == key).map_or(at, |v| v.tiles.iter().take(at).filter(|t| t.inside.is_none()).count());
        let mut added = 0;
        for f in files {
            let Some((app, name)) = apps::pin_target(f) else { continue };
            if self.is_pinned(&app) {
                continue;
            }
            let layout = if self.per_monitor && key != "main" { self.state.layouts.entry(key.to_string()).or_default() } else { &mut self.state.layout };
            layout.retain(|a| !same(a, &app)); // an app that is running already: it moves to the drop
            layout.insert((at + added).min(layout.len()), app.clone());
            self.state.pins.push(Pin { app, name });
            added += 1;
        }
        if added == 0 {
            return false;
        }
        self.rebuild();
        self.save();
        true
    }

    /// Pinned on the bar, or in a folder there.
    pub fn is_pinned(&self, app: &str) -> bool {
        self.state.pins.iter().any(|p| same(&p.app, app)) || self.folders.iter().any(|f| f.apps.iter().any(|x| same(x, app)))
    }
}

/// The window after `front` in a stable order (by handle: the z-order shuffles as we cycle), then the
/// first again: what a click on an app already in front brings up.
pub fn next_win(wins: impl Iterator<Item = isize> + Clone, front: isize) -> Option<isize> {
    wins.clone().filter(|&h| h > front).min().or_else(|| wins.min())
}

/// A folder id as Settings makes them (settings_app/folders.rs `new_folder_id`: "f" + the time in base 36).
fn new_folder_id() -> String {
    let mut n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
    let mut digits = Vec::new();
    while n > 0 {
        digits.push(char::from_digit((n % 36) as u32, 36).unwrap_or('0'));
        n /= 36;
    }
    format!("f{}", digits.iter().rev().collect::<String>())
}

/// Start's name for `app` (applook::start_apps), read once, on a worker, the first time one is
/// wanted: an app put in a folder from Settings may have no pin, no window and no name of its own.
fn listed_name(app: &str) -> Option<String> {
    static NAMES: Mutex<Option<Vec<(String, String)>>> = Mutex::new(None);
    static ASKED: AtomicBool = AtomicBool::new(false);
    if let Some(all) = NAMES.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        return all.iter().find(|(k, _)| same(k, app)).map(|(_, n)| n.clone());
    }
    if !ASKED.swap(true, Ordering::AcqRel) {
        std::thread::spawn(|| {
            unsafe { _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
            let all = zlagdock_core::shell::applook::start_apps();
            *NAMES.lock().unwrap_or_else(|e| e.into_inner()) = Some(all);
            emit(Event::Windows); // the tiles read them on the next rebuild
        });
    }
    None
}

/// One shared `Rc<str>` per app key, with its stable id.
/// The side of a styled icon's image for an icon `px` wide: its room for effects around it
/// (`room`: image / icon, 1 without effects) even, so the icon inside sits on whole pixels.
pub fn with_room(px: u32, room: f32) -> u32 {
    if room > 1.0 { px + 2 * (px as f32 * (room - 1.0) / 2.0).round() as u32 } else { px }
}

fn intern(meta: &mut HashMap<Rc<str>, Meta>, next_id: &mut u32, app: &str) -> Rc<str> {
    if let Some((k, _)) = meta.get_key_value(app) {
        return k.clone();
    }
    let k: Rc<str> = app.into();
    *next_id += 1;
    meta.insert(k.clone(), Meta { id: *next_id, img: Image::default(), room: 1.0, rev: 0, ask: Ask::No });
    k
}

/// `#rrggbb` / `#rrggbbaa`.
pub fn hex(s: &str) -> Option<Color> {
    let s = s.strip_prefix('#')?;
    let v = u32::from_str_radix(s, 16).ok()?;
    match s.len() {
        6 => Some(Color::from_rgb_u8((v >> 16) as u8, (v >> 8) as u8, v as u8)),
        8 => Some(Color::from_argb_u8(v as u8, (v >> 24) as u8, (v >> 16) as u8, (v >> 8) as u8)),
        _ => None,
    }
}

/// The user's Start image: a `data:image/png;base64,…` URL (what imageToIcon makes).
pub(crate) fn data_url_image(url: &str) -> Option<Image> {
    use base64::{Engine, engine::general_purpose::STANDARD};
    let bytes = STANDARD.decode(url.split_once(";base64,")?.1).ok()?;
    let mut dec = png::Decoder::new(std::io::Cursor::new(bytes));
    dec.set_transformations(png::Transformations::EXPAND);
    let mut r = dec.read_info().ok()?;
    let mut buf = vec![0; r.output_buffer_size()?];
    let f = r.next_frame(&mut buf).ok()?;
    let px = &buf[..f.buffer_size()];
    let rgba: Vec<u8> = match f.color_type {
        png::ColorType::Rgba => px.to_vec(),
        png::ColorType::Rgb => px.chunks(3).flat_map(|c| [c[0], c[1], c[2], 255]).collect(),
        _ => return None,
    };
    Some(Image::from_rgba8(SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(&rgba, f.width, f.height)))
}

/* ---------------- icon worker ---------------- */

type Icon = Option<SharedPixelBuffer<Rgba8Pixel>>;
static DONE: Mutex<Vec<(String, Icon, f32)>> = Mutex::new(Vec::new());
static READY: AtomicBool = AtomicBool::new(false);

/// App key, size, look, accent, and whether it's to be shown now.
type Job = (String, i32, Option<AppLook>, String, bool);

/// What the worker has left: the icons on screen before those asked for ahead.
#[derive(Default)]
struct Queue {
    now: VecDeque<Job>,
    ahead: VecDeque<Job>,
}

impl Queue {
    /// The latest request for an app replaces the one that was waiting ahead.
    fn put(&mut self, j: Job) {
        self.ahead.retain(|o| o.0 != j.0);
        if j.4 { &mut self.now } else { &mut self.ahead }.push_back(j);
    }

    fn next(&mut self) -> Option<Job> {
        self.now.pop_front().or_else(|| self.ahead.pop_front())
    }
}

/// Extract `app`'s icon off the UI thread; `Apps::take_icons` picks it up.
/// One worker: for the same 135 apps, one took 5-10 s; four at once in the shell, from 1 s to 46 s.
fn request(app: &str, px: i32, look: Option<&AppLook>, accent: &str, now: bool) {
    static TX: OnceLock<mpsc::Sender<Job>> = OnceLock::new();
    let tx = TX.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<Job>();
        std::thread::Builder::new()
            .name("icons".into())
            .spawn(move || {
                unsafe { _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
                let mut todo = Queue::default();
                loop {
                    rx.try_iter().for_each(|j| todo.put(j));
                    let Some((app, px, look, accent, _)) = todo.next() else {
                        let Ok(j) = rx.recv() else { return };
                        todo.put(j);
                        continue;
                    };
                    let img = icon(&app, px, look.as_ref(), &accent);
                    // A styled icon with effects comes bigger than asked (core applook `ROOM`).
                    let room = img.as_ref().filter(|_| look.is_some()).map_or(1.0, |b| b.width() as f32 / px.max(1) as f32);
                    DONE.lock().unwrap_or_else(|e| e.into_inner()).push((app, img, room));
                    READY.store(true, Ordering::Release);
                    _ = slint::invoke_from_event_loop(|| {}); // wakes the UI thread: app.rs `run` calls take_icons
                }
            })
            .unwrap();
        tx
    });
    _ = tx.send((app.to_string(), px, look.filter(|l| l.draws()).cloned(), accent.to_string(), now));
}

/// A styled icon without the room its effects are drawn in (`room`: how much bigger it is).
pub fn inner(img: Image, room: f32) -> Image {
    let n = img.size().width;
    let s = (n as f32 / room).round() as u32;
    match img.to_rgba8().filter(|_| room > 1.0 && s > 0 && s < n) {
        Some(b) => {
            let o = ((n - s) / 2) as usize;
            let (n, s) = (n as usize, s as usize);
            let mut out = SharedPixelBuffer::<Rgba8Pixel>::new(s as u32, s as u32);
            for y in 0..s {
                out.make_mut_slice()[y * s..(y + 1) * s].copy_from_slice(&b.as_slice()[(y + o) * n + o..(y + o) * n + o + s]);
            }
            Image::from_rgba8(out)
        }
        None => img,
    }
}

/// The app's own icon, or drawn as the user styled it.
fn icon(app: &str, px: i32, look: Option<&AppLook>, accent: &str) -> Icon {
    let (w, h, px) = match look {
        Some(l) => zlagdock_core::shell::applook::icon(app, l, px, accent)?,
        None => apps::icon_rgba(app, px)?,
    };
    Some(SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(&px, w, h))
}

#[cfg(test)]
mod tests {
    use super::Band;

    #[test]
    fn icons_on_screen_go_before_those_asked_ahead() {
        let mut q = super::Queue::default();
        for (app, now) in [("a", false), ("b", false), ("c", false), ("tile", true), ("b", true), ("a", false)] {
            q.put((app.into(), 32, None, String::new(), now));
        }
        let order: Vec<String> = std::iter::from_fn(|| q.next()).map(|j| j.0).collect();
        assert_eq!(order, ["tile", "b", "c", "a"]); // each once
    }

    #[test]
    fn an_app_carried_out_of_its_folder_goes_back_or_stays() {
        use super::{Apps, DockState, Folder, View};
        let folder = Folder { id: "f".into(), apps: vec!["proc:a".into(), "proc:b".into(), "proc:c".into()], ..Default::default() };
        let layout = vec!["proc:x".to_string(), "folder:f".into(), "proc:y".into()];
        let pin = |a: &str| super::Pin { app: a.into(), name: a.into() };
        let mut a = Apps::new(32);
        (a.wins, a.folders) = (Vec::new(), vec![folder.clone()]);
        a.state = DockState { pins: vec![pin("proc:x"), pin("proc:y")], layout: layout.clone(), ..Default::default() };
        a.views = vec![View { key: "main".into(), origin: (0, 0), tiles: Vec::new(), leaving: Vec::new() }];
        a.rebuild();
        let row = |a: &Apps| a.view("main").iter().filter(|t| !t.leaving).map(|t| t.app.to_string()).collect::<Vec<_>>();
        let before = row(&a);
        assert_eq!(before, layout);

        let i = a.carry("main", "PROC:B").unwrap();
        assert_eq!((i, a.folders[0].apps.join(" ")), (2, "proc:a proc:c".into()));
        a.reorder("main", i, 0);
        assert_eq!(row(&a)[0], "PROC:B");
        a.carry_end(true);
        assert!(!a.carrying());
        assert_eq!((row(&a), &a.folders[0].apps), (before, &folder.apps));

        let i = a.carry("main", "proc:b").unwrap();
        a.reorder("main", i, 3);
        a.carry_end(false);
        assert_eq!(row(&a), ["proc:x", "folder:f", "proc:y", "proc:b"]);
        assert!(a.is_pinned("proc:b") && !a.in_folder("proc:b"));
        assert!(a.carry("main", "proc:y").is_none()); // it isn't in one
    }

    #[test]
    fn tile_band() {
        let a = Band { flash: true, ..Band::default() };
        let b = Band { state: 2, progress: 0.5, badge: true, ..Band::default() };
        let c = Band { state: 4, progress: 0.9, ..Band::default() };
        let t = Band::of([&a, &b, &c].into_iter());
        assert!(t.flash && t.badge);
        assert_eq!((t.state, t.progress), (2, 0.5)); // the first window with progress
        assert!(Band::of(std::iter::empty()) == Band::default());
    }

    #[test]
    fn all_apps_look_fills_in_for_apps_without_effects() {
        use zlagdock_core::settings::{ALL_APPS, AppLook};
        let all = AppLook { glow: "accent".into(), image: "data:x".into(), name: "x".into(), ..AppLook::default() };
        let own = AppLook { outline: "#ff0000".into(), ..AppLook::default() };
        let named = AppLook { name: "Mail".into(), ..AppLook::default() };
        let looks = [(ALL_APPS.to_string(), all), (r"C:\a.exe".into(), own.clone()), (r"C:\b.exe".into(), named)].into_iter().collect();
        // Its own effects win; a name alone or nothing takes All apps' effects, never its image or name.
        assert_eq!(super::drawn_look(&looks, r"c:\A.exe"), Some(own));
        let b = super::drawn_look(&looks, r"C:\b.exe").unwrap();
        assert_eq!((b.glow.as_str(), b.image.as_str(), b.name.as_str()), ("accent", "", ""));
        assert_eq!(super::drawn_look(&looks, r"C:\c.exe"), super::drawn_look(&looks, r"C:\b.exe"));
        assert_eq!(super::look_of(&looks, ALL_APPS).map(|l| l.name.as_str()), None);
        // Nothing for All apps: apps without a look of their own are drawn as they are.
        let none: std::collections::BTreeMap<String, AppLook> = [(ALL_APPS.to_string(), AppLook::default())].into_iter().collect();
        assert_eq!(super::drawn_look(&none, r"C:\c.exe"), None);
    }
}
