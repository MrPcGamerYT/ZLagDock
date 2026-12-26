//! The "show desktop" widget (options/desktop.json): Windows' "show desktop" button wherever
//! the user puts it (in the bar, its own bubble, the tray, grouped with other widgets). A click
//! shows the desktop and a second one brings the windows back (`apps::toggle_desktop`, Win+D).
//! Its look: the slim pill the bar's own strip draws on a floating bar, or a desktop icon. The
//! strip at the bar's end (`showDesktop`, bar/dock.rs) stays for Windows' own place. Its view is
//! ui/widgets/desktop.slint.
use super::schema::Schema;
use super::{WIn, Widget, data};
use crate::platform::Button;
use crate::ui::WData;
use zlagdock_core::settings::{Settings, WidgetInstance};
use std::sync::LazyLock;

/// This type's options (Settings reads the same file).
static OPTS: LazyLock<Schema> = LazyLock::new(|| Schema::parse(include_str!("options/desktop.json")));

/// This type's options.json (the quick editor checks its edits against it).
pub(crate) fn schema() -> &'static Schema {
    &OPTS
}

/// The pill's room: 6 px wide, 2 px either side (the card adds its own padding).
const PILL_W: f32 = 10.0;

pub fn new(_inst: &WidgetInstance) -> Option<Box<dyn Widget>> {
    Some(Box::new(Desktop { view: data(0.0, &[], &[]) }))
}

/// Settings' preview: the same button (it has no state; only a click does anything).
pub fn demo(_inst: &WidgetInstance) -> Box<dyn Widget> {
    Box::new(Desktop { view: data(0.0, &[], &[]) })
}

struct Desktop {
    view: WData,
}

/// (width, [look: 0 pill / 1 icon, icon px]).
fn layout(icon: bool, scale: f32) -> (f32, [f32; 2]) {
    let px = super::glyph_px(scale);
    (if icon { px + 4.0 } else { PILL_W }, [icon as u8 as f32, px])
}

impl Widget for Desktop {
    fn configure(&mut self, inst: &WidgetInstance, s: &Settings) {
        let (w, n) = layout(OPTS.read(&inst.opts).pick("look") == 1, super::scale(s));
        self.view = data(w, &[], &n);
    }

    fn view(&self) -> WData {
        self.view.clone()
    }

    fn input(&mut self, ev: WIn) -> bool {
        if let WIn::Up(Button::Left, ..) = ev {
            zlagdock_core::shell::apps::toggle_desktop();
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes() {
        assert_eq!(layout(false, 36.0), (PILL_W, [0.0, 18.0]));
        assert_eq!(layout(true, 36.0), (22.0, [1.0, 18.0]));
    }
}
