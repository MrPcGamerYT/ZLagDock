//! The keyboard type (options/keyboard.json): not a widget of its own but the tray's input
//! language indicator ("ESP", widgets/mod.rs `HOSTED`; its options are `traySystem.keyboard.opts`).
//! The icon itself, in the tray or taken out onto the bar, is the tray's drawing (tray.rs, with
//! [`label`]: the user's own text for a layout, or Windows' code with the keyboard's tag under it
//! when a language has several). This draws its panel, Windows 11's input flyout: the installed
//! layouts, the one in front picked, a click on another switches to it; and a link to Windows'
//! Language & region settings. Its view is ui/widgets/keyboard.slint (`KeyboardPop`).
//! Nothing is read until the panel opens (core's list is cached; the layout in front is one call);
//! Windows' HSHELL_LANGUAGE (`Event::Tray`) redraws the open panel when the layout changes.
use super::cols::{Room, foot, high, wide};
use super::schema::Schema;
use super::{PopView, Widget, data};
use crate::lang::is_es;
use crate::ui::WData;
use zlagdock_core::bus::Event;
use zlagdock_core::settings::{Settings, WidgetInstance};
use zlagdock_core::shell::sysicons;
use zlagdock_core::sources::keyboard::{self, Layout};
use std::sync::LazyLock;
use std::time::{Duration, Instant};

/// This type's options (Settings reads the same file).
static OPTS: LazyLock<Schema> = LazyLock::new(|| Schema::parse(include_str!("options/keyboard.json")));

/// This type's options.json (Settings' Tray page fills an icon's options in with it).
pub(crate) fn schema() -> &'static Schema {
    &OPTS
}

/// Windows' Language & region settings (its flyout's "More keyboard settings").
pub const SETTINGS: &str = "ms-settings:regionlanguage";

/// Panel layout, logical px: a row with its keyboard under the language, one without.
const POP_W: f32 = 272.0;
const ROW_H: f32 = 48.0;
const ROW_H1: f32 = 34.0;
const ROW_GAP: f32 = 2.0;
const GAP: f32 = 10.0;
/// How long a layout picked in the panel shows picked before Windows confirms it.
const PICKED: Duration = Duration::from_millis(1500);

pub fn new(_inst: &WidgetInstance) -> Option<Box<dyn Widget>> {
    Some(Box::new(KbdW { o: Hover::default(), labels: serde_json::Map::new(), es: false, picked: None, seen: String::new(), demo: false, card: data(0.0, &[], &[]) }))
}

/// Settings' preview (widgets/mod.rs `Sample`): the panel on [`sample`]'s layouts, the first in
/// front, and the indicator as the tray draws it. Nothing reads or switches the PC's layouts.
pub fn demo(_inst: &WidgetInstance) -> Box<dyn Widget> {
    Box::new(KbdW { o: Hover::default(), labels: serde_json::Map::new(), es: false, picked: None, seen: String::new(), demo: true, card: data(0.0, &[], &[]) })
}

/// Invented layouts: Spanish and English (US), named in the settings' language (their ids are
/// Windows' HKLs for them, so the user's own texts for those apply).
fn sample(es: bool) -> Vec<Layout> {
    let l = |id: &str, code: &str, name: &str, board: &str| Layout { id: id.into(), code: code.into(), tag: String::new(), name: name.into(), keyboard: board.into() };
    if es {
        vec![l("c0a0c0a", "ES", "Español (España)", "Español"), l("4090409", "EN", "Inglés (Estados Unidos)", "EE. UU.")]
    } else {
        vec![l("c0a0c0a", "ES", "Spanish (Spain)", "Spanish"), l("4090409", "EN", "English (United States)", "US")]
    }
}

/// The panel's parts (options' `hover`).
#[derive(Clone, Copy, Default)]
struct Hover {
    /// Each layout's keyboard under its language.
    keyboard: bool,
    link: bool,
}

fn parse(opts: &serde_json::Value) -> Hover {
    let h = OPTS.read(opts).obj("hover");
    Hover { keyboard: h.flag("keyboard"), link: h.flag("link") }
}

/// The user's own texts by layout (options' `labels`: { "<Layout::id>": "text" }).
pub fn labels(opts: &serde_json::Value) -> serde_json::Map<String, serde_json::Value> {
    opts.get("labels").and_then(serde_json::Value::as_object).cloned().unwrap_or_default()
}

/// What the icon reads for layout `l`: (first line, second line). The user's text for it, alone;
/// else Windows' code, with the keyboard's tag under it when another layout has the same language.
pub fn label(l: &Layout, labels: &serde_json::Map<String, serde_json::Value>) -> (String, String) {
    match labels.get(&l.id).and_then(serde_json::Value::as_str).map(str::trim).filter(|t| !t.is_empty()) {
        Some(t) => (t.to_string(), String::new()),
        None => (l.code.clone(), l.tag.clone()),
    }
}

/// The tooltip: its language, its keyboard, and what a click does when it changes the layout.
pub fn tip(l: &Layout, next_on_click: bool, es: bool) -> String {
    let mut t = l.name.clone();
    if !l.keyboard.is_empty() {
        t.push('\n');
        t.push_str(&if es { format!("Teclado: {}", l.keyboard) } else { format!("Keyboard: {}", l.keyboard) });
    }
    if next_on_click {
        t.push('\n');
        t.push_str(if es { "Clic para cambiar de distribución" } else { crate::lang::en("Click to switch layout") });
    }
    t
}

