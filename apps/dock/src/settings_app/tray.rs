//! Tray's own (ui/settings/tray.slint): every icon's
//! entry completed for the page to read by key (`complete`), an icon's editor opening (the
//! keyboard's reads this PC's layouts, on a thread), an icon taken out onto the bar or put back in
//! the tray, the keyboard indicator's own texts, the open editor's preview (the icon and its panel
//! as the bar draws them, on sample data), and "Customize icon…" / "Customize panel…" of an icon's menu on
//! the bar (`focus`).
//! The rest of the page is bound to the settings by key (Cfg).
use super::cfg::Store;
use super::samples::{Samples, tray_icon};
use crate::ui::{Cfg, Hosted, KbdLayout, Kit, Nav, SettingsUi, Tray, TrayIconDef};
use crate::widgets::{Inbox, schemas};
use zlagdock_core::settings::{self, SysIcon};
use zlagdock_core::sources::keyboard;
use serde_json::{Map, Value};
use slint::{ComponentHandle, Model, ModelRc, VecModel, Weak};
use std::cell::RefCell;
use std::rc::Rc;

/// The icons the page lists, as tray.slint's `Tray.icons`: Windows' own, then Z LAG Dock's status
/// icons, the keyboard layout and the hardware.
const ICONS: [&str; 9] = ["volume", "network", "power", "bluetooth", "notifications", "mic", "awake", "keyboard", "hardware"];

/// The longest text of the user's own for a layout (the icon stays about as wide as Windows' codes).
const LABEL_MAX: usize = 5;

/// Where the keyboard indicator's texts are kept, by the layout's id.
const LABELS: &str = "traySystem.keyboard.opts.labels";

/// The editor's preview: its icons' size, px (tray.slint's `CardStage`, `PanelStage`).
const PREVIEW_ICON: f32 = 34.0;

/// Every listed icon with its entry (one nobody edited yet isn't in settings.json: the bar reads it
/// as the defaults), and those of a widget type with its options brought up to date by its
/// options.json, as the bar reads them (old keys go, missing ones get their default).
pub fn complete(json: &mut Value) {
    let Some(root) = json.as_object_mut() else { return };
    let Some(tray) = root.entry("traySystem").or_insert_with(|| Value::Object(Map::new())).as_object_mut() else { return };
    let def = serde_json::to_value(SysIcon::default()).unwrap_or_default();
    let def = def.as_object().cloned().unwrap_or_default();
    for k in ICONS {
        let had_click = tray.get(k).and_then(|i| i.get("click")).is_some();
        let Some(icon) = tray.entry(k).or_insert_with(|| Value::Object(def.clone())).as_object_mut() else { continue };
        for (f, v) in &def {
            icon.entry(f.as_str()).or_insert_with(|| v.clone());
        }
        // Never chosen: this Windows' own default click ("auto" for the Quick Settings icons).
        if !had_click {
            icon.insert("click".into(), settings::default_click(k).into());
        }
        if let Some(schema) = settings::kind_of(k).and_then(schemas::hosted) {
            let opts = icon.get("opts").cloned().unwrap_or(Value::Null);
            icon.insert("opts".into(), schema.read(&opts).to_value());
        }
    }
}

/// A layout as the page shows it: Windows' own text the placeholder (widgets/keyboard.rs `label`,
/// with nothing of the user's).
fn layout(l: &keyboard::Layout) -> KbdLayout {
    let auto = if l.tag.is_empty() { l.code.clone() } else { format!("{} {}", l.code, l.tag) };
    KbdLayout { id: l.id.as_str().into(), name: l.name.as_str().into(), keyboard: l.keyboard.as_str().into(), auto: auto.into() }
}

/// `text` as a layout's own: trimmed, at most [`LABEL_MAX`] characters ("": Windows' own).
fn label_text(text: &str) -> String {
    text.trim().chars().take(LABEL_MAX).collect()
}

/// Icon `k` is out on the bar: a widget of its type is, anywhere but next to the tray (core's
/// `Settings::taken_out`), in the settings as JSON.
fn taken_out(json: Option<Value>, k: &str) -> bool {
    let Some(kind) = settings::kind_of(k) else { return false };
    let out = |w: &Value| w.get("type").and_then(Value::as_str) == Some(kind) && w.get("place").and_then(Value::as_str) != Some("tray");
    json.as_ref().and_then(Value::as_array).is_some_and(|ws| ws.iter().any(out))
}

#[derive(Clone)]
pub struct TrayPage {
    ui: Weak<SettingsUi>,
    store: Store,
    layouts: Inbox<Vec<keyboard::Layout>>,
    /// The editor's preview, and the icon and settings' revision it last showed.
    samples: Rc<Samples>,
    shown: Rc<RefCell<Option<(String, i32)>>>,
}

impl TrayPage {
    pub fn new(ui: &SettingsUi, store: &Store) -> Self {
        store.fill(complete);
        let p = TrayPage { ui: ui.as_weak(), store: store.clone(), layouts: Inbox::new(), samples: Default::default(), shown: Default::default() };
        let t = ui.global::<Tray>();
        let me = p.clone();
        t.on_open(move |k| me.open(&k));
        let me = p.clone();
        t.on_place(move |k, bar| me.place(&k, bar));
        let me = p.clone();
        t.on_read_out(move |k| taken_out(me.store.get("widgets"), &k));
        let me = p.clone();
        ui.global::<Hosted>().on_label(move |id, text| me.label(&id, &text));
        p
    }

