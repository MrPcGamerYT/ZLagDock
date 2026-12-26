//! "Your setups" (ui/settings/backup.slint): saving the whole config under a
//! name, applying, exporting and deleting saved ones, a file to export to or import from. Applying
//! or importing first keeps the current config as "~previous" (zlagdock_core::backup), so it can be
//! undone. The file dialogs and an apply (which may restart the bar) run on threads; their answer
//! comes back through an inbox. Each card shows the bar its setup gives (the bar's preview), read
//! from its file again only when that changes.
use super::cfg::Store;
use super::preview::Previewer;
use crate::platform;
use crate::ui::{Backup, PreviewLook, SettingsUi, Setup};
use crate::widgets::Inbox;
use zlagdock_core::backup::{self, PREVIOUS};
use zlagdock_core::settings;
use zlagdock_core::shell::dialogs::{self, Filter};
use slint::{ComponentHandle, Model, SharedString, Timer, TimerMode, VecModel, Weak};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, SystemTime};

/// How a thread's work ended.
enum Done {
    /// Applied (a saved setup, or an imported file kept under this name): it glows.
    Applied(String),
    Imported(String),
    /// The file picked isn't a Z LAG Dock setup.
    Bad,
    /// Exported, cancelled, or failed (logged): nothing to show.
    Quiet,
}

#[derive(Clone)]
pub struct BackupGroup {
    ui: Weak<SettingsUi>,
    store: Store,
    preview: Previewer,
    setups: Rc<VecModel<Setup>>,
    /// Each setup's preview, with when its file was written (None: unreadable).
    looks: Rc<RefCell<HashMap<String, (Option<SystemTime>, Option<PreviewLook>)>>>,
    done: Inbox<Done>,
    /// Delete armed (3 s), and the glow's end.
    armed: Rc<Timer>,
    lit: Rc<Timer>,
}

/// The bar's exe, to start it again after an import changed its state: this one.
fn exe() -> std::path::PathBuf {
    std::env::current_exe().unwrap_or_default()
}

impl BackupGroup {
    pub fn new(ui: &SettingsUi, store: &Store, preview: &Previewer) -> Self {
        let g = BackupGroup {
            ui: ui.as_weak(),
            store: store.clone(),
            preview: preview.clone(),
            setups: Rc::new(VecModel::default()),
            looks: Default::default(),
            done: Inbox::new(),
            armed: Default::default(),
            lit: Default::default(),
        };
        let b = ui.global::<Backup>();
        b.set_setups(g.setups.clone().into());
        b.on_trim(|t| t.trim().into());
        let me = g.clone();
        b.on_save(move |name| me.save(&name));
        let me = g.clone();
        b.on_apply(move |name| me.apply(name.to_string()));
        let me = g.clone();
        b.on_export(move |name| me.export(name.to_string()));
        let me = g.clone();
        b.on_import(move || me.import());
        let me = g.clone();
        b.on_delete(move |name| me.delete(name.to_string()));
        // After the group is built, not while.
        let me = g.clone();
        b.on_shown(move || {
            let me = me.clone();
            Timer::single_shot(Duration::ZERO, move || me.refresh());
        });
        g.refresh();
        g
    }

    /// The list again, from the profiles folder (also when another page saved one: Templates
    /// keeps "~previous"). Cards that stay are moved, not made again (they slide to their new
    /// place; new ones come in).
    pub fn refresh(&self) {
        let new = backup::list();
        self.looks.borrow_mut().retain(|n, _| new.contains(n));
        let m = &self.setups;
        let at = |i: usize, n: &str| m.row_data(i).is_some_and(|s| s.name.as_str() == n);
        for i in (0..m.row_count()).rev() {
            if !new.iter().any(|n| at(i, n)) {
                m.remove(i);
            }
        }
        for (i, n) in new.iter().enumerate() {
            let card = self.card(n);
            if at(i, n) {
                if m.row_data(i).as_ref() != Some(&card) {
                    m.set_row_data(i, card);
                }
                continue;
            }
            if let Some(j) = (i + 1..m.row_count()).find(|&j| at(j, n)) {
                m.remove(j);
            }
            m.insert(i, card);
        }
    }

    /// Setup `name`'s card: its preview read again only if its file changed since.
    fn card(&self, name: &str) -> Setup {
        let when = backup::modified(name);
        let cached = self.looks.borrow().get(name).filter(|(w, _)| *w == when).map(|(_, l)| l.clone());
        let pv = cached.unwrap_or_else(|| {
            let pv = backup::get(name).ok().map(|c| {
                let s = c.get("settings").filter(|v| v.is_object()).map(|v| v.to_string());
                self.preview.look(&settings::parse(s.as_deref()))
            });
            self.looks.borrow_mut().insert(name.to_owned(), (when, pv.clone()));
            pv
        });
        Setup { name: name.into(), has_pv: pv.is_some(), pv: pv.unwrap_or_default() }
    }

