//! The notifications type (options/notifications.json): not a widget of its own but the tray's
//! notifications bell (widgets/mod.rs `HOSTED`; its options are `traySystem.notifications.opts`),
//! here so it can be taken out onto the bar like the other system icons. The bell itself, in the
//! tray or taken out, is the tray's drawing (sysicons.rs `bell_icon`, the number on it: tray.rs).
//! It has no panel (widgets/mod.rs `has_panel`: its hover is its tooltip), so this widget only answers [`look`]
//! (and draws the bell for Settings' preview: [`demo`]).
use super::schema::Schema;
use super::{Widget, data};
use crate::ui::WData;
use zlagdock_core::settings::{Settings, WidgetInstance};
use zlagdock_core::shell::sysicons;
use std::sync::LazyLock;

/// This type's options (Settings reads the same file).
static OPTS: LazyLock<Schema> = LazyLock::new(|| Schema::parse(include_str!("options/notifications.json")));

/// This type's options.json (Settings' Tray page fills an icon's options in with it).
pub(crate) fn schema() -> &'static Schema {
    &OPTS
}

/// The bell's look (tray.rs draws it, in the tray and taken out).
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct BellLook {
    /// How many notifications wait, written on the bell (option `count`).
    pub count: bool,
    /// Shown with no notifications and Do not disturb off too (option `always`), as Windows 11 does.
    pub always: bool,
    /// Shown only with Do not disturb on, whatever waits (option `dndOnly`).
    pub dnd_only: bool,
}

impl Default for BellLook {
    fn default() -> Self {
        look(&serde_json::Value::Null)
    }
}

pub fn look(opts: &serde_json::Value) -> BellLook {
    let o = OPTS.read(opts);
    BellLook { count: o.flag("count"), always: o.flag("always"), dnd_only: o.flag("dndOnly") }
}

pub fn new(_inst: &WidgetInstance) -> Option<Box<dyn Widget>> {
    Some(Box::new(Bell { demo: false, card: data(0.0, &[], &[]) }))
}

/// Settings' preview (widgets/mod.rs `Sample`): the bell as the tray draws it, [`SAMPLE`] invented
/// notifications waiting. Nothing reads Windows' notifications.
pub fn demo(_inst: &WidgetInstance) -> Box<dyn Widget> {
    Box::new(Bell { demo: true, card: data(0.0, &[], &[]) })
}

/// The notifications waiting in Settings' preview.
const SAMPLE: u32 = 2;

struct Bell {
    /// Settings' preview ([`demo`]): its card the tray's bell.
    demo: bool,
    card: WData,
}

impl Widget for Bell {
    fn configure(&mut self, inst: &WidgetInstance, s: &Settings) {
        if self.demo {
            // As the tray's (`made`, `label_of`): their number in a badge on the outline, or the
            // bell filled without it.
            let count = look(&inst.opts).count;
            let (bell, text) = if count { (sysicons::Bell::Empty, SAMPLE.to_string()) } else { (sysicons::Bell::Full, String::new()) };
            self.card = crate::tray::sample_card(s, "notifications", sysicons::bell_icon(bell), (text, count, (0.0, 0.0)));
        }
    }

    /// No card of its own: the tray draws the bell (Settings' preview: its picture, [`demo`]).
    fn view(&self) -> WData {
        self.card.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults() {
        // As Windows 11 shows it out of the box: always there, with the number of notifications.
        assert_eq!(BellLook::default(), BellLook { count: true, always: true, dnd_only: false });
        assert!(!look(&serde_json::json!({ "always": false })).always);
    }
}
