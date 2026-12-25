//! Start menu's own (ui/settings/start.slint): the button's own image (picked
//! in Windows' Open dialog and made a 128 px icon, on a thread: core's `shell::picture`) and its
//! picture on the page, the search's folders (Windows' folder dialog, on a thread), the exclusions
//! as typed (saved a moment after the last key: each change has the bar read its folders again)
//! and the content search's prefix. The rest of the page is bound to the settings by key (Cfg).
use super::cfg::Store;
use crate::platform;
use crate::ui::{Kit, SettingsUi, StartOpts};
use crate::widgets::Inbox;
use zlagdock_core::shell::applook::pick_folder;
use zlagdock_core::shell::dialogs::{self, Filter};
use zlagdock_core::shell::picture;
use serde_json::{Value, json};
use slint::{ComponentHandle, Timer, Weak};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

/// The exclusions are saved this long after the last key.
const EXCLUDE_AFTER: Duration = Duration::from_millis(800);

/// The exclusions as typed: names or paths between commas, blanks gone.
fn exclusions(text: &str) -> Vec<String> {
    text.split(',').map(str::trim).filter(|s| !s.is_empty()).map(String::from).collect()
}

/// `folders` with `f` added at the end, unless it's there already (Windows' paths: case aside).
fn with_folder(folders: &[String], f: &str) -> Option<Vec<String>> {
    if folders.iter().any(|x| x.eq_ignore_ascii_case(f)) {
        return None;
    }
    Some(folders.iter().cloned().chain(std::iter::once(f.to_owned())).collect())
}

#[derive(Clone)]
pub struct StartPage {
    ui: Weak<SettingsUi>,
    store: Store,
    /// A picked image made an icon (None: it wasn't a picture this PC reads).
    image: Inbox<Option<String>>,
    folder: Inbox<String>,
    typing: Rc<Timer>,
    /// The `startImage` drawn last (decoding it again only when it changes).
    drawn: Rc<RefCell<String>>,
}

impl StartPage {
    pub fn new(ui: &SettingsUi, store: &Store) -> Self {
        let p = StartPage { ui: ui.as_weak(), store: store.clone(), image: Inbox::new(), folder: Inbox::new(), typing: Default::default(), drawn: Default::default() };
        let s = ui.global::<StartOpts>();
        let me = p.clone();
        s.on_pick_image(move || me.pick_image());
        let me = p.clone();
        s.on_add_folder(move || me.add_folder());
        let me = p.clone();
        s.on_remove_folder(move |f| {
            let list: Vec<String> = me.store.strings("searchFolders").into_iter().filter(|x| *x != f.as_str()).collect();
            me.store.set("searchFolders", json!(list), true);
        });
        let me = p.clone();
        s.on_exclude_typed(move |text| {
            let (store, text) = (me.store.clone(), text.to_string());
            me.typing.start(slint::TimerMode::SingleShot, EXCLUDE_AFTER, move || store.set("searchExclude", json!(exclusions(&text)), true));
        });
        let me = p.clone();
        s.on_prefix(move |text| me.store.set("searchPrefix", Value::String(text.trim().to_owned()), true));
        p.refresh();
        p
    }

    fn es(&self) -> bool {
        self.ui.upgrade().is_some_and(|ui| ui.global::<Kit>().get_es())
    }

    /// The button's image and the exclusions as the settings have them now.
    pub fn refresh(&self) {
        let Some(ui) = self.ui.upgrade() else { return };
        let s = ui.global::<StartOpts>();
        let url = self.store.get("startImage").and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default();
        if *self.drawn.borrow() != url {
            let img = crate::apps::data_url_image(&url);
            s.set_has_image(img.is_some());
            s.set_image(img.unwrap_or_default());
            *self.drawn.borrow_mut() = url;
        }
        // While being typed in, the field keeps what's typed (KitTextField).
        s.set_exclude(self.store.strings("searchExclude").join(", ").into());
    }

    /// Windows' Open dialog for the button's image; it becomes the icon once read.
    fn pick_image(&self) {
        let (inbox, owner, es) = (self.image.clone(), platform::framed_hwnd(), self.es());
        std::thread::spawn(move || {
            let filter = Filter { name: if es { "Imágenes" } else { crate::lang::en("Images") }, spec: picture::FILTER };
            let Some(path) = dialogs::open_file(owner, "", &filter) else { return };
            inbox.put(picture::icon_url(std::path::Path::new(&path)));
        });
    }

    /// Windows' folder dialog: the folder joins the search's.
    fn add_folder(&self) {
        let (inbox, owner) = (self.folder.clone(), platform::framed_hwnd());
        let title = if self.es() { "Elige una carpeta para la búsqueda de Inicio" } else { "Choose a folder for Start's search" };
        std::thread::spawn(move || {
            if let Some(f) = pick_folder(owner, title) {
                inbox.put(f);
            }
        });
    }

    /// The threads' answers.
    pub fn frame(&self) {
        if let Some(Some(url)) = self.image.take() {
            self.store.set("startImage", Value::String(url), true);
            self.store.set("startIcon", Value::String("custom".into()), true);
            self.refresh();
        }
        if let Some(f) = self.folder.take()
            && let Some(list) = with_folder(&self.store.strings("searchFolders"), &f)
        {
            self.store.set("searchFolders", json!(list), true);
        }
    }

    /// When a thread's answer waits.
    pub fn due(&self) -> Option<std::time::Instant> {
        self.image.due().into_iter().chain(self.folder.due()).min()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_lists() {
        assert_eq!(exclusions(" node_modules, *.tmp ,, "), ["node_modules", "*.tmp"]);
        assert!(exclusions("  ").is_empty());
        let had = vec![r"D:\Projects".to_string()];
        assert_eq!(with_folder(&had, r"d:\projects"), None);
        assert_eq!(with_folder(&had, r"E:\Music").unwrap(), [r"D:\Projects", r"E:\Music"]);
    }
}
