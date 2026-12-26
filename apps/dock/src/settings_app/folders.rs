//! Folders' own (ui/settings/folders.slint): every face drawn as the dock draws it
//! (apps/folder.rs `compose`, from
//! the apps' icons as the bar shows them: catalog.rs), the look cards' demo folder (invented apps:
//! coloured tiles, and a 🎮), the user's folders, and a folder's editor (Nav.view `folder:<id>`):
//! its name (a blank one becomes "New folder" when the editor closes), colour, look and icon (an
//! image picked in Windows' Open dialog, or an emoji drawn to a picture by core's
//! `applook::emoji_url`: the dock's renderer has no colour emoji; both on threads), its apps in
//! order (an app is in one folder at most), the list to add more from, and deleting it. A
//! folder's menu on the bar opens its editor (`focus`). The folders' options are bound by key
//! (Cfg). Written whole: `folders` is a list.
use super::catalog::{self, App, Catalog, Looks, MAX, RUNNING};
use super::cfg::Store;
use crate::apps::folder::{self, Face, Look};
use crate::platform;
use crate::popups::quick::kit;
use crate::ui::{FolderMember, FolderOpts, FolderRow, FolderView, Kit, Nav, PickRow, SettingsUi};
use crate::widgets::Inbox;
use zlagdock_core::settings::Folder;
use zlagdock_core::shell::applook;
use zlagdock_core::shell::dialogs::{self, Filter};
use zlagdock_core::shell::picture;
use slint::{Color, ComponentHandle, Image, ModelRc, SharedString, VecModel, Weak};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Instant;

/// A view of the page that is a folder's editor: `folder:<id>`.
const VIEW: &str = "folder:";

/// The looks, as the cards and the editor's select (after "Like the others") list them.
const LOOKS: [&str; 4] = ["grid", "stack", "fan", "icon"];

/// The emoji a folder's editor offers; the cards' demo folder shows the 🎮.
const EMOJI: [&str; 12] = ["📁", "💼", "🎮", "🎨", "🎵", "🎬", "🛠️", "📚", "💬", "🌐", "⭐", "❤️"];
const DEMO_ICON: &str = "🎮";

/// The demo folder's apps: coloured tiles, top left to bottom right.
const DEMO: [([u8; 3], [u8; 3]); 4] = [([0xff, 0x7a, 0x59], [0xe2, 0x42, 0x5c]), ([0x5a, 0xa9, 0xff], [0x3a, 0x5b, 0xff]), ([0x3f, 0xd6, 0x8a], [0x12, 0x9e, 0x6b]), ([0xff, 0xcf, 0x4a], [0xff, 0x9b, 0x2e])];

/// The faces' px: the list's and the cards' (shown at 32 and 26), the editor's (shown at 56).
const FACE_PX: u32 = 64;
const STAGE_PX: u32 = 112;

/// A folder's own colour when "Other" is picked first.
const FIRST_COLOR: &str = "#5aa9ff";

/// Folder icons decoded kept at most (each a picture's data URL).
const ICONS_MAX: usize = 64;

