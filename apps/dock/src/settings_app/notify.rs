//! Notifications' own (ui/settings/notify.slint): the notification sound's
//! list (Windows' sounds that suit a notification, "None", the user's uploads, "Upload…"), playing
//! it, uploading a .wav (Windows' Open dialog, on a thread) and the test notification. The rest of
//! the page is bound to the settings by key (Cfg).
use super::cfg::Store;
use crate::platform;
use crate::ui::{Kit, KitItem, Notify, SettingsUi};
use crate::widgets::Inbox;
use zlagdock_core::shell::dialogs::{self, Filter};
use zlagdock_core::sounds;
use zlagdock_core::sources::notifications;
use serde_json::Value;
use slint::{ComponentHandle, ModelRc, SharedString, VecModel, Weak};
use std::cell::RefCell;
use std::rc::Rc;

/// Windows' own sounds that suit a notification: their name (en, es) and file in %WINDIR%\Media.
const WIN_SOUNDS: [(&str, &str, &str); 10] = [
    ("Message", "Mensaje", "Windows Notify Messaging"),
    ("Email", "Correo", "Windows Notify Email"),
    ("Calendar", "Calendario", "Windows Notify Calendar"),
    ("Nudge", "Toque", "Windows Message Nudge"),
    ("Proximity", "Proximidad", "Windows Proximity Notification"),
    ("Soft", "Suave", "Windows Background"),
    ("Chimes", "Campanillas", "chimes"),
    ("Chord", "Acorde", "chord"),
    ("Ding", "Ding", "ding"),
    ("Tada", "Tada", "tada"),
];

/// The list's last item: not a sound, it opens the file dialog.
const UPLOAD: &str = "upload";

/// An upload's answer: the sound kept (its path), or it wasn't a .wav (None).
type Uploaded = Option<String>;

#[derive(Clone)]
pub struct NotifyPage {
    ui: Weak<SettingsUi>,
    store: Store,
    /// The list's values, in its order ("" Windows' default, "none", a path, UPLOAD).
    values: Rc<RefCell<Vec<String>>>,
    uploaded: Inbox<Uploaded>,
    tested: Inbox<bool>,
}

/// A sound file's name without its folder and ".wav".
fn name(path: &str) -> String {
    let n = path.rsplit(['\\', '/']).next().unwrap_or(path);
    n.strip_suffix(".wav").or_else(|| n.strip_suffix(".WAV")).unwrap_or(n).to_string()
}

/// The list for `current` (the setting) and `mine` (the uploads): its values and items. An upload
/// kept elsewhere (a moved profile...) that's set still shows.
fn list(current: &str, mine: &[String], es: bool) -> (Vec<String>, Vec<KitItem>) {
    let t = |en: &str, sp: &str| SharedString::from(if es { sp } else { crate::lang::en(en) });
    let item = |label: SharedString, group: SharedString| KitItem { label, group, ..Default::default() };
    let mut values = vec![String::new()];
    let mut items = vec![item(t("Windows default", "Predeterminado de Windows"), SharedString::new())];
    for (en, sp, file) in WIN_SOUNDS {
        values.push(format!(r"%WINDIR%\Media\{file}.wav"));
        items.push(item(t(en, sp), SharedString::new()));
    }
    values.push("none".into());
    items.push(item(t("None", "Ninguno"), SharedString::new()));
    let mut own: Vec<String> = mine.to_vec();
    if current.contains(':') && !own.iter().any(|m| m == current) {
        own.push(current.to_string());
    }
    let group = t("Your sounds", "Tus sonidos");
    for p in own {
        items.push(item(name(&p).into(), group.clone()));
        values.push(p);
    }
    values.push(UPLOAD.into());
    items.push(item(t("Upload a sound (.wav)…", "Subir un sonido (.wav)…"), group));
    (values, items)
}

impl NotifyPage {
    pub fn new(ui: &SettingsUi, store: &Store) -> Self {
        let p = NotifyPage { ui: ui.as_weak(), store: store.clone(), values: Default::default(), uploaded: Inbox::new(), tested: Inbox::new() };
        let n = ui.global::<Notify>();
        let me = p.clone();
        n.on_pick_sound(move |i| me.pick(i as usize));
        let me = p.clone();
        n.on_play(move || me.play());
        let me = p.clone();
        n.on_test(move || me.test());
        p.refresh();
        p
    }

