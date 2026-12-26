//! What App icons and Folders share (settings_app/icons.rs, folders.rs): the apps to pick from
//! (the bar's, the
//! ones open now, every app Start lists: core's shell/applook.rs, read on threads), their names,
//! their icons (their own, or drawn with a look exactly as the dock draws them: one worker thread,
//! kept for the session), and the looks' logic: the global look, the look an app shows with, and
//! how a look is kept (`put_look`: one that changes nothing goes, so the page lists real changes).
use super::cfg::Store;
use crate::popups::quick::kit;
use zlagdock_core::settings::{ALL_APPS, AppLook};
use zlagdock_core::shell::{applook, apps};
use slint::{Color, Image, Model, Rgba8Pixel, SharedPixelBuffer, VecModel};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;
use std::sync::{Arc, Mutex, mpsc};
use std::time::Instant;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};

/// An app to pick: (its key as the bar keys it, its name).
pub type App = (String, String);
/// Settings' `appLooks`: by app key, "*" the global look.
pub type Looks = BTreeMap<String, AppLook>;

/// The lists, as applook.slint's AppPicker `source`: on the bar, open now, every app Start lists.
const SOURCES: usize = 3;
pub const BAR: usize = 0;
pub const RUNNING: usize = 1;
pub const ALL: usize = 2;

/// A page of a list at most: searching finds the rest.
pub const MAX: usize = 60;

/// The px the lists' and tiles' icons are drawn at (shown at 24 to 44 px).
pub const PX: i32 = 64;

/// Icons drawn with a look kept at most (each step of a slider is one): past it they're all
/// forgotten, and what's shown is drawn again.
const STYLED_MAX: usize = 600;

/// Straight RGBA: (width, height, pixels).
type Rgba = (u32, u32, Vec<u8>);

/// What the icon worker draws, with the tag its answer comes back under.
enum Job {
    Own(String, String),
    Look(String, String, AppLook, String, i32),
}

struct Inner {
    lists: [Option<Vec<App>>; SOURCES],
    asking: [bool; SOURCES],
    /// Apps picked from a file this session: their names (Start may not list them).
    picked: Vec<App>,
    /// By tag: the icon (None while it's drawn, or when there's none to draw).
    icons: HashMap<String, Option<Image>>,
    styled: usize,
    jobs: Option<mpsc::Sender<Job>>,
}

#[derive(Clone)]
pub struct Catalog {
    inner: Rc<RefCell<Inner>>,
    lists_in: Arc<Mutex<Vec<(usize, Vec<App>)>>>,
    icons_in: Arc<Mutex<Vec<(String, Option<Rgba>)>>>,
    /// Earlier than any frame's `now`: "due at once".
    born: Instant,
}

impl Catalog {
    pub fn new() -> Self {
        let inner = Inner { lists: [None, None, None], asking: [false; SOURCES], picked: Vec::new(), icons: HashMap::new(), styled: 0, jobs: None };
        Catalog { inner: Rc::new(RefCell::new(inner)), lists_in: Arc::default(), icons_in: Arc::default(), born: Instant::now() }
    }