#[derive(Default)]
struct State {
    /// The page was shown: what it draws is kept up to date from then on.
    opened: bool,
    source: usize,
    query: String,
    /// The folder whose editor was open last: its blank name is fixed when the editor closes.
    editing: Option<String>,
    /// The emoji drawn, as the page shows them: each with its picture's URL (asked once; one
    /// this PC can't draw left out).
    asked: bool,
    emoji: Vec<(&'static str, String, Image)>,
    /// The demo folder's apps.
    demo: Vec<Image>,
    /// Folder icons decoded, by URL.
    icons: HashMap<String, Option<Image>>,
}

#[derive(Clone)]
pub struct FoldersPage {
    ui: Weak<SettingsUi>,
    store: Store,
    cat: Catalog,
    st: Rc<RefCell<State>>,
    mine: Rc<VecModel<FolderRow>>,
    /// The edited folder's apps: changed in place, so a row being dragged stays under the pointer.
    members: Rc<VecModel<FolderMember>>,
    rows: Rc<VecModel<PickRow>>,
    looks: Rc<VecModel<Image>>,
    /// The emoji drawn (None: one this PC can't draw).
    emoji_in: Inbox<Vec<(&'static str, Option<String>)>>,
    /// A folder's icon picked or typed, made a picture (None: it couldn't be).
    icon_in: Inbox<(String, Option<String>)>,
    program: Inbox<App>,
}

/// The folder view `v` is the editor of.
fn id_of(v: &str) -> Option<&str> {
    v.strip_prefix(VIEW).filter(|k| !k.is_empty())
}

fn same(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

/// A new folder's id, as the dock makes them (apps/mod.rs `new_folder_id`): "f" and the time in
/// base 36.
fn new_folder_id() -> String {
    let mut n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
    let mut digits = Vec::new();
    while n > 0 {
        digits.push(char::from_digit((n % 36) as u32, 36).unwrap_or('0'));
        n /= 36;
    }
    format!("f{}", digits.iter().rev().collect::<String>())
}

/// Put `app` in folder `id` (at its end), taking it out of any other: an app is in one folder at
/// most.
fn add_to_folder(folders: &mut [Folder], id: &str, app: &str) {
    for f in folders.iter_mut() {
        f.apps.retain(|k| !same(k, app));
        if f.id == id {
            f.apps.push(app.to_owned());
        }
    }
}

/// The folder holding `app`, if any.
fn folder_of<'a>(folders: &'a [Folder], app: &str) -> Option<&'a Folder> {
    folders.iter().find(|f| f.apps.iter().any(|k| same(k, app)))
}

/// App `key` moved to `at` among `apps` (dragged): false when it's there already.
fn place(apps: &mut Vec<String>, key: &str, at: usize) -> bool {
    let Some(i) = apps.iter().position(|k| k == key) else { return false };
    let at = at.min(apps.len() - 1);
    if i == at {
        return false;
    }
    let k = apps.remove(i);
    apps.insert(at, k);
    true
}

/// "4 apps", "1 app", "Empty".
fn count_text(n: usize, es: bool) -> String {
    match (n, es) {
        (0, true) => "Vacía".into(),
        (0, false) => "Empty".into(),
        (1, _) => "1 app".into(),
        (n, _) => format!("{n} apps"),
    }
}

fn new_name(es: bool) -> &'static str {
    if es { "Nueva carpeta" } else { crate::lang::en("New folder") }
}

/// A demo app: a rounded square (as the dock's tiles, 28 %) in a 135° gradient, `n` px.
fn demo_app(from: [u8; 3], to: [u8; 3], n: u32) -> Image {
    let s = n as f32;
    let r = s * 0.28;
    let mut px = vec![0u8; (n * n * 4) as usize];
    for y in 0..n {
        for x in 0..n {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            // How far outside the rounded square (negative inside), its edge smoothed over a pixel.
            let dx = (r - fx).max(fx - (s - r)).max(0.0);
            let dy = (r - fy).max(fy - (s - r)).max(0.0);
            let a = (0.5 - ((dx * dx + dy * dy).sqrt() - r)).clamp(0.0, 1.0);
            let t = (fx + fy) / (2.0 * s);
            let c = |i: usize| (from[i] as f32 + (to[i] as f32 - from[i] as f32) * t).round() as u8;
            let o = ((y * n + x) * 4) as usize;
            px[o..o + 4].copy_from_slice(&[c(0), c(1), c(2), (a * 255.0).round() as u8]);
        }
    }
    catalog::image(n, n, &px)
}