    /// The sound set now.
    fn current(&self) -> String {
        self.store.get("notifySound").and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default()
    }

    /// The list again: the settings, the uploads or the language changed.
    pub fn refresh(&self) {
        let Some(ui) = self.ui.upgrade() else { return };
        let current = self.current();
        let (values, items) = list(&current, &sounds::list(), ui.global::<Kit>().get_es());
        let n = ui.global::<Notify>();
        n.set_sound(values.iter().position(|v| *v == current).unwrap_or(0) as i32);
        n.set_sounds(ModelRc::new(VecModel::from(items)));
        *self.values.borrow_mut() = values;
    }

    /// A sound picked: set and heard. "Upload…" opens the file dialog instead; the setting keeps
    /// its value until a file comes.
    fn pick(&self, i: usize) {
        let Some(v) = self.values.borrow().get(i).cloned() else { return };
        if v == UPLOAD {
            let (inbox, owner) = (self.uploaded.clone(), platform::framed_hwnd());
            let es = self.ui.upgrade().is_some_and(|ui| ui.global::<Kit>().get_es());
            std::thread::spawn(move || {
                let filter = Filter { name: if es { "Sonido WAV" } else { crate::lang::en("WAV sound") }, spec: "*.wav" };
                let Some(path) = dialogs::open_file(owner, "", &filter) else { return };
                let kept = std::fs::read(&path).ok().and_then(|data| sounds::add(&path, &data).ok());
                inbox.put(kept);
            });
            // The list shows the set one again, not "Upload…".
            self.refresh();
            return;
        }
        self.set(v);
    }

    fn set(&self, v: String) {
        self.store.set("notifySound", Value::String(v), true);
        if let Some(ui) = self.ui.upgrade() {
            ui.global::<Notify>().set_sound_bad(false);
        }
        self.refresh();
        self.play();
    }

    /// Hear the sound set ("None": nothing).
    fn play(&self) {
        let s = self.current();
        if s != "none" {
            std::thread::spawn(move || sounds::preview(&s));
        }
    }

    /// A notification from Z LAG Dock, in the language shown.
    fn test(&self) {
        let es = self.ui.upgrade().is_some_and(|ui| ui.global::<Kit>().get_es());
        let (title, body) = if es { ("Esto es una notificación", "Así se ve cuando llega una.") } else { ("This is a notification", "It looks like this when one arrives.") };
        let inbox = self.tested.clone();
        std::thread::spawn(move || inbox.put(notifications::test(title, body).is_ok()));
    }

    /// The threads' answers.
    pub fn frame(&self) {
        let Some(ui) = self.ui.upgrade() else { return };
        if let Some(ok) = self.tested.take() {
            ui.global::<Notify>().set_test_bad(!ok);
        }
        if let Some(kept) = self.uploaded.take() {
            match kept {
                Some(path) => self.set(path),
                None => {
                    ui.global::<Notify>().set_sound_bad(true);
                    self.refresh();
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sound_list() {
        let mine = vec![r"C:\u\sounds\Pop.wav".to_string()];
        let (values, items) = list(r"D:\old\Bell.wav", &mine, true);
        assert_eq!(values[0], "");
        assert_eq!(values[1], r"%WINDIR%\Media\Windows Notify Messaging.wav");
        assert_eq!(values.len(), items.len());
        // The uploads, the one set from elsewhere too, under "Your sounds"; "Upload…" last.
        let n = values.len();
        assert_eq!(&values[n - 3..], [r"C:\u\sounds\Pop.wav", r"D:\old\Bell.wav", UPLOAD]);
        assert_eq!(items[n - 3].label.as_str(), "Pop");
        assert_eq!(items[n - 3].group.as_str(), "Tus sonidos");
        assert_eq!(items[n - 4].label.as_str(), "Ninguno");
        assert_eq!(name(r"C:\x\y.WAV"), "y");
    }
}
