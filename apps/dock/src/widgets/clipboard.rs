//! The clipboard widget (options/clipboard.json): a history of what's been copied, like Maccy or
//! KDE's Klipper (Windows' own Win+V has no plain-text paste and lives in a corner of its own).
//! The card is the clipboard icon. Its panel lists the latest items, pinned ones first (a text's
//! first two lines, files by name), in columns of `itemRows` (widgets/cols.rs `Grid`), at most
//! [`MAX_COLS`] of them: what doesn't fit (the oldest unpinned items, as many pins push them out)
//! isn't listed, so the panel never runs off the screen; a click pastes the item into the window
//! the user was typing in (`itemClick`: "copy" only puts it on the clipboard), and on the pointer
//! each row shows its buttons: paste as plain text (formatted text only), pin / unpin, delete.
//! Above them the title and "Clear all" (the pinned items stay; only with the items), under them
//! the link to Windows' clipboard settings. Every part can be hidden (`hover`).
//!
//! The history is zlagdock_core::sources::clipboard's: one listener for every instance, which wakes
//! this one through an `Inbox` when something is copied (no polling). This only reads it, asks
//! for the changes and draws.
//!
//! Pasting works because Z LAG Dock's panels never take the focus (platform `Layered`: NOACTIVATE):
//! the window in front is still the one the user was in, and the listener's Ctrl+V goes there.
//! After a paste the panel closes, as Win+V does, until the pointer comes back onto the card. A
//! search box isn't possible for the same reason: a hover panel never gets the keyboard.
//! Its view is ui/widgets/clipboard.slint.
use super::cols::{Room, foot, high, wide};
use super::schema::Schema;
use super::{Inbox, PopView, WIn, Widget, data, text_w};
use crate::lang::{is_es, tr};
use crate::ui::WData;
use zlagdock_core::settings::{Settings, WidgetInstance};
use zlagdock_core::sources::clipboard::{self as cb, Item, Want, What};
use serde_json::Value;
use std::path::Path;
use std::sync::{Arc, LazyLock};
use std::time::Instant;

/// This type's options (Settings' editors check against the same file).
static OPTS: LazyLock<Schema> = LazyLock::new(|| Schema::parse(include_str!("options/clipboard.json")));

/// This type's icon (SVG path commands, 24×24): its menu, Settings' gallery, the editors and its
/// card.
pub const ICON: &str = "M9 3.5h6v3H9z M9 5H6.5A1.5 1.5 0 0 0 5 6.5v13A1.5 1.5 0 0 0 6.5 21h11a1.5 1.5 0 0 0 1.5-1.5v-13A1.5 1.5 0 0 0 17.5 5H15 M8.5 11h7M8.5 14.5h5";

/// This type's options.json (the quick editor checks its edits against it).
pub(crate) fn schema() -> &'static Schema {
    &OPTS
}

/// Windows' clipboard settings (Settings > System > Clipboard).
const SETTINGS: &str = "ms-settings:clipboard";

/// Panel layout, logical px: a column of items, the title row, an item's row (two 12 px lines),
/// the space between sections.
const COL_W: f32 = 280.0;
const HEAD_H: f32 = 32.0;
const ROW_H: f32 = 44.0;
const GAP: f32 = 10.0;
/// What the open panel keeps (cols.rs `Room`): the items' columns.
const K_ROWS: usize = 0;
/// The most columns of items: `itemRows` × this many are listed.
const MAX_COLS: usize = 3;

/// Options (options/clipboard.json): the history's at the top level, the panel's parts in `hover`.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Opts {
    keep: usize,
    remember: bool,
    /// A click on an item pastes it (else it only copies it).
    paste: bool,
    /// The title and "Clear all" (only with the items).
    clear: bool,
    items: bool,
    rows: usize,
    link: bool,
    /// Its panel can show (the shell's `pop`, outside the schema: the registry reads it too).
    shown: bool,
}

fn parse(opts: &Value) -> Opts {
    let o = OPTS.read(opts);
    let h = o.obj("hover");
    Opts {
        keep: o.num("keep") as usize,
        remember: o.flag("remember"),
        paste: o.pick("itemClick") == 0,
        clear: h.flag("clear") && h.flag("items"),
        items: h.flag("items"),
        rows: h.num("itemRows") as usize,
        link: h.flag("link"),
        shown: opts.get("pop").and_then(Value::as_bool) != Some(false),
    }
}

/// What this instance wants of the history: nothing new is taken in while its list can't be seen.
fn want(o: &Opts) -> Want {
    Want { keep: o.keep, remember: o.remember, on: o.shown && o.items }
}

