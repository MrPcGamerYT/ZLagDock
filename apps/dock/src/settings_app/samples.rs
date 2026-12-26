//! The widgets as Settings previews them (ui/settings/stage.slint's cards and panels): the bar's
//! own drawings on sample data ([`Sample`]), one per widget and size, kept while it's shown so a
//! change of its options only configures it again. The Widgets page's rows, gallery, detail and
//! editor, and the Tray page's icon editor, each keep their own.
use crate::ui::WData;
use crate::widgets::{POP_PAD, Sample};
use zlagdock_core::settings::{self, Settings, WidgetInstance};
use std::cell::RefCell;
use std::collections::HashMap;

/// A widget's preview: its card, and its panel (None: it has none to show) with the panel's size,
/// padding included (logical px).
#[derive(Default)]
pub struct Shown {
    pub card: WData,
    pub panel: Option<(WData, f32, f32)>,
}

#[derive(Default)]
pub struct Samples {
    /// By key (a widget's id; "type:<kind>" for a type not added yet) and size: the preview, and
    /// whether it was shown since the last [`Samples::prune`].
    kept: RefCell<HashMap<(String, u32), (Sample, bool)>>,
}

impl Samples {
    /// Widget `inst` previewed for icons of `icon` px, kept under `key` (None: a type this Z LAG Dock
    /// doesn't know).
    pub fn show(&self, key: &str, inst: &WidgetInstance, s: &Settings, icon: f32) -> Option<Shown> {
        let mut kept = self.kept.borrow_mut();
        let k = (key.to_owned(), icon.to_bits());
        if let Some(e) = kept.get_mut(&k) {
            e.0.configure(inst, s);
            e.1 = true;
        } else {
            let made = Sample::new(inst, s, icon)?;
            kept.insert(k.clone(), (made, true));
        }
        let at = kept.get(&k)?;
        let panel = at.0.panel().map(|p| (p.d, p.w + 2.0 * POP_PAD.0, p.h + 2.0 * POP_PAD.1));
        Some(Shown { card: at.0.card(), panel })
    }

    /// Drop the previews not shown since the last call.
    pub fn prune(&self) {
        self.kept.borrow_mut().retain(|_, e| std::mem::take(&mut e.1));
    }
}

/// Widget `w` as the bar shows it: a tray icon taken out with the icon's options (the bar draws
/// the icon), none while the icon is hidden.
pub fn as_shown(s: &Settings, w: &WidgetInstance) -> Option<WidgetInstance> {
    match settings::icon_of(&w.kind) {
        Some(icon) => {
            let c = s.tray_system.get(icon).cloned().unwrap_or_default();
            c.show.then(|| WidgetInstance { opts: c.opts, ..w.clone() })
        }
        None => Some(w.clone()),
    }
}

/// Tray icon `name`'s widget (its type's, with the icon's options), if it has a type.
pub fn tray_icon(s: &Settings, name: &str) -> Option<WidgetInstance> {
    let kind = settings::kind_of(name)?;
    let c = s.tray_system.get(name).cloned().unwrap_or_default();
    Some(WidgetInstance { id: format!("tray:{name}"), kind: kind.into(), place: settings::Place::Tray, group: None, opts: c.opts })
}
