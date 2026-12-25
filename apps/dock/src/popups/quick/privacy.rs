//! Privacy in the quick editor (ui/quick/privacy.slint): its options into `PrivacyData`, its Widget
//! and Panel tabs. Everything goes through the editor's generic setters, checked against its
//! options.json (widgets/privacy.rs).
use super::Port;
use crate::ui::{PrivacyData, QuickSheet};
use crate::widgets::schema::Opts;
use serde_json::Value;
use std::any::Any;

pub(super) const PORT: Port = Port {
    kind: "privacy",
    schema: crate::widgets::schemas::privacy,
    migrate: super::as_is,
    state: super::stateless,
    fill,
    act: super::no_act,
    tick: super::idle,
    pop_empty,
    pop_opts: true,
};

fn fill(ui: &QuickSheet, o: &Opts, raw: &Value, _es: bool, _st: &mut dyn Any) {
    let h = o.obj("hover");
    ui.set_privacy(PrivacyData {
        mic: o.flag("mic"),
        camera: o.flag("camera"),
        always: o.flag("always"),
        pop_click: raw.get("popClick").and_then(Value::as_bool) == Some(true),
        h_mic: h.flag("mic"),
        h_camera: h.flag("camera"),
        link: h.flag("link"),
    });
}

/// No part of the panel shows: a section of what isn't watched doesn't, and nothing watched shows
/// no panel at all (widgets/privacy.rs `pop`).
fn pop_empty(o: &Opts) -> bool {
    let h = o.obj("hover");
    let (mic, camera) = (o.flag("mic"), o.flag("camera"));
    !(mic && h.flag("mic")) && !(camera && h.flag("camera")) && !((mic || camera) && h.flag("link"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn empty_panel() {
        let schema = crate::widgets::schemas::privacy();
        assert!(!pop_empty(&schema.read(&json!({}))));
        assert!(!pop_empty(&schema.read(&json!({ "hover": { "mic": false, "camera": false } }))));
        assert!(pop_empty(&schema.read(&json!({ "hover": { "mic": false, "camera": false, "link": false } }))));
        // The camera's part on, but the camera not watched; nothing watched at all.
        assert!(pop_empty(&schema.read(&json!({ "camera": false, "hover": { "mic": false, "link": false } }))));
        assert!(pop_empty(&schema.read(&json!({ "mic": false, "camera": false }))));
    }
}