impl FoldersPage {
    pub fn new(ui: &SettingsUi, store: &Store, cat: &Catalog) -> Self {
        let p = FoldersPage {
            ui: ui.as_weak(),
            store: store.clone(),
            cat: cat.clone(),
            st: Rc::default(),
            mine: Rc::new(VecModel::default()),
            members: Rc::new(VecModel::default()),
            rows: Rc::new(VecModel::default()),
            looks: Rc::new(VecModel::default()),
            emoji_in: Inbox::new(),
            icon_in: Inbox::new(),
            program: Inbox::new(),
        };
        let o = ui.global::<FolderOpts>();
        o.set_mine(ModelRc::from(p.mine.clone()));
        o.set_members(ModelRc::from(p.members.clone()));
        o.set_rows(ModelRc::from(p.rows.clone()));
        o.set_looks(ModelRc::from(p.looks.clone()));
        o.on_id_of(|v| SharedString::from(id_of(&v).unwrap_or_default()));
        let me = p.clone();
        o.on_opened(move || me.opened());
        let me = p.clone();
        o.on_create(move || me.create());
        let me = p.clone();
        o.on_edit(move |id| me.edit(&id));
        let me = p.clone();
        // Typed: written at most every so often (Store), as a slider's drag.
        o.on_name(move |t| me.set(false, |f| f.name = t.to_string()));
        let me = p.clone();
        o.on_color_mode(move |m| me.set(true, |f| f.color = catalog::to_color(m, &f.color, FIRST_COLOR)));
        let me = p.clone();
        o.on_color(move |c| me.set(false, |f| f.color = kit::hex(c)));
        let me = p.clone();
        o.on_look(move |i| me.set(true, |f| f.look = if i <= 0 { String::new() } else { LOOKS.get(i as usize - 1).copied().unwrap_or_default().into() }));
        let me = p.clone();
        o.on_icon_image(move || me.pick_image());
        let me = p.clone();
        o.on_icon_emoji(move |i| {
            let url = me.st.borrow().emoji.get(i.max(0) as usize).map(|(_, url, _)| url.clone());
            if let Some(url) = url {
                me.set(true, |f| f.icon = url);
            }
        });
        let me = p.clone();
        o.on_icon_typed(move |t| me.typed(&t));
        let me = p.clone();
        o.on_icon_remove(move || me.set(true, |f| f.icon.clear()));
        let me = p.clone();
        o.on_place(move |k, at| me.reorder(&k, at.max(0) as usize));
        let me = p.clone();
        o.on_take(move |k| me.set(true, |f| f.apps.retain(|x| *x != k.as_str())));
        let me = p.clone();
        o.on_toggle(move |r| me.toggle(&r.key, &r.name));
        let me = p.clone();
        o.on_adder(move |on| {
            if let Some(ui) = me.ui.upgrade() {
                ui.global::<FolderOpts>().set_adding(on);
            }
            me.refresh();
        });
        let me = p.clone();
        o.on_pick_source(move |i| {
            let i = i.max(0) as usize;
            me.st.borrow_mut().source = i;
            me.cat.want(i, i == RUNNING);
            me.refresh();
        });
        let me = p.clone();
        o.on_search(move |t| {
            me.st.borrow_mut().query = t.to_string();
            me.refresh();
        });
        let me = p.clone();
        o.on_from_file(move || me.from_file());
        let me = p.clone();
        o.on_delete(move || me.delete());
        p
    }

    fn es(&self) -> bool {
        self.ui.upgrade().is_some_and(|ui| ui.global::<Kit>().get_es())
    }

    fn folders(&self) -> Vec<Folder> {
        self.store.get("folders").and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default()
    }

    /// Change the folders with `f`, write them (`now`, or soon: typing, a colour dragged) and
    /// show them.
    fn write(&self, now: bool, f: impl FnOnce(&mut Vec<Folder>)) {
        let mut fs = self.folders();
        f(&mut fs);
        self.store.set("folders", serde_json::to_value(&fs).unwrap_or_default(), now);
        self.refresh();
    }