pub fn new(inst: &WidgetInstance) -> Option<Box<dyn Widget>> {
    let o = parse(&inst.opts);
    let inbox: Inbox<()> = Inbox::new();
    let i = inbox.clone();
    let token = cb::subscribe(want(&o), Arc::new(move || i.put(())));
    let mut w = ClipW::make(inbox, Some(token));
    w.o = o;
    w.items = cb::items();
    Some(Box::new(w))
}

/// Settings' preview: invented items (`sample`), in the UI's language. No listener, no clipboard
/// read, nothing written: only `configure`, `view` and `pop` run.
pub fn demo(_inst: &WidgetInstance) -> Box<dyn Widget> {
    let mut w = ClipW::make(Inbox::new(), None);
    w.demo = true;
    Box::new(w)
}

/// Settings' preview's items: one pinned, formatted text, a file, a link.
fn sample(es: bool) -> Vec<Item> {
    let t = tr(es);
    let text = |id: u64, s: &str, pinned: bool, rich: bool| Item { id, pinned, rich, what: What::Text(cb::preview(s)) };
    vec![
        text(1, t("Hello world", "Hola mundo"), true, false),
        text(2, t("Order ACME-2048 is ready to ship. The invoice goes with it.", "El pedido ACME-2048 está listo para enviar. La factura va con él."), false, true),
        Item { id: 3, pinned: false, rich: false, what: What::Files { first: r"C:\Users\Demo\Documents\ACME.xlsx".into(), more: 0 } },
        text(4, "https://example.com/acme", false, false),
        text(5, t("The quarterly report is in the shared folder, next to last year's.", "El informe trimestral está en la carpeta compartida, junto al del año pasado."), false, false),
    ]
}

struct ClipW {
    o: Opts,
    es: bool,
    /// The history as the panel lists it.
    items: Vec<Item>,
    /// The listener says the history changed.
    inbox: Inbox<()>,
    /// Its subscription (None: Settings' preview).
    token: Option<u64>,
    view: WData,
    /// An item was pasted: no panel until the pointer comes back onto the card.
    shut: bool,
    /// Its panel floats on the desktop (never shut then).
    floating: bool,
    demo: bool,
}

impl ClipW {
    fn make(inbox: Inbox<()>, token: Option<u64>) -> ClipW {
        ClipW {
            o: parse(&Value::Null),
            es: false,
            items: Vec::new(),
            inbox,
            token,
            view: data(0.0, &[], &[]),
            shut: false,
            floating: false,
            demo: false,
        }
    }
}

impl Drop for ClipW {
    fn drop(&mut self) {
        if let Some(t) = self.token {
            cb::unsubscribe(t);
        }
    }
}

/// The card: (width, icon px).
fn card(icon: f32) -> (f32, f32) {
    let px = super::glyph_px(icon);
    (px + 4.0, px)
}

/// An item's two lines: a text's preview (it wraps onto the second line: ""), or the file's name
/// ("and 2 more") over its folder.
fn lines(it: &Item, es: bool) -> (String, String) {
    match &it.what {
        What::Text(t) => (t.clone(), String::new()),
        What::Files { first, more } => {
            let p = Path::new(first);
            let name = p.file_name().map_or_else(|| first.clone(), |n| n.to_string_lossy().into_owned());
            let dir = p.parent().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default();
            let t = tr(es);
            let main = if *more == 0 { name } else { format!("{name} {} {more} {}", t("and", "y"), t("more", "más")) };
            (main, dir)
        }
    }
}

/// How many of `n` items the panel lists: at most `MAX_COLS` columns of `rows` (the first ones:
/// pinned, then newest).
fn listed(n: usize, rows: usize) -> usize {
    n.min(rows.max(1) * MAX_COLS)
}

fn bit(b: bool) -> f32 {
    f32::from(u8::from(b))
}

impl Widget for ClipW {
    fn configure(&mut self, inst: &WidgetInstance, s: &Settings) {
        self.o = parse(&inst.opts);
        self.es = is_es(&s.lang);
        if let Some(t) = self.token {
            cb::set_want(t, want(&self.o));
        }
        if self.demo {
            self.items = sample(self.es);
        }
        let (w, px) = card(super::scale(s));
        self.view = data(w, &[ICON], &[px]);
    }

    fn view(&self) -> WData {
        self.view.clone()
    }

    fn next_wake(&self) -> Option<Instant> {
        self.inbox.due()
    }

    fn on_wake(&mut self) -> bool {
        if self.inbox.take().is_none() {
            return false;
        }
        let now = cb::items();
        if now == self.items {
            return false;
        }
        self.items = now;
        true
    }

