//! The command widget in the quick editor (ui/quick/command.slint): its options into `CommandData`,
//! its Widget and Panel tabs. The command, its shell and "Allow" are its own actions: they keep the
//! command's confirmation on this PC (`trust`, widgets/command.rs). A command typed here is
//! confirmed as it's typed, unless it was waiting for "Allow" (one that came from a file stays so
//! while it's edited); the rest goes through the editor's generic setters, checked against its
//! options.json.
use super::Port;
use crate::ui::{CommandData, QuickSheet};
use crate::widgets::command::{INTERVALS, TIMEOUTS, confirm, preset, trusted};
use crate::widgets::schema::Opts;
use serde_json::Value;
use std::any::Any;

pub(super) const PORT: Port = Port {
    kind: "command",
    schema: crate::widgets::schemas::command,
    migrate: super::as_is,
    state: super::stateless,
    fill,
    act,
    tick: super::idle,
    pop_empty,
    pop_opts: true,
};

fn fill(ui: &QuickSheet, o: &Opts, raw: &Value, _es: bool, _st: &mut dyn Any) {
    let h = o.obj("hover");
    let command = o.str("command");
    ui.set_command(CommandData {
        command: command.into(),
        trusted: trusted(o.str("shell"), command, o.str("trust")),
        shell: o.pick("shell") as i32,
        interval: preset(o.num64("interval"), &INTERVALS) as i32,
        timeout: preset(o.num64("timeout"), &TIMEOUTS) as i32,
        icon: o.flag("icon"),
        max_chars: o.num("maxChars"),
        click: o.pick("click") as i32,
        open: o.str("open").into(),
        pop_click: raw.get("popClick").and_then(Value::as_bool) == Some(true),
        output: h.flag("output"),
        status: h.flag("status"),
        run: h.flag("run"),
    });
}

/// "command" (its text typed), "shell" (index `i`), "allow".
fn act(opts: &mut Value, o: &Opts, name: &str, i: i32, _v: i32, text: &str, _st: &mut dyn Any) -> Option<bool> {
    let schema = crate::widgets::schemas::command();
    let (shell, command) = (o.str("shell"), o.str("command"));
    // Confirmed (or empty) before this edit: still confirmed after it.
    let was = trusted(shell, command, o.str("trust"));
    let (shell, command, now) = match name {
        "command" => {
            let c = schema.fit("command", &Value::from(text))?;
            let c = c.as_str().unwrap_or("").to_owned();
            super::set_path(opts, "command", Value::from(c.as_str()));
            (shell.to_owned(), c, false)
        }
        "shell" => {
            let s = schema.choice("shell", usize::try_from(i).ok()?)?;
            super::set_path(opts, "shell", Value::from(s));
            (s.to_owned(), command.to_owned(), true)
        }
        "allow" => {
            super::set_path(opts, "trust", Value::from(confirm(shell, command)?));
            return Some(true);
        }
        _ => return None,
    };
    if was {
        super::set_path(opts, "trust", Value::from(confirm(&shell, &command).unwrap_or_default()));
    }
    Some(now)
}

/// Every part off: no panel.
fn pop_empty(o: &Opts) -> bool {
    let h = o.obj("hover");
    !h.flag("output") && !h.flag("status") && !h.flag("run")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn empty_panel() {
        let schema = crate::widgets::schemas::command();
        assert!(!pop_empty(&schema.read(&json!({}))));
        assert!(!pop_empty(&schema.read(&json!({ "hover": { "output": false, "status": false } }))));
        assert!(pop_empty(&schema.read(&json!({ "hover": { "output": false, "status": false, "run": false } }))));
    }

    #[test]
    fn a_command_from_a_file_stays_unconfirmed_while_edited() {
        let schema = crate::widgets::schemas::command();
        // A forged confirmation: typing after it, or another shell, doesn't confirm it.
        let mut opts = json!({ "command": "echo hi", "trust": "0123456789abcdef" });
        let o = schema.read(&opts);
        assert_eq!(act(&mut opts, &o, "command", 0, 0, "echo hi!", &mut ()), Some(false));
        assert_eq!(opts["command"], "echo hi!");
        assert_eq!(opts["trust"], "0123456789abcdef");
        let o = schema.read(&opts);
        assert_eq!(act(&mut opts, &o, "shell", 2, 0, "", &mut ()), Some(true));
        assert_eq!((opts["shell"].as_str(), opts["trust"].as_str()), (Some("powershell"), Some("0123456789abcdef")));
        // Not one of its values: nothing.
        let o = schema.read(&opts);
        assert_eq!(act(&mut opts, &o, "shell", 7, 0, "", &mut ()), None);
        assert_eq!(act(&mut opts, &o, "nope", 0, 0, "", &mut ()), None);
    }
}
