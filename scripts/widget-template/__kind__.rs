//! The __kind__ widget (its options: widgets/options/__kind__.json): shows a text. The smallest
//! possible widget and the reference to copy from. Its view is ui/widgets/__kind__.slint.
use super::schema::Schema;
use super::{Widget, data, scale, text_w};
use crate::ui::WData;
use zlagdock_core::settings::{Settings, WidgetInstance};
use std::sync::LazyLock;

/// This type's options (Settings' editors check against the same file).
static OPTS: LazyLock<Schema> = LazyLock::new(|| Schema::parse(include_str!("options/__kind__.json")));

/// Called by the registry for every instance of this type (None: can't be created).
pub fn new(_inst: &WidgetInstance) -> Option<Box<dyn Widget>> {
    Some(Box::new(__Kind__ { view: data(0.0, &[], &[]) }))
}

/// Settings' previews (widgets/mod.rs `Sample`): the same widget on sample data. It only gets
/// `configure`, `view` and `pop`; a type with live data fills invented samples here and starts no
/// thread, timer or query (this one has none: its text is its option).
pub fn demo(inst: &WidgetInstance) -> Box<dyn Widget> {
    new(inst).expect("the __kind__ widget is always made")
}

struct __Kind__ {
    view: WData,
}

impl Widget for __Kind__ {
    /// Runs after `new` and on every settings change: read the options, build the view.
    fn configure(&mut self, inst: &WidgetInstance, s: &Settings) {
        // Every key of options.json, valid (a missing or wrong value gives its default).
        let o = OPTS.read(&inst.opts);
        let text = o.str("text");
        let px = (scale(s) * 0.42).round();
        // data(width the card needs, strings, numbers): the .slint reads them as d.s / d.n.
        self.view = data(text_w(text, px, 500) + 8.0, &[text], &[px]);
    }

    /// What the card shows now (asked after `configure` and whenever a method returns true).
    fn view(&self) -> WData {
        self.view.clone()
    }

    // Optional (see the trait in widgets/mod.rs; the defaults do nothing):
    //   on_event(&mut self, ev: &Event) -> bool    a backend event; true: the view changed
    //   next_wake() / on_wake()                    timed refresh (no timer runs while None);
    //                                              slow work goes to a thread + `Inbox<T>`
    //   input(&mut self, ev: WIn) -> bool          pointer on the card
    //   pop() / pop_action(id, v) / pop_input()    hover popover (None: no popover); its
    //                                              .slint calls `action("id", value)`
    //   seen(&mut self, on: bool)                  start / stop producers while docks are hidden
}
