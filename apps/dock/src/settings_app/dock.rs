//! The Bar page's own (ui/settings/dock.slint): the designs
//! (zlagdock-core's presets), each card drawn from the settings it would give, the one in use
//! picked, and an undo for the last one applied; "Show desktop" as Windows' strip at the bar's end
//! or the widget, one or the other. The rest of the page is bound to the settings by key (Cfg).
use super::cfg::Store;
use crate::ui::{DockDesign, DockOpts, SettingsUi};
use crate::widgets::schemas;
use zlagdock_core::presets::{self, Template};
use zlagdock_core::settings::{self, Place, Settings};
use serde_json::Value;
use slint::{ComponentHandle, Model, ModelRc, VecModel, Weak};
use std::cell::RefCell;
use std::rc::Rc;

#[derive(Clone)]
pub struct DockPage {
    ui: Weak<SettingsUi>,
    store: Store,
    natives: Rc<VecModel<DockDesign>>,
    own: Rc<VecModel<DockDesign>>,
    /// The design applied last and the settings before it, for Undo (kept until undone).
    before: Rc<RefCell<Option<(String, Settings)>>>,
}

impl DockPage {
    pub fn new(ui: &SettingsUi, store: &Store) -> Self {
        let p = DockPage { ui: ui.as_weak(), store: store.clone(), natives: Default::default(), own: Default::default(), before: Default::default() };
        let o = ui.global::<DockOpts>();
        o.set_natives(ModelRc::from(p.natives.clone()));
        o.set_own(ModelRc::from(p.own.clone()));
        let me = p.clone();
        o.on_apply(move |id| me.apply(&id));
        let me = p.clone();
        o.on_undo(move || me.undo());
        let me = p.clone();
        o.on_desktop(move |at| me.desktop(&at));
        p.refresh();
        p
    }

    /// Show the settings as they are now: the cards (rows changed in place, so a card under the
    /// pointer keeps its hover), where "show desktop" is, the undo.
    pub fn refresh(&self) {
        let Some(ui) = self.ui.upgrade() else { return };
        let s = self.store.current();
        let on = presets::active(&s).map(|t| t.id);
        for (native, model) in [(true, &self.natives), (false, &self.own)] {
            let cards: Vec<DockDesign> = presets::offered(native).map(|t| card(&s, t, on == Some(t.id))).collect();
            if model.row_count() != cards.len() {
                model.set_vec(cards);
                continue;
            }
            for (i, c) in cards.into_iter().enumerate() {
                if model.row_data(i).as_ref() != Some(&c) {
                    model.set_row_data(i, c);
                }
            }
        }
        let o = ui.global::<DockOpts>();
        o.set_desktop_at(desktop_at(&s).into());
        o.set_applied(self.before.borrow().as_ref().map_or("", |(id, _)| id.as_str()).into());
    }

    /// Design `id` over the settings now; what they were stays for Undo.
    fn apply(&self, id: &str) {
        let Some(tp) = presets::template(id) else { return };
        let cur = self.store.current();
        let next = presets::apply(&cur, tp);
        *self.before.borrow_mut() = Some((id.to_owned(), cur));
        self.store.replace(next);
        self.refresh();
    }

    /// Back to the settings before the last design.
    fn undo(&self) {
        let before = self.before.borrow_mut().take();
        if let Some((_, s)) = before {
            self.store.replace(s);
        }
        self.refresh();
    }

    /// "Show desktop" nowhere, as the strip at the bar's end, or as the widget (which goes
    /// anywhere a widget goes). Picking one drops the other.
    fn desktop(&self, at: &str) {
        let mut s = self.store.current();
        let had = s.widgets.iter().any(|w| w.kind == "desktop");
        s.show_desktop = at == "end";
        if at != "widget" {
            settings::remove_widgets(&mut s, "desktop");
        } else if !had {
            // In the tray row after the clock, where the strip was, to be moved from there.
            settings::add_widget(&mut s, "desktop", Place::Tray, schemas::desktop().read(&Value::Null).to_value());
        }
        self.store.replace(s);
        self.refresh();
    }
}

/// Design `tp`'s card: what its sketch draws, from the settings it gives (`on`: the design in use,
/// drawn from `s` itself, so tweaks show).
fn card(s: &Settings, tp: &Template, on: bool) -> DockDesign {
    let given;
    let v = if on {
        s
    } else {
        given = presets::apply(s, tp);
        &given
    };
    DockDesign {
        id: tp.id.into(),
        on,
        radius: v.radius,
        floating: v.floating,
        full_width: v.full_width,
        spread: v.spread,
        split_start: v.split_start,
        split_tray: v.split_tray,
        left: v.align == "left",
        far: v.tray_far(),
        magnify: v.magnify,
        expand: v.islands(),
    }
}

/// Where "show desktop" is: "widget" (placed by the user), "end" (Windows' strip) or "off".
fn desktop_at(s: &Settings) -> &'static str {
    if s.widgets.iter().any(|w| w.kind == "desktop") {
        "widget"
    } else if s.show_desktop {
        "end"
    } else {
        "off"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cards_and_the_desktop() {
        let s = settings::parse(None);
        let dock = presets::template("dock").unwrap();
        let win7 = presets::template("win7").unwrap();
        // The design in use is drawn as the settings are; another as it would make them.
        let mut mine = s.clone();
        mine.radius = 8.0;
        assert_eq!(card(&mine, dock, true).radius, 8.0);
        let c = card(&mine, win7, false);
        assert!(!c.floating && c.full_width && c.left && !c.magnify && c.radius == 0.0);
        assert_eq!(desktop_at(&s), "off");
        let mut t = s.clone();
        t.show_desktop = true;
        assert_eq!(desktop_at(&t), "end");
        settings::add_widget(&mut t, "desktop", Place::Tray, Value::Null);
        assert_eq!(desktop_at(&t), "widget");
    }
}
