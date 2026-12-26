//! Settings' values by key for the pages (ui/settings/cfg.slint): the settings as JSON (what
//! settings.json holds), read by path ("magnify", "glass.blur") and written back. A write must
//! still make valid settings (zlagdock-core's `Settings` deserializing it, as `parse` checks each
//! key), else the old value stays. Saved at once, or while a slider is dragged at most every
//! [`WRITE_EVERY`]; the bar follows settings.json live.
use crate::ui::{Cfg, SettingsUi};
use zlagdock_core::settings::{self, Settings};
use serde_json::Value;
use crate::popups::quick::kit;
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel, Weak};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// At most this often while a slider moves.
const WRITE_EVERY: Duration = Duration::from_millis(150);

struct Inner {
    json: Value,
    /// The pages' own completions of what's read (`fill`), run on every load.
    fills: Vec<fn(&mut Value)>,
    /// Edited here, not written yet, and when it's due.
    draft: Option<Settings>,
    due: Option<Instant>,
    /// What was written last: its echo from the watcher is ours, not news.
    wrote: Option<Settings>,
    rev: i32,
}

/// What follows every change as it's made (`Store::watch`).
type Watchers = Rc<RefCell<Vec<Rc<dyn Fn()>>>>;

#[derive(Clone)]
pub struct Store(Rc<RefCell<Inner>>, Weak<SettingsUi>, Watchers);

impl Store {
    /// Bind the pages' `Cfg` to settings `s`.
    pub fn new(ui: &SettingsUi, s: &Settings) -> Self {
        let json = serde_json::to_value(s).unwrap_or_default();
        let st = Store(Rc::new(RefCell::new(Inner { json, fills: Vec::new(), draft: None, due: None, wrote: None, rev: 0 })), ui.as_weak(), Watchers::default());
        let c = ui.global::<Cfg>();
        let r = st.clone();
        c.on_read_bool(move |k| r.get(&k).and_then(|v| v.as_bool()).unwrap_or(false));
        let r = st.clone();
        c.on_read_num(move |k| r.get(&k).and_then(|v| v.as_f64()).unwrap_or(0.0) as f32);
        let r = st.clone();
        c.on_read_str(move |k| r.get(&k).and_then(|v| v.as_str().map(SharedString::from)).unwrap_or_default());
        let r = st.clone();
        c.on_read_pick(move |k, values: ModelRc<SharedString>| {
            let v = r.get(&k);
            let s = v.as_ref().and_then(Value::as_str).unwrap_or_default();
            values.iter().position(|x| x.as_str() == s).map_or(-1, |i| i as i32)
        });
        let w = st.clone();
        c.on_write_bool(move |k, v| w.set(&k, Value::Bool(v), true));
        let w = st.clone();
        c.on_write_num(move |k, v, done| w.set(&k, number(v), done));
        let w = st.clone();
        c.on_write_str(move |k, v| w.set(&k, Value::String(v.into()), true));
        let r = st.clone();
        c.on_read_order(move |k, all: ModelRc<SharedString>, labels: ModelRc<SharedString>| {
            let list = r.strings(&k);
            let list: Vec<&str> = list.iter().map(String::as_str).collect();
            let all: Vec<SharedString> = all.iter().collect();
            let all: Vec<&str> = all.iter().map(SharedString::as_str).collect();
            let label = |x: &str| all.iter().position(|a| *a == x).and_then(|i| labels.row_data(i)).map(|l| l.to_string()).unwrap_or_default();
            // Unknown ids in the setting (an older or newer Z LAG Dock's) aren't shown.
            let list: Vec<&str> = list.into_iter().filter(|x| all.contains(x)).collect();
            ModelRc::new(VecModel::from(kit::order_rows(&list, &all, &label, &|_| String::new())))
        });
        let w = st.clone();
        c.on_write_order(move |k, item, op| {
            if let Some(list) = kit::order_act(&w.strings(&k), &item, op) {
                w.set(&k, serde_json::json!(list), true);
            }
        });
        let r = st.clone();
        c.on_read_list(move |k| ModelRc::new(VecModel::from(r.strings(&k).into_iter().map(SharedString::from).collect::<Vec<_>>())));
        let r = st.clone();
        c.on_read_color(move |k| r.get(&k).and_then(|v| v.as_str().and_then(kit::parse_hex)).unwrap_or_default());
        let r = st.clone();
        c.on_read_has(move |k, item| r.strings(&k).iter().any(|x| x == item.as_str()));
        let w = st.clone();
        c.on_write_set(move |k, item, on, all: ModelRc<SharedString>| {
            let all: Vec<SharedString> = all.iter().collect();
            let all: Vec<&str> = all.iter().map(SharedString::as_str).collect();
            w.set(&k, serde_json::json!(set_of(&w.strings(&k), &item, on, &all)), true);
        });
        let w = st.clone();
        c.on_write_color(move |k, v| w.set(&k, Value::String(kit::hex(v)), true));
        st
    }

    /// Have the settings as read completed by `f` from now on, now too: what settings.json may
    /// leave out and the page needs to read by key, as the bar reads it (a tray icon nobody
    /// edited yet, a widget type's options with their defaults). Written with the next change.
    pub fn fill(&self, f: fn(&mut Value)) {
        let mut i = self.0.borrow_mut();
        f(&mut i.json);
        i.fills.push(f);
        drop(i);
        self.bump();
    }

    /// `json` as the pages read it: the settings, completed.
    fn load(i: &mut Inner, json: Value) {
        i.json = json;
        for f in &i.fills {
            f(&mut i.json);
        }
    }

    /// The value at `path` now (the draft included).
    pub fn get(&self, path: &str) -> Option<Value> {
        let i = self.0.borrow();
        path.split('.').try_fold(&i.json, |v, k| v.get(k)).cloned()
    }