    /// The folder being edited, changed by `f`.
    fn set(&self, now: bool, f: impl FnOnce(&mut Folder)) {
        let Some(id) = self.editing() else { return };
        self.set_on(&id, now, f);
    }

    fn set_on(&self, id: &str, now: bool, f: impl FnOnce(&mut Folder)) {
        self.write(now, |fs| {
            if let Some(x) = fs.iter_mut().find(|x| x.id == id) {
                f(x);
            }
        });
    }

    /// App `key` of the folder being edited moved to `at` (each step of a drag: written only
    /// when it moved).
    fn reorder(&self, key: &str, at: usize) {
        let Some(id) = self.editing() else { return };
        let mut fs = self.folders();
        let Some(f) = fs.iter_mut().find(|f| f.id == id) else { return };
        if place(&mut f.apps, key, at) {
            self.store.set("folders", serde_json::to_value(&fs).unwrap_or_default(), true);
            self.refresh();
        }
    }

    /// The folder whose editor is open.
    fn editing(&self) -> Option<String> {
        let ui = self.ui.upgrade()?;
        id_of(&ui.global::<Nav>().get_view()).map(str::to_owned)
    }

    /// The page shows: the bar's apps and Start's are read (once), the emoji drawn (once).
    fn opened(&self) {
        let (source, ask) = {
            let mut st = self.st.borrow_mut();
            st.opened = true;
            if st.demo.is_empty() {
                st.demo = DEMO.iter().map(|(a, b)| demo_app(*a, *b, FACE_PX)).collect();
            }
            let ask = !st.asked;
            st.asked = true;
            (st.source, ask)
        };
        self.cat.want(catalog::BAR, false);
        self.cat.want(catalog::ALL, false);
        self.cat.want(source, source == RUNNING);
        if ask {
            let inbox = self.emoji_in.clone();
            std::thread::spawn(move || inbox.put(EMOJI.iter().map(|e| (*e, applook::emoji_url(e))).collect()));
        }
        self.cards();
        self.refresh();
    }

    /// The look cards' faces: the demo folder in each look (its 🎮 once drawn).
    fn cards(&self) {
        let st = self.st.borrow();
        let icon = st.emoji.iter().find(|(e, _, _)| *e == DEMO_ICON).map(|(_, _, img)| img.clone());
        let none = Color::from_argb_u8(0, 0, 0, 0);
        let faces = LOOKS.iter().map(|l| folder::compose(&Face { look: Look::parse(l), minis: &st.demo, icon: icon.as_ref(), tint: none }, FACE_PX)).collect();
        catalog::sync(&self.looks, faces);
    }

    /// A new folder, named "New folder", with no apps: its editor.
    fn create(&self) {
        let id = new_folder_id();
        let name = new_name(self.es());
        self.write(true, |fs| fs.push(Folder { id: id.clone(), name: name.into(), ..Folder::default() }));
        self.edit(&id);
    }

    /// Folder `id`'s editor (the one before left: its blank name fixed).
    fn edit(&self, id: &str) {
        let Some(ui) = self.ui.upgrade() else { return };
        self.leave();
        {
            let mut st = self.st.borrow_mut();
            st.opened = true;
            st.editing = Some(id.to_owned());
        }
        let o = ui.global::<FolderOpts>();
        o.set_adding(false);
        o.set_armed(false);
        ui.global::<Nav>().set_view(format!("{VIEW}{id}").into());
        self.refresh();
    }

    /// "Customize this folder…" from its menu on the bar (`--settings folders <id>`): its
    /// editor, if there's such a folder.
    pub fn focus(&self, id: &str) {
        if self.folders().iter().any(|f| f.id == id) {
            self.cat.want(catalog::BAR, false);
            self.cat.want(catalog::ALL, false);
            self.edit(id);
        }
    }