struct KbdW {
    o: Hover,
    labels: serde_json::Map<String, serde_json::Value>,
    es: bool,
    /// A layout picked in the panel, and when (shown picked until Windows says so, or `PICKED`).
    picked: Option<(String, Instant)>,
    /// The layouts and the one in front last drawn (`on_event` redraws when they change).
    seen: String,
    /// Settings' preview ([`demo`]): on [`sample`], its card the tray's indicator.
    demo: bool,
    card: WData,
}

impl KbdW {
    /// The layouts and the id of the one in front (or just picked).
    fn read(&self) -> (Vec<Layout>, String) {
        if self.demo {
            let all = sample(self.es);
            let front = all[0].id.clone();
            return (all, front);
        }
        let all = keyboard::list();
        let front = keyboard::now().map(|l| l.id).unwrap_or_default();
        let cur = self.picked.as_ref().filter(|(_, t)| t.elapsed() < PICKED).map_or(front, |(id, _)| id.clone());
        (all, cur)
    }

    fn sig(&self) -> String {
        let (all, cur) = self.read();
        all.iter().map(|l| l.id.as_str()).chain([cur.as_str()]).collect::<Vec<_>>().join(",")
    }
}

impl Widget for KbdW {
    fn configure(&mut self, inst: &WidgetInstance, s: &Settings) {
        self.o = parse(&inst.opts);
        self.labels = labels(&inst.opts);
        self.es = is_es(&s.lang);
        if self.demo {
            // As the tray's (`made`): the front layout's text, GDI's lettering.
            let (top, bottom) = label(&sample(self.es)[0], &self.labels);
            self.card = crate::tray::sample_card(s, "keyboard", sysicons::text_icon(&top, &bottom), (String::new(), false, (0.0, 0.0)));
        }
    }

    /// No card of its own: the tray draws the icon (Settings' preview: its picture, [`demo`]).
    fn view(&self) -> WData {
        self.card.clone()
    }

    /// Windows says the layout changed (HSHELL_LANGUAGE) or the tray's icons did: redraw the open
    /// panel only if what it shows changed.
    fn on_event(&mut self, ev: &Event) -> bool {
        if !matches!(ev, Event::Tray) {
            return false;
        }
        if self.picked.as_ref().is_some_and(|(id, _)| keyboard::now().is_some_and(|l| l.id == *id)) {
            self.picked = None; // Windows has it now
        }
        let sig = self.sig();
        if sig == self.seen {
            return false;
        }
        self.seen = sig;
        true
    }

    fn pop(&self, _room: &Room) -> Option<PopView> {
        let (all, cur) = self.read();
        if all.len() < 2 {
            return None; // one layout: no indicator, no panel
        }
        let row_h = if self.o.keyboard { ROW_H } else { ROW_H1 };
        let rows_h = all.len() as f32 * (row_h + ROW_GAP) - ROW_GAP;
        let link_y = foot(if self.o.link { rows_h + GAP } else { -1.0 });
        let h = if self.o.link { link_y + super::FOOT_H } else { rows_h };
        let link = if self.es { "Más opciones de teclado" } else { crate::lang::en("More keyboard settings") };
        let at = all.iter().position(|l| l.id == cur).map_or(-1.0, |i| i as f32);
        let mut s: Vec<String> = vec![link.into()];
        for l in &all {
            let (big, small) = label(l, &self.labels);
            s.extend([big, small, l.name.clone(), l.keyboard.clone()]);
        }
        let n = [all.len() as f32, row_h, link_y, at, f32::from(u8::from(self.o.keyboard))];
        let refs: Vec<&str> = s.iter().map(String::as_str).collect();
        Some(PopView { d: data(wide(POP_W), &refs, &n), w: wide(POP_W), h: high(h) })
    }

    fn pop_action(&mut self, id: &str, v: f32) -> bool {
        match id {
            "pick" => {
                let all = keyboard::list();
                let Some(l) = all.get(v as usize) else { return false };
                keyboard::select(&l.id);
                self.picked = Some((l.id.clone(), Instant::now()));
                true
            }
            "settings" => {
                zlagdock_core::shell::apps::launch(SETTINGS.into());
                false
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lay(id: &str, code: &str, tag: &str) -> Layout {
        Layout { id: id.into(), code: code.into(), tag: tag.into(), name: "Español (España)".into(), keyboard: "Español".into() }
    }

    #[test]
    fn icon_text() {
        let mut own = serde_json::Map::new();
        own.insert("f0010c0a".into(), serde_json::Value::from(" INT "));
        own.insert("c0a0c0a".into(), serde_json::Value::from("  "));
        // The user's text, alone; blank: Windows' code and its tag.
        assert_eq!(label(&lay("f0010c0a", "ESP", "INTL"), &own), ("INT".into(), String::new()));
        assert_eq!(label(&lay("c0a0c0a", "ESP", "ES"), &own), ("ESP".into(), "ES".into()));
        assert_eq!(label(&lay("4090409", "ENG", ""), &own), ("ENG".into(), String::new()));
    }

    #[test]
    fn tooltip() {
        assert_eq!(tip(&lay("a", "ESP", ""), true, true), "Español (España)\nTeclado: Español\nClic para cambiar de distribución");
        assert_eq!(tip(&lay("a", "ESP", ""), false, false), "Español (España)\nKeyboard: Español");
    }

    #[test]
    fn schema_defaults() {
        let h = parse(&serde_json::Value::Null);
        assert!(h.keyboard && h.link);
    }
}
