//! The display widget in the quick editor (ui/quick/display.slint): its options into
//! `DisplayData`. Everything goes through the editor's generic setters, checked against its
//! options.json (widgets/display.rs).
use super::Port;
use crate::ui::{DisplayData, QuickSheet};
use crate::widgets::schema::Opts;
use serde_json::Value;
use std::any::Any;

pub(super) const PORT: Port = Port {
    kind: "display",
    schema: crate::widgets::schemas::display,
    migrate: super::as_is,
    state: super::stateless,
    fill,
    act: super::no_act,
    tick: super::idle,
    pop_empty: super::never,
    pop_opts: true,
};

fn fill(ui: &QuickSheet, o: &Opts, raw: &Value, _es: bool, _st: &mut dyn Any) {
    let h = o.obj("hover");
    ui.set_display(DisplayData {
        show_value: o.flag("showValue"),
        highlight: o.flag("highlight"),
        click: o.pick("click") as i32,
        pop_click: raw.get("popClick").and_then(Value::as_bool) == Some(true),
        wheel: o.flag("wheel"),
        wheel_all: o.flag("wheelAll"),
        wheel_step: o.num("wheelStep"),
        contrast: h.flag("contrast"),
        input: h.flag("input"),
        refresh: h.flag("refresh"),
        hdr: h.flag("hdr"),
        pop_wheel: h.flag("wheel"),
        volume: h.flag("volume"),
        preset: h.flag("preset"),
        power: h.flag("power"),
    });
}
