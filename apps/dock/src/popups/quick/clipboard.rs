//! The clipboard in the quick editor (ui/quick/clipboard.slint): its options into `ClipboardData`.
//! The Widget tab only says what the card is (an icon); the Panel tab has the panel's parts, what a
//! click on an item does and the history's options. Everything goes through the editor's generic
//! setters, checked against its options.json (widgets/clipboard.rs).
use super::Port;
use crate::ui::{ClipboardData, QuickSheet};
use crate::widgets::schema::Opts;
use serde_json::Value;
use std::any::Any;

pub(super) const PORT: Port = Port {
    kind: "clipboard",
    schema: crate::widgets::schemas::clipboard,
    migrate: super::as_is,
    state: super::stateless,
    fill,
    act: super::no_act,
    tick: super::idle,
    pop_empty,
    pop_opts: true,
};

fn fill(ui: &QuickSheet, o: &Opts, _raw: &Value, _es: bool, _st: &mut dyn Any) {
    let h = o.obj("hover");
    ui.set_clipboard(ClipboardData {
        keep: o.num("keep"),
        remember: o.flag("remember"),
        item_click: o.pick("itemClick") as i32,
        clear: h.flag("clear"),
        items: h.flag("items"),
        rows: h.num("itemRows"),
        link: h.flag("link"),
    });
}

/// Every part off: no panel. The title and "Clear all" only show with the items.
fn pop_empty(o: &Opts) -> bool {
    let h = o.obj("hover");
    !h.flag("items") && !h.flag("link")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn empty_panel() {
        let schema = crate::widgets::schemas::clipboard();
        assert!(!pop_empty(&schema.read(&json!({}))));
        assert!(!pop_empty(&schema.read(&json!({ "hover": { "clear": false, "link": false } }))));
        assert!(pop_empty(&schema.read(&json!({ "hover": { "clear": false, "items": false, "link": false } }))));
        // The title alone isn't shown without the items.
        assert!(pop_empty(&schema.read(&json!({ "hover": { "items": false, "link": false } }))));
    }
}
