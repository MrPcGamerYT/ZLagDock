//! The welcome (ui/settings/welcome.slint): a sheet over the window, opened
//! on a fresh install (the dock opens Settings on "welcome": intro.rs) and by General's "See
//! again". Shown once counts (`onboarded`). Its steps reuse the pages' own parts: the designs
//! (DockOpts), the templates (Themes), Optimizer's figures (Debloat, read every 3 s while it's
//! open); here only what's its own: the widgets its basics step adds or takes away.
use super::cfg::Store;
use super::themes;
use crate::ui::{KitSheets, SettingsUi, Welcome};
use zlagdock_core::settings::{self, Place, Settings};
use serde_json::Value;
use slint::{ComponentHandle, Model, ModelRc, VecModel, Weak};
use std::rc::Rc;

/// The widgets the basics step offers, in its order (beside the clock, like Windows' icons).
const QUICK: [&str; 4] = ["clock", "weather", "battery", "media"];

#[derive(Clone)]
pub struct WelcomeSheet {
    ui: Weak<SettingsUi>,
    store: Store,
    /// Whether the bar has a widget of each of `QUICK`'s types.
    widgets: Rc<VecModel<bool>>,
}

impl WelcomeSheet {
    /// `go`: show a page by its id (Optimizer's link; the sheet closes first).
    pub fn new(ui: &SettingsUi, store: &Store, go: impl Fn(&str) + 'static) -> Self {
        let w = WelcomeSheet { ui: ui.as_weak(), store: store.clone(), widgets: Rc::new(VecModel::from(vec![false; QUICK.len()])) };
        let g = ui.global::<Welcome>();
        g.set_widgets(ModelRc::from(w.widgets.clone()));
        let weak = ui.as_weak();
        g.on_go(move |page| {
            if let Some(ui) = weak.upgrade() {
                ui.global::<KitSheets>().set_open("".into());
            }
            go(page.as_str());
        });
        let me = w.clone();
        g.on_flip(move |kind| me.flip(&kind));
        let me = w.clone();
        store.watch(move || me.refresh());
        w.refresh();
        w
    }

    /// "welcome" (the dock's first start, a second launch's): the sheet, not a page. True if it
    /// was that.
    pub fn route(&self, text: &str) -> bool {
        let page = text.split('\t').next().unwrap_or_default();
        let page = page.strip_prefix("ZLagDock:").map_or(page, |p| p.trim_matches('/'));
        if page != "welcome" {
            return false;
        }
        self.show();
        true
    }

    /// From its first step; shown counts as told.
    pub fn show(&self) {
        let Some(ui) = self.ui.upgrade() else { return };
        let g = ui.global::<Welcome>();
        g.set_step(0);
        g.set_dir(1);
        g.set_whole(false);
        self.store.set("onboarded", Value::Bool(true), true);
        ui.global::<KitSheets>().set_open("welcome".into());
    }

    /// The widgets' chips, as the settings are now (only those that changed).
    fn refresh(&self) {
        for (i, on) in has(&self.store.current()).into_iter().enumerate() {
            if self.widgets.row_data(i) != Some(on) {
                self.widgets.set_row_data(i, on);
            }
        }
    }

    /// A widget of type `kind` out (all of them), or in beside the clock with its type's defaults.
    fn flip(&self, kind: &str) {
        let mut s = self.store.current();
        flip(&mut s, kind, themes::defaults(kind));
        self.store.replace(s);
    }
}

/// Whether `s` has a widget of each of `QUICK`'s types. The battery is the tray's icon
/// (core's `TRAY_ICONS`): whether it's shown.
fn has(s: &Settings) -> Vec<bool> {
    QUICK
        .iter()
        .map(|k| match settings::icon_of(k) {
            Some(n) => s.tray_system.get(n).is_none_or(|c| c.show),
            None => s.widgets.iter().any(|w| w.kind == *k),
        })
        .collect()
}

/// `s` with its widgets of type `kind` gone, or (none) a new one in the tray with `opts`. A tray
/// icon's type (the battery) shows or hides the icon instead: a widget of it next to the tray
/// would only be the icon again.
fn flip(s: &mut Settings, kind: &str, opts: Value) {
    if let Some(n) = settings::icon_of(kind) {
        let icon = s.tray_system.entry(n.to_string()).or_default();
        icon.show = !icon.show;
    } else if s.widgets.iter().any(|w| w.kind == kind) {
        settings::remove_widgets(s, kind);
    } else {
        settings::add_widget(s, kind, Place::Tray, opts);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn widgets_flip_in_and_out() {
        let mut s = settings::parse(None);
        s.widgets.retain(|w| w.kind != "weather");
        assert!(!has(&s)[1]);
        flip(&mut s, "weather", json!({ "units": "c" }));
        let w = s.widgets.iter().find(|w| w.kind == "weather").unwrap();
        assert_eq!((w.place, w.opts["units"].as_str()), (Place::Tray, Some("c")));
        assert!(has(&s)[1]);
        flip(&mut s, "weather", json!({}));
        assert!(!has(&s)[1] && s.widgets.iter().all(|w| w.kind != "weather"));
        // The battery is a status icon out of the tray on the bar (schema 8): shown out of
        // the box in its own bubble; hidden and shown again, the bubble is where it lives.
        assert!(has(&s)[2] && s.taken_out("power").is_some());
        flip(&mut s, "battery", json!({ "text": "beside" }));
        assert!(!has(&s)[2] && !s.tray_system["power"].show);
        flip(&mut s, "battery", json!({}));
        assert!(has(&s)[2] && s.taken_out("power").is_some());
    }
}