    /// Icon `k`'s editor. The keyboard's lists this PC's layouts: read again each time (one may
    /// have been added), the last ones shown meanwhile.
    fn open(&self, k: &str) {
        let Some(ui) = self.ui.upgrade() else { return };
        if k == "keyboard" {
            let inbox = self.layouts.clone();
            std::thread::spawn(move || inbox.put(keyboard::list()));
        }
        ui.global::<Tray>().set_tab(0);
        ui.global::<Nav>().set_view(k.into());
    }

    /// Icon `k` out onto the bar, or back in the tray: its options stay where they are.
    fn place(&self, k: &str, bar: bool) {
        let mut s = self.store.current();
        if bar {
            settings::take_out(&mut s, k);
        } else {
            settings::put_back(&mut s, k);
        }
        self.store.replace(s);
    }

    /// Layout `id`'s own text, or Windows' own when blank.
    fn label(&self, id: &str, text: &str) {
        let text = label_text(text);
        let mut labels = self.store.get(LABELS).and_then(|v| v.as_object().cloned()).unwrap_or_default();
        if text.is_empty() {
            labels.remove(id);
        } else {
            labels.insert(id.to_owned(), Value::String(text));
        }
        self.store.set(LABELS, Value::Object(labels), true);
    }

    /// "Customize icon…" from the icon's menu on the bar (`--settings tray <icon>`): its editor;
    /// "Customize panel…" (`<icon>#panel`): on its panel's tab. The hardware icon has none: its row's name, for the page to light up.
    pub fn focus(&self, k: &str) -> Option<String> {
        let ui = self.ui.upgrade()?;
        let (k, tab) = k.strip_suffix("#panel").map_or((k, 0), |k| (k, 1));
        let ic: TrayIconDef = ui.global::<Tray>().get_icons().iter().find(|ic| ic.k.as_str() == k)?;
        if ic.clicks.row_count() > 0 || !ic.fixed_en.is_empty() {
            self.open(k);
            ui.global::<Tray>().set_tab(tab);
            return None;
        }
        let es = ui.global::<Kit>().get_es();
        Some(if es { &*ic.es } else { crate::lang::en(&ic.en) }.to_string())
    }

    /// The threads' answers: the layouts read (none: they couldn't be). The open editor's preview.
    pub fn frame(&self) {
        let Some(ui) = self.ui.upgrade() else { return };
        if let Some(list) = self.layouts.take() {
            let h = ui.global::<Hosted>();
            h.set_layouts_read(if list.is_empty() { -1 } else { 1 });
            h.set_layouts(ModelRc::new(VecModel::from(list.iter().map(layout).collect::<Vec<_>>())));
        }
        self.preview(&ui);
    }

    /// The open editor's icon and its panel as the bar draws them, with the icon's options as they
    /// are now (a slider being dragged too): only when the icon or the settings changed.
    fn preview(&self, ui: &SettingsUi) {
        let nav = ui.global::<Nav>();
        let view = nav.get_view();
        if nav.get_current().id.as_str() != "tray" || view.is_empty() {
            return;
        }
        let key = (view.to_string(), ui.global::<Cfg>().get_rev());
        if self.shown.borrow().as_ref() == Some(&key) {
            return;
        }
        let s = self.store.current();
        let shown = tray_icon(&s, &key.0).and_then(|w| self.samples.show(&w.id, &w, &s, PREVIEW_ICON)).unwrap_or_default();
        self.samples.prune();
        *self.shown.borrow_mut() = Some(key);
        let t = ui.global::<Tray>();
        t.set_card(shown.card);
        t.set_pops(shown.panel.is_some() && crate::widgets::has_panel(&view));
        if let Some((d, w, h)) = shown.panel {
            t.set_panel(d);
            t.set_panel_w(w);
            t.set_panel_h(h);
        }
    }

    /// When a thread's answer waits.
    pub fn due(&self) -> Option<std::time::Instant> {
        self.layouts.due()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn every_icon_completed() {
        let mut j = serde_json::to_value(zlagdock_core::settings::Settings::default()).unwrap();
        j["traySystem"] = json!({ "volume": { "show": false, "opts": { "wheelStep": 7, "pop": true, "hover": { "mic": true } } } });
        complete(&mut j);
        for k in ICONS {
            assert!(j["traySystem"][k]["click"].is_string(), "{k}");
        }
        // What was there stays; what wasn't gets its default; old keys go.
        let v = &j["traySystem"]["volume"];
        assert_eq!(v["show"], json!(false));
        assert_eq!(v["hover"], json!("panel"));
        assert_eq!(v["opts"]["wheelStep"], json!(7));
        assert_eq!(v["opts"]["hover"]["mic"], json!(true));
        assert_eq!(v["opts"]["hover"]["apps"], json!(true));
        assert!(v["opts"].get("pop").is_none());
        // The status icons and the hardware have no options.
        assert!(j["traySystem"]["mic"].get("opts").is_none());
        assert!(j["traySystem"]["keyboard"]["opts"]["labels"].is_object());
        // Still settings.
        assert!(serde_json::from_value::<zlagdock_core::settings::Settings>(j).is_ok());
    }

    #[test]
    fn layouts_and_texts() {
        let l = keyboard::Layout { id: "f0010c0a".into(), code: "ESP".into(), tag: "INTL".into(), name: "Spanish (Spain)".into(), keyboard: "US-International".into() };
        assert_eq!(layout(&l).auto.as_str(), "ESP INTL");
        assert_eq!(label_text("  ñandúes "), "ñandú");
        assert_eq!(label_text("   "), "");
        let widgets = Some(json!([{ "id": "sound-1", "type": "sound" }, { "id": "power-1", "type": "battery", "place": "tray" }]));
        assert!(taken_out(widgets.clone(), "volume"));
        assert!(!taken_out(widgets.clone(), "power"));
        assert!(!taken_out(widgets, "network"));
        assert!(!taken_out(None, "mic"));
    }
}