    /// A list of texts at `path` (none when it isn't one).
    pub fn strings(&self, path: &str) -> Vec<String> {
        self.get(path).and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default()
    }

    /// The settings now (the draft included).
    pub fn current(&self) -> Settings {
        let i = self.0.borrow();
        i.draft.clone().unwrap_or_else(|| serde_json::from_value(i.json.clone()).unwrap_or_default())
    }

    /// Set `path` to `v`: kept if the settings still make sense, then written (`now`) or soon.
    pub fn set(&self, path: &str, v: Value, now: bool) {
        let mut i = self.0.borrow_mut();
        let mut json = i.json.clone();
        let mut at = &mut json;
        let keys: Vec<&str> = path.split('.').collect();
        for k in &keys[..keys.len() - 1] {
            let Some(next) = at.get_mut(*k) else { return };
            at = next;
        }
        let Some(obj) = at.as_object_mut() else { return };
        obj.insert(keys[keys.len() - 1].to_owned(), v);
        let Ok(s) = serde_json::from_value::<Settings>(json.clone()) else {
            drop(i);
            self.bump(); // refused: the control shows the old value again
            return;
        };
        i.json = json;
        i.draft = Some(s);
        let at = Instant::now();
        i.due = Some(if now { at } else { i.due.unwrap_or(at + WRITE_EVERY) });
        drop(i);
        self.bump();
    }

    /// Replace them all (a template, a reset, an import): written at once.
    pub fn replace(&self, s: Settings) {
        let mut i = self.0.borrow_mut();
        Self::load(&mut i, serde_json::to_value(&s).unwrap_or_default());
        i.draft = Some(s);
        i.due = Some(Instant::now());
        drop(i);
        self.bump();
    }

    /// Call `f` after every change, as it's made (a slider's drag too, before it's written):
    /// what Rust draws from the settings (the bar's preview) follows them as the pages do. `f`
    /// reads the store; it mustn't write to it.
    pub fn watch(&self, f: impl Fn() + 'static) {
        self.2.borrow_mut().push(Rc::new(f));
    }

    /// The pages read again, and the watchers.
    fn bump(&self) {
        let rev = {
            let mut i = self.0.borrow_mut();
            i.rev += 1;
            i.rev
        };
        if let Some(ui) = self.1.upgrade() {
            ui.global::<Cfg>().set_rev(rev);
        }
        let watchers: Vec<Rc<dyn Fn()>> = self.2.borrow().clone();
        for f in watchers {
            f();
        }
    }

    /// settings.json changed (the bar's menu, another app, our own write coming back): show it,
    /// unless it's our own echo or something edited here is still to be written.
    pub fn changed(&self, s: &Settings) {
        let mut i = self.0.borrow_mut();
        if i.draft.is_some() || i.wrote.as_ref() == Some(s) {
            return;
        }
        Self::load(&mut i, serde_json::to_value(s).unwrap_or_default());
        drop(i);
        self.bump();
    }

    /// Write what's due (all of it with `all`: leaving, closing).
    pub fn flush(&self, all: bool) {
        let mut i = self.0.borrow_mut();
        if i.due.is_none_or(|d| !all && d > Instant::now()) {
            return;
        }
        i.due = None;
        let Some(s) = i.draft.take() else { return };
        i.wrote = Some(s.clone());
        drop(i);
        if let Err(e) = settings::update(|x| *x = s) {
            eprintln!("settings: couldn't save: {e}");
        }
    }

    /// When a write is due.
    pub fn due(&self) -> Option<Instant> {
        self.0.borrow().due
    }
}

/// A slider's number as settings.json keeps it: a whole one as an integer (a count's key, `u32`,
/// takes no 4.0), else as it is.
fn number(v: f32) -> Value {
    let v = v as f64;
    if v.fract() == 0.0 && v.abs() < 1e15 { Value::from(v as i64) } else { serde_json::json!(v) }
}

/// List `had` as a set of `all`'s items, with `item` put in (`on`) or taken out: in `all`'s order,
/// what `all` doesn't name gone.
fn set_of(had: &[String], item: &str, on: bool, all: &[&str]) -> Vec<String> {
    all.iter().filter(|&&i| if i == item { on } else { had.iter().any(|h| h == i) }).map(|i| i.to_string()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whole_numbers_are_integers() {
        assert_eq!(number(4.0), serde_json::json!(4));
        assert_eq!(number(0.5), serde_json::json!(0.5));
        let mut j = serde_json::to_value(Settings::default()).unwrap();
        j["trayCols"] = number(4.0);
        assert!(serde_json::from_value::<Settings>(j).is_ok());
    }

    #[test]
    fn sets_keep_their_order() {
        let all = ["search", "start", "devices", "settings"];
        let had = vec!["settings".to_string(), "search".to_string(), "old".to_string()];
        assert_eq!(set_of(&had, "start", true, &all), ["search", "start", "settings"]);
        assert_eq!(set_of(&had, "search", false, &all), ["settings"]);
        assert!(set_of(&[], "start", false, &all).is_empty());
    }

    #[test]
    fn paths_into_the_settings() {
        let json = serde_json::to_value(Settings::default()).unwrap();
        let get = |p: &str| p.split('.').try_fold(&json, |v, k| v.get(k)).cloned();
        assert!(get("magnify").is_some_and(|v| v.is_boolean()));
        assert!(get("glass.blur").is_some_and(|v| v.is_number()));
        assert_eq!(get("nope.deeper"), None);
        // A wrong type doesn't make settings: the old value would stay.
        let mut bad = json.clone();
        bad["magnify"] = Value::String("yes".into());
        assert!(serde_json::from_value::<Settings>(bad).is_err());
    }
}