    fn input(&mut self, ev: WIn) -> bool {
        // Back on the card: its panel opens again.
        if !matches!(ev, WIn::Leave) {
            self.shut = false;
        }
        false
    }

    fn set_float(&mut self, on: bool) {
        self.floating = on;
        self.shut = false;
    }

    fn pop(&self, room: &Room) -> Option<PopView> {
        if self.shut && !self.floating {
            return None;
        }
        let (o, t) = (&self.o, tr(self.es));
        let count = if o.items { listed(self.items.len(), o.rows) } else { 0 };
        // `itemRows` to a column; with nothing copied yet its note takes one row.
        let grid = room.grid(K_ROWS, count.max(1), o.rows.max(1));
        let w = wide(if o.items { grid.width(COL_W) } else { COL_W });
        let mut y = 0.0;
        let mut sec = |on: bool, hgt: f32| {
            if !on {
                return -1.0;
            }
            let at = y;
            y += hgt + GAP;
            at
        };
        let head_y = sec(o.clear, HEAD_H);
        let list_y = sec(o.items, grid.rows as f32 * ROW_H);
        let foot_y = foot(sec(o.link, super::FOOT_H));
        let height = (y - GAP).max(0.0);
        if height <= 0.0 {
            return None;
        }
        let clear = t("Clear all", "Borrar todo");
        let mut s: Vec<String> = vec![
            t("Clipboard", "Portapapeles").into(),
            clear.into(),
            t("Clipboard settings", "Configuración del portapapeles").into(),
            t("What you copy will show here", "Lo que copies aparecerá aquí").into(),
        ];
        let can_clear = self.items.iter().any(|i| !i.pinned);
        let mut n = vec![head_y, list_y, foot_y, count as f32, grid.rows as f32, grid.col_w(w), bit(can_clear), text_w(clear, 12.0, 400) + 28.0];
        for it in self.items.iter().take(count) {
            let (main, sub) = lines(it, self.es);
            s.push(main);
            s.push(sub);
            // Ids stay far below 2^24 (one per new copy): exact as f32.
            n.extend_from_slice(&[it.id as f32, bit(it.pinned), bit(it.rich), bit(matches!(it.what, What::Files { .. }))]);
        }
        let refs: Vec<&str> = s.iter().map(String::as_str).collect();
        Some(PopView { d: data(w, &refs, &n), w, h: high(height) })
    }

    fn pop_action(&mut self, id: &str, v: f32) -> bool {
        if self.demo {
            return false;
        }
        let item = v.max(0.0).round() as u64;
        match id {
            "item" | "plain" => {
                cb::paste(item, id == "plain", self.o.paste);
                // Out of the way, as Win+V after a paste.
                self.shut = !self.floating;
                self.shut
            }
            "pin" | "del" | "clear" => {
                match id {
                    "pin" => cb::pin(item),
                    "del" => cb::remove(item),
                    _ => cb::clear(),
                }
                self.items = cb::items();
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
    use serde_json::json;

    #[test]
    fn schema_defaults() {
        let o = parse(&Value::Null);
        assert_eq!((o.keep, o.rows), (15, 8));
        assert!(!o.remember && o.paste && o.clear && o.items && o.link && o.shown);
        assert_eq!(want(&o), Want { keep: 15, remember: false, on: true });
        // Its panel never shows: nothing new is taken in.
        let o = parse(&json!({ "pop": false, "itemClick": "copy", "keep": 500, "hover": { "itemRows": 1 } }));
        assert!(!o.paste && !want(&o).on);
        assert_eq!((o.keep, o.rows), (25, 5));
        // The title and "Clear all" go with the items.
        assert!(!parse(&json!({ "hover": { "items": false } })).clear);
    }

    #[test]
    fn at_most_three_columns() {
        assert_eq!((listed(4, 5), listed(15, 5), listed(30, 5), listed(30, 8)), (4, 15, 15, 24));
    }

    #[test]
    fn item_lines() {
        let f = |first: &str, more: usize| Item { id: 1, pinned: false, rich: false, what: What::Files { first: first.into(), more } };
        assert_eq!(lines(&f(r"C:\Demo\ACME.xlsx", 0), true), ("ACME.xlsx".into(), r"C:\Demo".into()));
        assert_eq!(lines(&f(r"C:\Demo\ACME.xlsx", 2), true).0, "ACME.xlsx y 2 más");
        let t = Item { id: 2, pinned: true, rich: true, what: What::Text("Hola mundo".into()) };
        assert_eq!(lines(&t, false), ("Hola mundo".into(), String::new()));
        assert_eq!(card(36.0), (22.0, 18.0));
    }
}