    /// Read list `which` if it wasn't yet (`again`: anew, as "Open now" each time it's picked).
    pub fn want(&self, which: usize, again: bool) {
        let mut i = self.inner.borrow_mut();
        if which >= SOURCES || i.asking[which] || (i.lists[which].is_some() && !again) {
            return;
        }
        i.asking[which] = true;
        let inbox = self.lists_in.clone();
        std::thread::spawn(move || {
            unsafe { _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
            let list = match which {
                BAR => applook::bar_apps(),
                RUNNING => applook::running_apps(),
                _ => applook::start_apps(),
            };
            inbox.lock().unwrap_or_else(|e| e.into_inner()).push((which, list));
            _ = slint::invoke_from_event_loop(|| {});
        });
    }

    /// List `which` (None: not read yet).
    pub fn list(&self, which: usize) -> Option<Vec<App>> {
        self.inner.borrow().lists.get(which).cloned().flatten()
    }

    /// List `which`'s apps whose name holds `query` (case aside) and that `keep` keeps; None while
    /// it's read.
    pub fn found(&self, which: usize, query: &str, keep: impl Fn(&str) -> bool) -> Option<Vec<App>> {
        let q = query.trim().to_lowercase();
        let i = self.inner.borrow();
        let list = i.lists.get(which)?.as_ref()?;
        Some(list.iter().filter(|(k, n)| keep(k.as_str()) && (q.is_empty() || n.to_lowercase().contains(&q))).cloned().collect())
    }

    /// An app picked from a file: its name for this session.
    pub fn pick(&self, key: &str, name: &str) {
        let mut i = self.inner.borrow_mut();
        i.picked.retain(|(k, _)| !same(k, key));
        i.picked.push((key.to_owned(), name.to_owned()));
    }

    /// `key`'s name: picked from a file, else as a list has it, else its file's.
    pub fn name_of(&self, key: &str) -> String {
        let i = self.inner.borrow();
        i.picked.iter().chain(i.lists.iter().flatten().flatten()).find(|(k, _)| same(k, key)).map_or_else(|| file_name(key), |(_, n)| n.clone())
    }

    /// `key`'s own icon (None until it's drawn, or if there's none).
    pub fn own(&self, key: &str) -> Option<Image> {
        let tag = key.to_lowercase();
        self.icon(tag, |tag| Job::Own(tag, key.to_owned()))
    }

    /// `key`'s icon drawn with `look`, `px` square (core's applook: the dock's drawing).
    pub fn styled(&self, key: &str, look: &AppLook, accent: &str, px: i32) -> Option<Image> {
        let tag = format!("{}\u{1}{}\u{1}{accent}\u{1}{px}", key.to_lowercase(), serde_json::to_string(look).unwrap_or_default());
        self.icon(tag, |tag| Job::Look(tag, key.to_owned(), look.clone(), accent.to_owned(), px))
    }

    /// `key`'s icon as the bar shows it: with its look, or
    /// the global one, else its own.
    pub fn bar_icon(&self, key: &str, looks: &Looks, accent: &str) -> Option<Image> {
        if stored(looks, key).is_some() || looks.contains_key(ALL_APPS) {
            self.styled(key, &shown_look(looks, key), accent, PX)
        } else {
            self.own(key)
        }
    }

    /// The icon under `tag`: kept, or asked of the worker (`job`) the first time.
    fn icon(&self, tag: String, job: impl FnOnce(String) -> Job) -> Option<Image> {
        let mut i = self.inner.borrow_mut();
        if let Some(img) = i.icons.get(&tag) {
            return img.clone();
        }
        if tag.contains('\u{1}') {
            if i.styled >= STYLED_MAX {
                i.icons.retain(|t, _| !t.contains('\u{1}'));
                i.styled = 0;
            }
            i.styled += 1;
        }
        i.icons.insert(tag.clone(), None);
        let out = self.icons_in.clone();
        let tx = i.jobs.get_or_insert_with(|| worker(out));
        _ = tx.send(job(tag));
        None
    }

    /// The threads' answers taken: true when any came (the pages show them).
    pub fn frame(&self) -> bool {
        let lists = std::mem::take(&mut *self.lists_in.lock().unwrap_or_else(|e| e.into_inner()));
        let icons = std::mem::take(&mut *self.icons_in.lock().unwrap_or_else(|e| e.into_inner()));
        if lists.is_empty() && icons.is_empty() {
            return false;
        }
        let mut i = self.inner.borrow_mut();
        for (w, list) in lists {
            i.asking[w] = false;
            i.lists[w] = Some(list);
        }
        for (tag, rgba) in icons {
            if tag.contains('\u{1}') && !i.icons.contains_key(&tag) {
                i.styled += 1;
            }
            i.icons.insert(tag, rgba.map(|(w, h, px)| image(w, h, &px)));
        }
        true
    }

    /// When an answer waits.
    pub fn due(&self) -> Option<Instant> {
        let waits = !self.lists_in.lock().unwrap_or_else(|e| e.into_inner()).is_empty() || !self.icons_in.lock().unwrap_or_else(|e| e.into_inner()).is_empty();
        waits.then_some(self.born)
    }
}

/// The icon worker: draws what it's asked, in order, COM on its thread; each answer wakes the loop.
fn worker(out: Arc<Mutex<Vec<(String, Option<Rgba>)>>>) -> mpsc::Sender<Job> {
    let (tx, rx) = mpsc::channel::<Job>();
    let spawned = std::thread::Builder::new().name("settings-icons".into()).spawn(move || {
        unsafe { _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        for job in rx {
            let (tag, rgba) = match job {
                Job::Own(tag, app) => (tag, apps::icon_rgba(&app, PX)),
                Job::Look(tag, app, look, accent, px) => (tag, applook::icon(&app, &look, px, &accent)),
            };
            out.lock().unwrap_or_else(|e| e.into_inner()).push((tag, rgba));
            _ = slint::invoke_from_event_loop(|| {});
        }
    });
    if let Err(e) = spawned {
        eprintln!("settings: no icon worker: {e}");
    }
    tx
}

/// Straight RGBA as an image.
pub fn image(w: u32, h: u32, px: &[u8]) -> Image {
    Image::from_rgba8(SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(px, w, h))
}

fn same(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

/// A program's name from its path: the file's, without its extension.
pub fn file_name(key: &str) -> String {
    let f = key.rsplit(['\\', '/']).next().unwrap_or(key);
    match f.rfind('.') {
        Some(d) if (1..=4).contains(&f[d + 1..].chars().count()) => f[..d].to_owned(),
        _ => f.to_owned(),
    }
}

/* ---------------- the looks ---------------- */

/// Settings' `appLooks` now.
pub fn looks(store: &Store) -> Looks {
    store.get("appLooks").and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default()
}

/// Written back whole (its keys hold dots and backslashes: no path into it).
pub fn write_looks(store: &Store, looks: &Looks, now: bool) {
    store.set("appLooks", serde_json::to_value(looks).unwrap_or_default(), now);
}

/// Settings' `accent` (what "accent" means in a look).
pub fn accent(store: &Store) -> String {
    store.get("accent").and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default()
}

/// The key `app`'s look is kept under (the dock matches them case aside), if it has one.
fn key_of(looks: &Looks, app: &str) -> Option<String> {
    if looks.contains_key(app) {
        return Some(app.to_owned());
    }
    looks.keys().find(|k| *k != ALL_APPS && same(k, app)).cloned()
}

/// `app`'s look as kept, if it has one.
pub fn stored(looks: &Looks, app: &str) -> Option<AppLook> {
    key_of(looks, app).and_then(|k| looks.get(&k).cloned())
}

/// The global look (`appLooks["*"]`), when it changes anything.
pub fn global_look(looks: &Looks) -> Option<AppLook> {
    looks.get(ALL_APPS).filter(|g| g.draws()).cloned()
}

/// `app`'s look as the bar draws it: its own when it has effects, else the global one with its
/// name (and no image).
pub fn shown_look(looks: &Looks, app: &str) -> AppLook {
    let own = stored(looks, app).unwrap_or_default();
    if app == ALL_APPS || own.draws() {
        return own;
    }
    match global_look(looks) {
        Some(g) => AppLook { name: own.name, image: String::new(), ..g },
        None => own,
    }
}

/// The app follows the global look (no effects of its own while there is one).
pub fn follows_global(looks: &Looks, app: &str) -> bool {
    app != ALL_APPS && global_look(looks).is_some() && !stored(looks, app).unwrap_or_default().draws()
}

/// `base`'s name and image with `format`'s effects and size: what "Copy format" copies and the
/// global look gives (every field but the name and the image).
pub fn with_format(base: &AppLook, format: &AppLook) -> AppLook {
    AppLook { name: base.name.clone(), image: base.image.clone(), ..format.clone() }
}

/// Keep `next` as `app`'s look. The global look has no name or image; an app left with the
/// global's format keeps only its name, so it goes on following the global look when that
/// changes; a look that changes nothing goes. Changed in place (its key's spelling kept).
pub fn put_look(looks: &mut Looks, app: &str, mut next: AppLook) {
    if app == ALL_APPS {
        next.name.clear();
        next.image.clear();
    } else if let Some(g) = global_look(looks)
        && next.image.is_empty()
        && with_format(&next, &g) == next
    {
        next = AppLook { name: next.name, ..AppLook::default() };
    }
    let key = key_of(looks, app).unwrap_or_else(|| app.to_owned());
    if next == AppLook::default() {
        looks.remove(&key);
    } else {
        looks.insert(key, next);
    }
}

/* ---------------- colours ---------------- */

/// A colour option's mode (applook.slint's ColorMode): 0 none, 1 the accent, 2 its own.
pub fn mode_of(c: &str) -> i32 {
    match c {
        "" => 0,
        "accent" => 1,
        _ => 2,
    }
}

/// Its own colour (white when it isn't one).
pub fn color_of(c: &str) -> Color {
    kit::parse_hex(c).unwrap_or(Color::from_rgb_u8(255, 255, 255))
}

/// The value for mode `m`: its own colour stays when it had one, else `first`.
pub fn to_color(m: i32, was: &str, first: &str) -> String {
    match m {
        0 => String::new(),
        1 => "accent".into(),
        _ if was.starts_with('#') => was.to_owned(),
        _ => first.to_owned(),
    }
}

/// Model `m` made `rows`, changed in place (a repeater keeps its elements: no flicker, hover kept).
pub fn sync<T: Clone + PartialEq + 'static>(m: &VecModel<T>, rows: Vec<T>) {
    let n = m.row_count();
    for (i, r) in rows.iter().enumerate() {
        if i >= n {
            m.push(r.clone());
        } else if m.row_data(i).as_ref() != Some(r) {
            m.set_row_data(i, r.clone());
        }
    }
    for i in (rows.len()..n).rev() {
        m.remove(i);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn look(f: impl FnOnce(&mut AppLook)) -> AppLook {
        let mut l = AppLook::default();
        f(&mut l);
        l
    }

    #[test]
    fn names_from_files() {
        assert_eq!(file_name(r"C:\Tools\Notes.exe"), "Notes");
        assert_eq!(file_name(r"D:\Links\ACME Mail.lnk"), "ACME Mail");
        assert_eq!(file_name("shell:AppsFolder\\Acme.Notes_8x!App"), "Acme.Notes_8x!App");
        assert_eq!(file_name("tool"), "tool");
    }

    #[test]
    fn the_global_look_fills_in() {
        let mut looks = Looks::new();
        let app = r"C:\Tools\Notes.exe";
        assert_eq!(shown_look(&looks, app), AppLook::default());
        assert!(!follows_global(&looks, app));
        // A global look: an app without effects shows it, with its own name and no image.
        looks.insert(ALL_APPS.into(), look(|l| l.plate = "accent".into()));
        looks.insert(app.into(), look(|l| l.name = "My notes".into()));
        let s = shown_look(&looks, app);
        assert_eq!((s.plate.as_str(), s.name.as_str()), ("accent", "My notes"));
        assert!(follows_global(&looks, app));
        // Its own effects win.
        looks.insert(app.into(), look(|l| l.glow = "#ff0000".into()));
        assert_eq!(shown_look(&looks, app).plate, "");
        assert!(!follows_global(&looks, &app.to_uppercase()) && stored(&looks, &app.to_uppercase()).is_some());
    }

    #[test]
    fn kept_looks() {
        let mut looks = Looks::new();
        let app = r"C:\Tools\Notes.exe";
        // Nothing changed: no look.
        put_look(&mut looks, app, AppLook::default());
        assert!(looks.is_empty());
        put_look(&mut looks, app, look(|l| l.shadow = true));
        assert!(looks[app].shadow);
        // The global look: no name, no image.
        put_look(&mut looks, ALL_APPS, AppLook { name: "x".into(), image: "data:".into(), shadow: true, ..AppLook::default() });
        assert_eq!(looks[ALL_APPS], look(|l| l.shadow = true));
        // The app left with the global's format keeps only its name; written case aside, under
        // its key as kept.
        put_look(&mut looks, &app.to_uppercase(), AppLook { name: "Mine".into(), shadow: true, ..AppLook::default() });
        assert_eq!(looks.len(), 2);
        assert_eq!(looks[app], look(|l| l.name = "Mine".into()));
        // Reset: gone.
        put_look(&mut looks, app, AppLook::default());
        assert!(!looks.contains_key(app));
    }

    #[test]
    fn formats() {
        let a = AppLook { name: "A".into(), image: "data:a".into(), tint: "#112233".into(), ..AppLook::default() };
        let b = AppLook { name: "B".into(), outline: "accent".into(), scale: 0.8, ..AppLook::default() };
        let c = with_format(&a, &b);
        assert_eq!((c.name.as_str(), c.image.as_str(), c.tint.as_str(), c.outline.as_str(), c.scale), ("A", "data:a", "", "accent", 0.8));
    }

    #[test]
    fn colours() {
        assert_eq!((mode_of(""), mode_of("accent"), mode_of("#abcdef")), (0, 1, 2));
        assert_eq!(to_color(2, "#123456", "#ffffff"), "#123456");
        assert_eq!(to_color(2, "accent", "#5aa9ff"), "#5aa9ff");
        assert_eq!(to_color(1, "#123456", "#ffffff"), "accent");
        assert_eq!(to_color(0, "#123456", "#ffffff"), "");
    }
}
