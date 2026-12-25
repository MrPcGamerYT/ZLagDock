//! The peripheral battery in the quick editor (ui/quick/peripherals.slint): its options into
//! `PeripheralsData`. Everything goes through the editor's generic setters, checked against its
//! options.json (widgets/peripherals.rs).
//!
//! `modeSwitch` only means something with one of its headsets plugged in: they are looked for once per
//! editor, on a worker thread, and its row names them.
use super::Port;
use crate::ui::{PeripheralsData, QuickSheet};
use crate::widgets::Inbox;
use crate::widgets::schema::Opts;
use zlagdock_core::sources::receiver;
use serde_json::Value;
use std::any::Any;
use std::time::Instant;

pub(super) const PORT: Port = Port {
    kind: "peripherals",
    schema: crate::widgets::schemas::peripherals,
    migrate: super::as_is,
    state,
    fill,
    act: super::no_act,
    tick,
    pop_empty,
    pop_opts: true,
};

/// What the page keeps while its editor is open.
struct State {
    asked: bool,
    inbox: Inbox<Vec<String>>,
    /// The names of the headsets plugged in that need `modeSwitch`.
    headsets: String,
}

fn state() -> Box<dyn Any> {
    Box::new(State { asked: false, inbox: Inbox::new(), headsets: String::new() })
}

fn fill(ui: &QuickSheet, o: &Opts, _raw: &Value, _es: bool, st: &mut dyn Any) {
    let h = o.obj("hover");
    let headsets = st.downcast_ref::<State>().map(|s| s.headsets.as_str()).unwrap_or_default();
    ui.set_peripherals(PeripheralsData {
        show_value: o.flag("showValue"),
        only_low: o.flag("onlyLow"),
        mode_switch: o.flag("modeSwitch"),
        headsets: headsets.into(),
        devices: h.flag("devices"),
        link: h.flag("link"),
    });
}

/// Look once for the headsets; show their row when they come.
fn tick(st: &mut dyn Any, _now: Instant) -> (bool, Option<Instant>) {
    let Some(st) = st.downcast_mut::<State>() else { return (false, None) };
    if !st.asked {
        st.asked = true;
        let inbox = st.inbox.clone();
        std::thread::spawn(move || inbox.put(receiver::switched()));
    }
    let Some(names) = st.inbox.take() else { return (false, None) };
    st.headsets = names.join(", ");
    (!st.headsets.is_empty(), None)
}

/// Both parts off: no panel.
fn pop_empty(o: &Opts) -> bool {
    let h = o.obj("hover");
    !h.flag("devices") && !h.flag("link")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// The headsets found name the row; none, nothing to show again.
    #[test]
    fn headsets() {
        let mut st = state();
        let mut found = |names: &[&str]| {
            let s = st.downcast_mut::<State>().unwrap();
            s.asked = true; // not looked for in a test
            s.inbox.put(names.iter().map(|n| n.to_string()).collect());
            let shown = tick(st.as_mut(), Instant::now()).0;
            (shown, st.downcast_ref::<State>().unwrap().headsets.clone())
        };
        assert_eq!(found(&[]), (false, String::new()));
        assert_eq!(found(&["ACME One", "ACME Two"]), (true, "ACME One, ACME Two".into()));
    }

    #[test]
    fn empty_panel() {
        let schema = crate::widgets::schemas::peripherals();
        assert!(!pop_empty(&schema.read(&json!({}))));
        assert!(!pop_empty(&schema.read(&json!({ "hover": { "devices": false } }))));
        assert!(pop_empty(&schema.read(&json!({ "hover": { "devices": false, "link": false } }))));
    }
}