    /// The editor that was open closed: a folder left without a name gets "New folder".
    fn leave(&self) {
        let Some(id) = self.st.borrow_mut().editing.take() else { return };
        if self.folders().iter().any(|f| f.id == id && f.name.trim().is_empty()) {
            let name = new_name(self.es());
            self.set_on(&id, true, |f| f.name = name.into());
        }
    }

    /// A row of the list: into the folder (out of any other), or out of it again.
    fn toggle(&self, key: &str, name: &str) {
        let Some(id) = self.editing() else { return };
        self.cat.pick(key, name);
        self.write(true, |fs| {
            let Some(f) = fs.iter_mut().find(|f| f.id == id) else { return };
            if f.apps.iter().any(|k| same(k, key)) {
                f.apps.retain(|k| !same(k, key));
            } else {
                add_to_folder(fs, &id, key);
            }
        });
    }

    /// An emoji typed or pasted: its first, drawn to a picture.
    fn typed(&self, text: &str) {
        let (Some(id), Some(e)) = (self.editing(), applook::first_emoji(text)) else { return };
        let inbox = self.icon_in.clone();
        std::thread::spawn(move || inbox.put((id, applook::emoji_url(&e))));
    }

    /// Windows' Open dialog for the folder's own picture.
    fn pick_image(&self) {
        let Some(id) = self.editing() else { return };
        let (inbox, owner, es) = (self.icon_in.clone(), platform::framed_hwnd(), self.es());
        std::thread::spawn(move || {
            let filter = Filter { name: if es { "Imágenes" } else { crate::lang::en("Images") }, spec: picture::FILTER };
            let Some(path) = dialogs::open_file(owner, "", &filter) else { return };
            inbox.put((id, picture::icon_url(std::path::Path::new(&path))));
        });
    }

    /// Any program or shortcut, even one Start doesn't list: into the folder once picked.
    fn from_file(&self) {
        let (inbox, owner, es) = (self.program.clone(), platform::framed_hwnd(), self.es());
        std::thread::spawn(move || {
            let (title, filter) = if es { ("Elegir un programa", "Programas y accesos directos") } else { ("Choose a program", "Programs and shortcuts") };
            if let Some(a) = applook::pick_program(owner, title, filter) {
                inbox.put(a);
            }
        });
    }

    /// The folder goes (its apps back on the bar: the dock's), and its editor.
    fn delete(&self) {
        let Some(id) = self.editing() else { return };
        self.st.borrow_mut().editing = None;
        if let Some(ui) = self.ui.upgrade() {
            ui.global::<FolderOpts>().set_armed(false);
            ui.global::<Nav>().set_view(SharedString::new());
        }
        self.write(true, |fs| fs.retain(|f| f.id != id));
    }

    /// A folder's icon as a picture (its data URL decoded once).
    fn icon(&self, url: &str) -> Option<Image> {
        if url.is_empty() {
            return None;
        }
        let mut st = self.st.borrow_mut();
        if let Some(img) = st.icons.get(url) {
            return img.clone();
        }
        if st.icons.len() >= ICONS_MAX {
            st.icons.clear();
        }
        let img = crate::apps::data_url_image(url);
        st.icons.insert(url.to_owned(), img.clone());
        img
    }

    /// Folder `f`'s face, `px` square: its look (or the others'), its first apps as the bar
    /// shows them, its picture, its colour.
    fn face(&self, f: &Folder, base: Look, looks: &Looks, accent: &str, px: u32) -> Image {
        let look = if f.look.is_empty() { base } else { Look::parse(&f.look) };
        let minis: Vec<Image> = f.apps.iter().take(4).filter_map(|k| self.cat.bar_icon(k, looks, accent)).collect();
        let icon = self.icon(&f.icon);
        folder::compose(&Face { look, minis: &minis, icon: icon.as_ref(), tint: folder::tint(&f.color, accent) }, px)
    }