    /// `name`'s card glows for a moment.
    fn glow(&self, name: &str) {
        let Some(ui) = self.ui.upgrade() else { return };
        ui.global::<Backup>().set_lit(name.into());
        let weak = self.ui.clone();
        self.lit.start(TimerMode::SingleShot, Duration::from_millis(60), move || {
            if let Some(ui) = weak.upgrade() {
                ui.global::<Backup>().set_lit(SharedString::new());
            }
        });
    }

    fn busy(&self, on: bool) {
        if let Some(ui) = self.ui.upgrade() {
            let b = ui.global::<Backup>();
            b.set_busy(on);
            if on {
                b.set_note(SharedString::new());
            }
        }
    }

    /// The current config under `name` (Windows' names: "mi dock" replaces "Mi dock", which
    /// keeps its name).
    fn save(&self, name: &str) {
        let name = name.trim();
        if name.is_empty() {
            return;
        }
        self.store.flush(true);
        if let Err(e) = backup::save(name, None) {
            eprintln!("settings: save setup: {e}");
            return;
        }
        self.refresh();
        let key = backup::list().into_iter().find(|n| n.to_lowercase() == name.to_lowercase()).unwrap_or(name.to_string());
        self.glow(&key);
    }

    /// Apply saved setup `name`; what it replaces is kept as "~previous".
    fn apply(&self, name: String) {
        self.store.flush(true);
        self.busy(true);
        let inbox = self.done.clone();
        std::thread::spawn(move || {
            let r = (|| {
                backup::save(PREVIOUS, None)?;
                backup::import(&backup::get(&name)?, &exe())
            })();
            inbox.put(match r {
                Ok(()) => Done::Applied(name),
                Err(e) => {
                    eprintln!("settings: apply setup: {e}");
                    Done::Quiet
                }
            });
        });
    }

    /// Saved setup `name` ("": the current config) to a .Z LAG Dock file the user picks.
    fn export(&self, name: String) {
        if name.is_empty() {
            self.store.flush(true);
        }
        self.busy(true);
        let (inbox, owner) = (self.done.clone(), platform::framed_hwnd());
        std::thread::spawn(move || {
            let r = (|| {
                let config = if name.is_empty() { backup::export() } else { backup::get(&name)? };
                let base = if name.is_empty() || name == PREVIOUS { "Z LAG Dock" } else { name.as_str() };
                let filter = Filter { name: "Z LAG Dock", spec: "*.Z LAG Dock" };
                let Some(path) = dialogs::save_file(owner, "", &filter, &format!("{base}.Z LAG Dock"), "Z LAG Dock") else { return Ok(()) };
                backup::write_file(Path::new(&path), &config)
            })();
            if let Err(e) = r {
                eprintln!("settings: export setup: {e}");
            }
            inbox.put(Done::Quiet);
        });
    }

    /// A .Z LAG Dock (or .json) file the user picks: kept in the list under its file's name, then
    /// applied ("~previous" keeps what it replaces).
    fn import(&self) {
        self.store.flush(true);
        self.busy(true);
        let (inbox, owner) = (self.done.clone(), platform::framed_hwnd());
        std::thread::spawn(move || {
            let filter = Filter { name: "Z LAG Dock", spec: "*.Z LAG Dock;*.json" };
            let Some(path) = dialogs::open_file(owner, "", &filter) else { return inbox.put(Done::Quiet) };
            let path = Path::new(&path);
            let Ok(config) = backup::read_file(path) else { return inbox.put(Done::Bad) };
            let name = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "Z LAG Dock".into());
            let r = (|| {
                backup::save(&name, Some(config.clone()))?;
                backup::save(PREVIOUS, None)?;
                backup::import(&config, &exe())
            })();
            inbox.put(match r {
                Ok(()) => Done::Imported(name),
                Err(e) => {
                    eprintln!("settings: import setup: {e}");
                    Done::Bad
                }
            });
        });
    }

    /// The first click arms Delete (3 s); a second deletes.
    fn delete(&self, name: String) {
        let Some(ui) = self.ui.upgrade() else { return };
        let b = ui.global::<Backup>();
        if b.get_armed().as_str() != name {
            b.set_armed(name.into());
            let weak = self.ui.clone();
            self.armed.start(TimerMode::SingleShot, Duration::from_secs(3), move || {
                if let Some(ui) = weak.upgrade() {
                    ui.global::<Backup>().set_armed(SharedString::new());
                }
            });
            return;
        }
        self.armed.stop();
        b.set_armed(SharedString::new());
        if let Err(e) = backup::delete(&name) {
            eprintln!("settings: delete setup: {e}");
        }
        self.refresh();
    }

    /// The threads' answers.
    pub fn frame(&self) {
        let Some(done) = self.done.take() else { return };
        self.busy(false);
        self.refresh();
        let Some(ui) = self.ui.upgrade() else { return };
        match done {
            Done::Applied(n) => self.glow(&n),
            Done::Imported(n) => {
                ui.global::<Backup>().set_note("imported".into());
                self.glow(&n);
            }
            Done::Bad => ui.global::<Backup>().set_note("bad".into()),
            Done::Quiet => {}
        }
    }

    /// For the loop's sleep: an answer waiting.
    pub fn due(&self) -> Option<std::time::Instant> {
        self.done.due()
    }
}
