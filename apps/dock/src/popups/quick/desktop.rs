//! "Show desktop" in the quick editor (ui/quick/desktop.slint): its look. It has no panel (`pop_opts` false).
use super::Port;
use crate::ui::QuickSheet;
use crate::widgets::schema::Opts;
use serde_json::Value;
use std::any::Any;

pub(super) const PORT: Port = Port {
    kind: "desktop",
    schema: crate::widgets::schemas::desktop,
    migrate: super::as_is,
    state: super::stateless,
    fill,
    act: super::no_act,
    tick: super::idle,
    pop_empty: super::never,
    pop_opts: false,
};

fn fill(ui: &QuickSheet, o: &Opts, _raw: &Value, _es: bool, _st: &mut dyn Any) {
    ui.set_desktop_look(o.pick("look") as i32);
}