    /// An app's name in the folder: the user's own for it, else its own.
    fn app_name(&self, k: &str, looks: &Looks) -> String {
        catalog::stored(looks, k).map(|l| l.name).filter(|n| !n.is_empty()).unwrap_or_else(|| self.cat.name_of(k))
    }

    /// The page as the settings, the lists and the icons are now.
    pub fn refresh(&self) {
        let Some(ui) = self.ui.upgrade() else { return };
        if !self.st.borrow().opened {
            return;
        }
        let o = ui.global::<FolderOpts>();
        let es = ui.global::<Kit>().get_es();
        let fs = self.folders();
        let looks = catalog::looks(&self.store);
        let accent = catalog::accent(&self.store);
        let base = Look::parse(self.store.get("folderLook").as_ref().and_then(|v| v.as_str()).unwrap_or_default());

        let mine = fs.iter().map(|f| FolderRow { id: f.id.as_str().into(), name: f.name.as_str().into(), count: count_text(f.apps.len(), es).into(), face: self.face(f, base, &looks, &accent, FACE_PX) });
        catalog::sync(&self.mine, mine.collect());

        let Some(id) = self.editing() else { return };
        // Deleted (here or on the bar) while its editor is open: back to the list.
        let Some(f) = fs.iter().find(|f| f.id == id) else {
            self.st.borrow_mut().editing = None;
            ui.global::<Nav>().set_view(SharedString::new());
            return;
        };
        let count = self.store.get("folderCount").and_then(|v| v.as_bool()).unwrap_or(false);
        let look = if f.look.is_empty() { base } else { Look::parse(&f.look) };
        let members = f
            .apps
            .iter()
            .map(|k| {
                let icon = self.cat.bar_icon(k, &looks, &accent);
                FolderMember { key: k.as_str().into(), name: self.app_name(k, &looks).into(), has_icon: icon.is_some(), icon: icon.unwrap_or_default() }
            })
            .collect();
        catalog::sync(&self.members, members);
        o.set_view(FolderView {
            id: f.id.as_str().into(),
            name: f.name.as_str().into(),
            label: if f.name.is_empty() { new_name(es) } else { f.name.as_str() }.into(),
            color_mode: catalog::mode_of(&f.color),
            color: catalog::color_of(&f.color),
            look_index: LOOKS.iter().position(|l| *l == f.look).map_or(0, |i| i as i32 + 1),
            icon_look: look == Look::Icon,
            has_icon: !f.icon.is_empty(),
            face: self.face(f, base, &looks, &accent, STAGE_PX),
            count: if count { f.apps.len() as i32 } else { -1 },
        });

        // The list to add from (its icons asked only while it's open): every app that matches,
        // ticked when in this folder, tagged with the other folder it's in.
        let st = self.st.borrow();
        let adding = o.get_adding();
        let found = self.cat.found(st.source, &st.query, |_| true);
        let rows = found.iter().flatten().take(MAX).map(|(k, name)| {
            let icon = if adding { self.cat.bar_icon(k, &looks, &accent) } else { None };
            let tag = match folder_of(&fs, k) {
                Some(other) if other.id != id => {
                    if es { format!("En «{}»", other.name) } else { format!("In \"{}\"", other.name) }
                }
                _ => String::new(),
            };
            PickRow { key: k.as_str().into(), name: name.as_str().into(), has_icon: icon.is_some(), icon: icon.unwrap_or_default(), done: f.apps.iter().any(|x| same(x, k)), tag: tag.into() }
        });
        catalog::sync(&self.rows, rows.collect());
        o.set_source(st.source as i32);
        o.set_loading(found.is_none());
        o.set_more(found.map_or(0, |f| f.len().saturating_sub(MAX)) as i32);
    }

    /// The threads' answers: the emoji drawn, a folder's picture, a program picked (into the
    /// folder); and a folder left without a name when its editor closed.
    pub fn frame(&self) {
        if let Some(urls) = self.emoji_in.take() {
            let drawn: Vec<(&'static str, String, Image)> = urls.into_iter().filter_map(|(e, u)| u.and_then(|u| crate::apps::data_url_image(&u).map(|img| (e, u, img)))).collect();
            let shown: Vec<Image> = drawn.iter().map(|(_, _, img)| img.clone()).collect();
            self.st.borrow_mut().emoji = drawn;
            if let Some(ui) = self.ui.upgrade() {
                ui.global::<FolderOpts>().set_emoji(ModelRc::new(VecModel::from(shown)));
            }
            self.cards();
        }
        if let Some((id, Some(url))) = self.icon_in.take() {
            self.set_on(&id, true, |f| f.icon = url);
        }
        if let Some((k, name)) = self.program.take() {
            self.toggle(&k, &name);
        }
        let open = self.st.borrow().editing.clone();
        if let Some(id) = open
            && self.editing().as_deref() != Some(id.as_str())
        {
            self.leave();
        }
    }

    /// When a thread's answer waits.
    pub fn due(&self) -> Option<Instant> {
        self.emoji_in.due().into_iter().chain(self.icon_in.due()).chain(self.program.due()).min()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(id: &str, apps: &[&str]) -> Folder {
        Folder { id: id.into(), name: id.into(), apps: apps.iter().map(|a| a.to_string()).collect(), ..Folder::default() }
    }

    #[test]
    fn an_app_in_one_folder() {
        let mut fs = vec![folder("fa", &[r"C:\Tools\Notes.exe", r"C:\Tools\Paint.exe"]), folder("fb", &[r"C:\Games\Chess.exe"])];
        add_to_folder(&mut fs, "fb", r"c:\tools\notes.exe");
        assert_eq!(fs[0].apps, [r"C:\Tools\Paint.exe"]);
        assert_eq!(fs[1].apps, [r"C:\Games\Chess.exe", r"c:\tools\notes.exe"]);
        assert_eq!(folder_of(&fs, r"C:\TOOLS\NOTES.EXE").map(|f| f.id.as_str()), Some("fb"));
        assert!(folder_of(&fs, r"C:\Tools\Mail.exe").is_none());
    }

    #[test]
    fn dragged_apps() {
        let mut apps: Vec<String> = ["a", "b", "c", "d"].map(String::from).to_vec();
        assert!(place(&mut apps, "a", 2));
        assert_eq!(apps, ["b", "c", "a", "d"]);
        assert!(place(&mut apps, "d", 0));
        assert_eq!(apps, ["d", "b", "c", "a"]);
        assert!(!place(&mut apps, "b", 1));
        assert!(place(&mut apps, "b", 99));
        assert_eq!(apps, ["d", "c", "a", "b"]);
        assert!(!place(&mut apps, "x", 0));
    }

    #[test]
    fn ids_texts_and_views() {
        let id = new_folder_id();
        assert!(id.starts_with('f') && id.len() > 4 && id[1..].chars().all(|c| c.is_ascii_alphanumeric()));
        assert_eq!(count_text(0, true), "Vacía");
        assert_eq!(count_text(1, false), "1 app");
        assert_eq!(count_text(4, true), "4 apps");
        assert_eq!(id_of("folder:f1abc"), Some("f1abc"));
        assert_eq!(id_of("folder:"), None);
        assert_eq!(id_of(r"app:C:\Tools\Notes.exe"), None);
    }

    #[test]
    fn demo_tiles_are_rounded() {
        let img = demo_app(DEMO[0].0, DEMO[0].1, 32);
        let px = img.to_rgba8().unwrap();
        let p = |x: usize, y: usize| px.as_slice()[y * 32 + x];
        // The corner is out, the middle in, coloured between the two.
        assert_eq!(p(0, 0).a, 0);
        assert_eq!(p(16, 16).a, 255);
        assert!(p(1, 16).r >= 0xe2 && p(30, 16).g <= 0x7a);
    }
}
