//! The quick widget editor: a widget's "Configure widget…" on the bar, drawn by the dock itself
//! (ui/quick/editor.slint, on the UI kit ui/kit). It opens at once beside the widget's panel, which
//! the dock holds open as its live preview (widgets/mod.rs `pin`), and the bar follows each change.
//! Settings' widget editor shows the same pages (ui/quick/sheet.slint) through the same [`Session`],
//! writing through its own store instead of settings.json ([`Book`]).
//!
//! Each widget type has a [`Port`] ([`ported`]): popups/quick/<type>.rs with ui/quick/<type>.slint,
//! its pages in the sheet's Widget and Panel tabs. A new type needs one: without it,
//! "Configure widget…" opens Settings on the widget (app.rs `quick_edit`). Tray icons need none:
//! taken out, they show the system's menu.
//!
//! - Changes save as they're made: a click at once, a slider being dragged or a text being typed at
//!   most every [`WRITE_EVERY`], all of it when it closes. Writes go through `settings::update`, as
//!   the bar's menu does, and come back as `Event::Settings` ([`QuickEditor::settings`]).
//! - Every option is checked against the type's options.json before it's written (an enum by index
//!   in its `values`, a number clamped), so it can't write what Settings wouldn't.
//! - "Undo changes" puts the widgets back as they were when it opened, as Settings' does.
//! - Esc, Done, a click elsewhere (it takes the focus: `Msg::Deactivate`) or a press on the bar
//!   close it; "Open in Settings" opens Settings on the widget.
//!
//! The window is a `Layered` one like the panels' (made on open, dropped after its fade out), a
//! margin wider than the card for its shadow.
mod agenda;
mod ai;
mod clipboard;
mod clock;
mod command;
mod desktop;
mod display;
pub mod kit;
mod media;
mod peripherals;
mod privacy;
mod system;
mod weather;

use crate::bar::layout::laid_out;
use crate::platform::{self, Layered, Msg};
use crate::popups::menu::{At, Edit};
use crate::ui::{KitPop, Quick, QuickSheet, QuickUi};
use crate::widgets::schema::{Opts, Schema};
use crate::widgets::{card_key, widget_type};
use zlagdock_core::settings::{self as cfg, Place, Position, Settings, WidgetInstance};
use serde_json::{Map, Value};
use slint::{Color, ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::any::Any;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HWND, POINT, RECT, SIZE};

/// The room around the card for its shadow, logical px (editor.slint `margin`).
const MARGIN: f32 = 16.0;
/// A slider dragged or a text typed reaches settings.json (and the bar) at most this often.
const WRITE_EVERY: Duration = Duration::from_millis(120);
/// How long a closed editor's window stays for its fade out.
const OUT: Duration = Duration::from_millis(200);
/// "Placement"'s items, in editor.slint's order.
const PLACES: [Place; 4] = [Place::BeforeStart, Place::Dock, Place::Bubble, Place::Tray];

/// A widget type's pages in the editor (ui/quick/<type>.slint) and what Rust does for them.
pub(super) struct Port {
    pub kind: &'static str,
    /// Its options.json (widgets/<type>.rs).
    pub schema: fn() -> &'static Schema,
    /// Old saves (the formats earlier versions wrote) brought up to date
    /// ([`as_is`]: nothing to do). It must give the same result applied twice.
    pub migrate: fn(&mut Value),
    /// What it keeps while the editor is open (handed to `fill` and `act`).
    pub state: fn() -> Box<dyn Any>,
    /// Its pages from its options (normalized), the raw ones (keys outside the schema, such as
    /// `popClick`), in Spanish or not.
    pub fill: fn(&QuickSheet, &Opts, &Value, bool, &mut dyn Any),
    /// Its own `Quick.act(name, index, value, text)` on its raw options: Some(now) if they changed
    /// (now: write at once; else with the next write, as a text being typed).
    pub act: fn(&mut Value, &Opts, &str, i32, i32, &str, &mut dyn Any) -> Option<bool>,
    /// Its own work in the background (a search), each frame: (show it again: something came,
    /// when it wants the next frame). [`idle`]: none.
    pub tick: fn(&mut dyn Any, Instant) -> (bool, Option<Instant>),
    /// Every part of its panel is off: the Panel tab says it won't show ([`never`]: no such state).
    pub pop_empty: fn(&Opts) -> bool,
    /// It has a panel, with options of its own (else the Panel tab only says it has none, and a
    /// saved `popClick` is ignored: the bar never withholds its click).
    pub pop_opts: bool,
}

static PORTS: &[Port] = &[clock::PORT, weather::PORT, display::PORT, desktop::PORT, peripherals::PORT, system::PORT, media::PORT, ai::PORT, agenda::PORT, privacy::PORT, clipboard::PORT, command::PORT];

/// `m` holds `rows` now, changing only the rows that differ: a row's controls stay as they are
/// (a switch slides, a field keeps what's being typed) instead of being made again. Settings'
/// widget list too (a row being dragged keeps the pointer).
pub(crate) fn sync<T: Clone + PartialEq + 'static>(m: &VecModel<T>, rows: Vec<T>) {
    for (i, r) in rows.iter().enumerate() {
        if i < m.row_count() {
            if m.row_data(i).as_ref() != Some(r) {
                m.set_row_data(i, r.clone());
            }
        } else {
            m.push(r.clone());
        }
    }
    while m.row_count() > rows.len() {
        m.remove(m.row_count() - 1);
    }
}

/// A [`Port`]'s `state` when it keeps nothing.
pub(super) fn stateless() -> Box<dyn Any> {
    Box::new(())
}

/// A [`Port`]'s `act` when its pages have nothing of their own.
pub(super) fn no_act(_: &mut Value, _: &Opts, _: &str, _: i32, _: i32, _: &str, _: &mut dyn Any) -> Option<bool> {
    None
}

/// A [`Port`]'s `migrate` with nothing to bring up to date.
pub(super) fn as_is(_: &mut Value) {}

/// A [`Port`]'s `tick` with nothing in the background.
pub(super) fn idle(_: &mut dyn Any, _: Instant) -> (bool, Option<Instant>) {
    (false, None)
}

/// A [`Port`]'s `pop_empty` for a panel that always shows something.
pub(super) fn never(_: &Opts) -> bool {
    false
}

fn port(kind: &str) -> Option<&'static Port> {
    PORTS.iter().find(|p| p.kind == kind)
}

/// Widgets of type `kind` have their editor here (else Settings opens on the widget).
pub fn ported(kind: &str) -> bool {
    port(kind).is_some()
}

/// A new widget of type `kind`'s options: its options.json's defaults (as
/// Settings' gallery adds one). None: not a type with pages here.
pub(crate) fn defaults(kind: &str) -> Option<Value> {
    port(kind).map(|p| (p.schema)().read(&Value::Null).to_value())
}

/// Widgets of type `kind` have a panel (their Panel tab has options; Show desktop has none).
pub(crate) fn has_panel(kind: &str) -> bool {
    port(kind).is_some_and(|p| p.pop_opts)
}

/// What the editor asks the app for once it's closed.
pub enum Out {
    Closed,
    /// "Open in Settings": Settings on widget `id`.
    Settings(String),
}

/// What a session's footer asked for: Done, or "Open in Settings" (the bar's editor closes on
/// either; Settings' editor has no footer).
pub(crate) enum Ask {
    Done,
    More,
}

/// Where a session reads and writes the settings: settings.json, which the bar watches (the bar's
/// editor), or Settings' store (its widget editor).
pub(crate) trait Book {
    /// The settings now.
    fn now(&self) -> Arc<Settings>;
    /// Change them, saved at once.
    fn update(&self, f: &mut dyn FnMut(&mut Settings));
}

/// The bar's: settings.json itself.
struct File;

impl Book for File {
    fn now(&self) -> Arc<Settings> {
        cfg::get()
    }

    fn update(&self, f: &mut dyn FnMut(&mut Settings)) {
        if let Err(e) = cfg::update(|s| f(s)) {
            eprintln!("settings.json: {e}");
        }
    }
}

/// A user action, queued by the UI's callbacks (they fire inside Slint's event handling) and run
/// right after it.
enum Act {
    Flag(String, bool),
    Choice(String, i32),
    Number(String, f32, bool),
    Text(String, String),
    Color(String, Color),
    Own(String, i32, i32, String),
    Place(i32),
    Card(i32),
    Pop(i32),
    Undo,
    More,
    Done,
}

/// "Group with"'s items: a bubble of its own, the one it shares, another widget's to join.
#[derive(Clone)]
enum Card {
    Alone,
    Stay,
    Join(String),
}

/// One widget being edited: its pages (QuickSheet) filled from its options, the pages' changes
/// checked and written (a click at once, a drag or typing at most every [`WRITE_EVERY`]),
/// "Undo changes". The window around it is the caller's.
pub(crate) struct Session {
    id: String,
    port: &'static Port,
    state: Box<dyn Any>,
    book: Box<dyn Book>,
    acts: Rc<RefCell<Vec<Act>>>,
    /// The widgets as they were when it opened ("Undo changes").
    before: Vec<WidgetInstance>,
    /// Its options as edited here and not written yet, and when they're due.
    draft: Option<Value>,
    due: Option<Instant>,
    wrote: Option<Instant>,
    /// When its port's background work wants the next frame.
    wake: Option<Instant>,
    /// What "Group with"'s items do.
    cards: Vec<Card>,
}

struct Open {
    ui: QuickUi,
    layer: Layered,
    scale: f32,
    hz: u32,
    fresh: bool,
    /// The tab the bar shows (0 the widget, 1 its panel).
    tab: i32,
    s: Session,
}

#[derive(Default)]
pub struct QuickEditor {
    open: Option<Open>,
    dying: Option<(Open, Instant)>,
}

impl QuickEditor {
    pub fn owns(&self, h: HWND) -> bool {
        self.open.as_ref().is_some_and(|o| o.layer.hwnd == h)
    }

    /// Open the editor of widget `id` in `r` (screen px: widgets/mod.rs `quick_rect`, beside its
    /// panel) on the dock `at` describes. False: no such widget, or its type isn't ported.
    pub fn show(&mut self, id: &str, r: RECT, at: &At, s: &Settings) -> bool {
        if !s.widgets.iter().any(|w| w.id == id && ported(&w.kind)) {
            return false;
        }
        self.close();
        self.dying = None;
        let (ui, win) = platform::create(|| QuickUi::new().unwrap());
        kit::apply(&ui, s);
        ui.show().unwrap();
        ui.set_margin(MARGIN);
        ui.set_up(at.edge != Position::Top);
        let Some(mut session) = Session::new(id, s, &ui.global::<Quick>(), Box::new(File)) else { return false };
        let m = (MARGIN * at.scale).round() as i32;
        let pos = POINT { x: r.left - m, y: r.top - m };
        let size = SIZE { cx: r.right - r.left + 2 * m, cy: r.bottom - r.top + 2 * m };
        let mut layer = Layered::new(win);
        layer.place(pos, size, at.scale);
        session.fill(&ui.global::<QuickSheet>(), s);
        let o = Open { ui, layer, scale: at.scale, hz: at.hz, fresh: true, tab: 0, s: session };
        o.layer.show(true);
        o.layer.take_focus();
        o.layer.activate();
        self.open = Some(o);
        true
    }

    /// Close it (what's pending is written first): it fades out. False: it wasn't open.
    pub fn close(&mut self) -> bool {
        let Some(mut o) = self.open.take() else { return false };
        o.s.flush(&o.ui.global::<QuickSheet>(), true);
        kit::stop();
        o.ui.global::<KitPop>().set_dropping(false);
        o.ui.set_shown(false);
        o.layer.click_through();
        self.dying = Some((o, Instant::now()));
        true
    }

    /// Input on its window. Some: it closed, and what the app should do.
    pub fn msg(&mut self, m: Msg) -> Option<Out> {
        let o = self.open.as_mut()?;
        match m {
            // A click elsewhere, Alt+Tab...: as Windows' flyouts.
            Msg::Deactivate => {
                self.close();
                return Some(Out::Closed);
            }
            Msg::Key(k) => {
                o.layer.refocus();
                o.layer.key(k, true);
            }
            Msg::KeyUp(k) => o.layer.key(k, false),
            Msg::Char(u) => o.layer.char_unit(u),
            _ => o.layer.forward(m, o.scale),
        }
        self.run()
    }

    /// The settings changed (its own writes too): it shows them. Some(Closed): its widget is gone.
    pub fn settings(&mut self, s: &Settings) -> Option<Out> {
        let o = self.open.as_mut()?;
        kit::apply(&o.ui, s);
        if o.s.fill(&o.ui.global::<QuickSheet>(), s) {
            return None;
        }
        self.close();
        Some(Out::Closed)
    }

    /// Run the queued actions; write what's due.
    fn run(&mut self) -> Option<Out> {
        let o = self.open.as_mut()?;
        let out = match o.s.run(&o.ui.global::<QuickSheet>()) {
            Some(Ask::Done) => Some(Out::Closed),
            Some(Ask::More) => Some(Out::Settings(o.s.id().to_owned())),
            None => None,
        };
        if out.is_some() {
            self.close();
        }
        out
    }

    /// Each frame: the eyedropper's pick, what the UI's change callbacks queued, writes that came
    /// due, drawing. Some: it closed.
    pub fn frame(&mut self) -> Option<Out> {
        if let Some((d, since)) = &mut self.dying {
            d.layer.render();
            if since.elapsed() >= OUT {
                self.dying = None;
            }
        }
        let o = self.open.as_mut()?;
        o.s.tick(&o.ui.global::<QuickSheet>(), Instant::now());
        if let Some(pick) = kit::take_pick() {
            let p = o.ui.global::<KitPop>();
            p.set_dropping(false);
            if let Some(c) = pick {
                p.invoke_take_color(c);
                // Its swatch hears it through a change callback: run it now, not a frame later.
                slint::platform::update_timers_and_animations();
            }
        }
        let out = self.run();
        if let Some(o) = &mut self.open {
            o.layer.render();
            if o.fresh {
                o.fresh = false;
                o.ui.set_shown(true); // the first frame is up: it rises in
            }
        }
        out
    }

    /// It's in its Panel tab.
    pub fn on_panel(&self) -> bool {
        self.open.as_ref().is_some_and(|o| o.tab == 1)
    }

    /// The tab changed since the last time.
    pub fn turned(&mut self) -> bool {
        self.open.as_mut().is_some_and(|o| std::mem::replace(&mut o.tab, o.ui.get_tab()) != o.tab)
    }

    /// The refresh rate while it animates (opening, closing, a control moving).
    pub fn animating(&self) -> Option<u32> {
        self.open.as_ref().filter(|o| o.fresh || o.layer.win.has_active_animations()).map(|o| o.hz).or(self.dying.as_ref().map(|d| d.0.hz))
    }

    /// When a pending write is due, or its port's background work wants a frame.
    pub fn next_wake(&self) -> Option<Instant> {
        self.open.as_ref()?.s.next_wake()
    }
}

impl Drop for QuickEditor {
    fn drop(&mut self) {
        if let Some(o) = &mut self.open {
            o.s.flush(&o.ui.global::<QuickSheet>(), true);
        }
        kit::stop();
    }
}

/// The UI's callbacks queue their action.
fn wire(q: &Quick, acts: &Rc<RefCell<Vec<Act>>>) {
    let push = |acts: &Rc<RefCell<Vec<Act>>>| {
        let a = acts.clone();
        move |act: Act| a.borrow_mut().push(act)
    };
    let p = push(acts);
    q.on_flag(move |k, v| p(Act::Flag(k.into(), v)));
    let p = push(acts);
    q.on_choice(move |k, i| p(Act::Choice(k.into(), i)));
    let p = push(acts);
    q.on_number(move |k, v, done| p(Act::Number(k.into(), v, done)));
    let p = push(acts);
    q.on_text(move |k, t| p(Act::Text(k.into(), t.into())));
    let p = push(acts);
    q.on_color(move |k, c| p(Act::Color(k.into(), c)));
    let p = push(acts);
    q.on_act(move |n, i, v, t| p(Act::Own(n.into(), i, v, t.into())));
    let p = push(acts);
    q.on_place(move |i| p(Act::Place(i)));
    let p = push(acts);
    q.on_card(move |i| p(Act::Card(i)));
    let p = push(acts);
    q.on_pop(move |i| p(Act::Pop(i)));
    let p = push(acts);
    q.on_undo(move || p(Act::Undo));
    let p = push(acts);
    q.on_more(move || p(Act::More));
    let p = push(acts);
    q.on_done(move || p(Act::Done));
}

impl Session {
    /// Edit widget `id` as `s` has it, its pages' callbacks (`q`, the window's) queued here, read
    /// and written through `book`. None: no such widget, or its type isn't ported.
    pub(crate) fn new(id: &str, s: &Settings, q: &Quick, book: Box<dyn Book>) -> Option<Session> {
        let port = s.widgets.iter().find(|w| w.id == id).and_then(|w| port(&w.kind))?;
        let acts: Rc<RefCell<Vec<Act>>> = Default::default();
        wire(q, &acts);
        Some(Session {
            id: id.to_owned(),
            port,
            state: (port.state)(),
            book,
            acts,
            before: s.widgets.clone(),
            draft: None,
            due: None,
            wrote: None,
            wake: None,
            cards: Vec::new(),
        })
    }

    /// The widget's id.
    pub(crate) fn id(&self) -> &str {
        &self.id
    }

    fn schema(&self) -> &'static Schema {
        (self.port.schema)()
    }

    /// Run the queued actions; write what's due. Some: the footer asked for it.
    pub(crate) fn run(&mut self, q: &QuickSheet) -> Option<Ask> {
        let acts = std::mem::take(&mut *self.acts.borrow_mut());
        let mut ask = None;
        for a in acts {
            match a {
                Act::Done => ask = Some(Ask::Done),
                Act::More => ask = Some(Ask::More),
                a => self.apply(q, a),
            }
        }
        self.flush(q, false);
        ask
    }

    /// Its port's background work (a search): shown again when something came.
    pub(crate) fn tick(&mut self, q: &QuickSheet, now: Instant) {
        let (refill, wake) = (self.port.tick)(self.state.as_mut(), now);
        self.wake = wake;
        if refill {
            let s = self.book.now();
            self.fill(q, &s);
        }
    }

    /// When a pending write is due, or its port's background work wants a frame.
    pub(crate) fn next_wake(&self) -> Option<Instant> {
        [self.due, self.wake].into_iter().flatten().min()
    }

    /// Its options now (brought up to date): the draft, else the settings'. Settings' editor
    /// previews the widget with them.
    pub(crate) fn opts(&self) -> Value {
        let mut v = self.draft.clone().unwrap_or_else(|| self.book.now().widgets.iter().find(|w| w.id == self.id).map(|w| w.opts.clone()).unwrap_or_default());
        (self.port.migrate)(&mut v);
        v
    }

    fn apply(&mut self, q: &QuickSheet, a: Act) {
        let schema = self.schema();
        match a {
            Act::Flag(k, v) => self.edit(q, &k, Value::Bool(v), true),
            Act::Choice(k, i) => {
                if let Some(v) = usize::try_from(i).ok().and_then(|i| schema.choice(&k, i)) {
                    self.edit(q, &k, Value::from(v), true);
                }
            }
            // On the slider's step: no float noise (1.0500000000000003) in the file.
            Act::Number(k, v, done) => self.edit(q, &k, Value::from((v as f64 * 1e4).round() / 1e4), done),
            Act::Text(k, t) => self.edit(q, &k, Value::from(t), false),
            Act::Color(k, c) => self.edit(q, &k, Value::from(kit::hex(c)), false),
            Act::Own(n, i, v, t) => {
                let mut d = self.opts();
                let read = schema.read(&d);
                self.wake = Some(Instant::now()); // what it left for `tick` starts at once
                match (self.port.act)(&mut d, &read, &n, i, v, &t, self.state.as_mut()) {
                    Some(now) => self.set_draft(q, d, now),
                    // Its own state changed (a search typed): shown again.
                    None => {
                        let s = self.book.now();
                        self.fill(q, &s);
                    }
                }
            }
            Act::Place(i) => {
                if let Some(&p) = usize::try_from(i).ok().and_then(|i| PLACES.get(i)) {
                    self.write(q, Some(Edit::Place(self.id.clone(), p)));
                }
            }
            Act::Card(i) => match usize::try_from(i).ok().and_then(|i| self.cards.get(i)).cloned() {
                Some(Card::Alone) => self.write(q, Some(Edit::Leave(self.id.clone()))),
                Some(Card::Join(to)) => self.write(q, Some(Edit::Join(self.id.clone(), to))),
                Some(Card::Stay) | None => {}
            },
            // `pop` false: never; `popClick`: its click opens it (its own, left as it is while
            // every panel opens on click: `widgetPanelsOnClick`).
            Act::Pop(i) => {
                let mut d = self.opts();
                set_path(&mut d, "pop", Value::Bool(i != 2));
                if !self.book.now().panels_on_click() {
                    set_path(&mut d, "popClick", Value::Bool(i == 1));
                }
                self.set_draft(q, d, true);
            }
            Act::Undo => {
                self.draft = None;
                self.due = None;
                let before = self.before.clone();
                self.book.update(&mut |s: &mut Settings| s.widgets = before.clone());
                let s = self.book.now();
                self.fill(q, &s);
            }
            Act::More | Act::Done => {}
        }
    }

    /// Option `path` set to `v`, if its options.json takes it (clamped, cut...). `now`: written at
    /// once, else with the next write.
    fn edit(&mut self, q: &QuickSheet, path: &str, v: Value, now: bool) {
        let Some(v) = self.schema().fit(path, &v) else {
            eprintln!("quick editor: {} has no option {path} of that type", self.port.kind);
            return;
        };
        let mut d = self.opts();
        set_path(&mut d, path, v);
        self.set_draft(q, d, now);
    }

    /// The options as edited: shown at once, written at once (`now`) or within `WRITE_EVERY` of
    /// the last write.
    fn set_draft(&mut self, q: &QuickSheet, d: Value, now: bool) {
        self.draft = Some(d);
        let soonest = self.wrote.map_or_else(Instant::now, |w| w + WRITE_EVERY).max(Instant::now());
        self.due = Some(if now { Instant::now() } else { self.due.map_or(soonest, |d| d.min(soonest)) });
        let s = self.book.now();
        self.fill(q, &s);
    }

    /// Write the draft if it's due (`force`: whatever its time).
    pub(crate) fn flush(&mut self, q: &QuickSheet, force: bool) {
        if self.due.is_some_and(|d| force || Instant::now() >= d) {
            self.write(q, None);
        }
    }

    /// Write the draft and `edit` in one go; the bar follows.
    fn write(&mut self, q: &QuickSheet, edit: Option<Edit>) {
        let mut draft = self.draft.take();
        self.due = None;
        self.wrote = Some(Instant::now());
        let id = self.id.clone();
        self.book.update(&mut |s: &mut Settings| {
            if let Some(d) = draft.take()
                && let Some(w) = s.widgets.iter_mut().find(|w| w.id == id)
            {
                w.opts = d;
            }
            if let Some(e) = &edit {
                e.apply(s);
            }
        });
        let s = self.book.now();
        self.fill(q, &s);
    }

    /// Show widget `id` as `s` has it (with the draft over its options). False: it's gone.
    pub(crate) fn fill(&mut self, q: &QuickSheet, s: &Settings) -> bool {
        let Some(w) = s.widgets.iter().find(|w| w.id == self.id) else { return false };
        let es = crate::lang::is_es(&s.lang);
        let schema = self.schema();
        let mut raw = self.draft.clone().unwrap_or_else(|| w.opts.clone());
        (self.port.migrate)(&mut raw);
        let o = schema.read(&raw);
        let def = widget_type(&w.kind);
        q.set_kind(w.kind.as_str().into());
        q.set_name(def.map_or(w.kind.as_str(), |t| if es { t.es } else { crate::lang::en(t.en) }).into());
        q.set_glyph(def.map_or("", |t| t.icon).into());
        // As the bar shows it (in the Islands design, always in one).
        let bar = laid_out(s);
        let on_bar = bar.widgets.iter().find(|w| w.id == self.id).unwrap_or(w);
        q.set_place(PLACES.iter().position(|&p| p == on_bar.place).unwrap_or(2) as i32);
        q.set_in_bubble(s.islands());
        let (labels, cards, card) = cards(&bar, on_bar, es);
        q.set_cards(ModelRc::new(VecModel::from(labels)));
        q.set_card(card);
        self.cards = cards;
        // The panel: on unless `pop` is false, whatever its options.json's default (as the dock
        // reads it).
        let pop = raw.get("pop").and_then(Value::as_bool) != Some(false);
        let all = s.panels_on_click();
        if all && pop {
            set_path(&mut raw, "popClick", Value::Bool(true)); // what its click does now, for its pages
        }
        let click = raw.get("popClick").and_then(Value::as_bool) == Some(true);
        q.set_pop(if !pop { 2 } else if click { 1 } else { 0 });
        q.set_pop_clicks(all);
        q.set_pop_empty((self.port.pop_empty)(&o));
        q.set_pop_opts(self.port.pop_opts);
        (self.port.fill)(q, &o, &raw, es, self.state.as_mut());
        let mut now = s.widgets.clone();
        if let Some(d) = &self.draft
            && let Some(x) = now.iter_mut().find(|x| x.id == self.id)
        {
            x.opts = d.clone();
        }
        q.set_changed(!same(&self.before, &now, &self.id, schema, self.port.migrate));
        true
    }
}

/// "Group with": a bubble of its own; the bubble it shares, if
/// any; each other bubble, by the widgets in it. Their labels, what they do, the picked one.
fn cards(s: &Settings, w: &WidgetInstance, es: bool) -> (Vec<SharedString>, Vec<Card>, i32) {
    let name = |x: &WidgetInstance| widget_type(&x.kind).map_or(x.kind.clone(), |t| (if es { t.es } else { crate::lang::en(t.en) }).to_owned());
    let card_of = |x: &WidgetInstance| -> Vec<&WidgetInstance> {
        if x.place == Place::Bubble {
            s.widgets.iter().filter(|y| y.place == Place::Bubble && card_key(y) == card_key(x)).collect()
        } else {
            s.widgets.iter().filter(|y| y.id == x.id).collect()
        }
    };
    let names = |v: Vec<&WidgetInstance>| v.into_iter().map(name).collect::<Vec<_>>().join(" + ");
    let mates: Vec<&WidgetInstance> = card_of(w).into_iter().filter(|x| x.id != w.id).collect();
    // One item per other bubble, in the settings' order; it joins that bubble's last widget.
    let mut others: Vec<(String, &WidgetInstance)> = Vec::new();
    for x in s.widgets.iter().filter(|x| x.place == Place::Bubble && x.id != w.id && !mates.iter().any(|m| m.id == x.id)) {
        let k = card_key(x);
        match others.iter_mut().find(|o| o.0 == k) {
            Some(o) => o.1 = x,
            None => others.push((k, x)),
        }
    }
    let mut labels: Vec<SharedString> = vec![(if es { "Ninguno (solo)" } else { crate::lang::en("Nothing (alone)") }).into()];
    let mut acts = vec![Card::Alone];
    if !mates.is_empty() {
        labels.push(names(mates.clone()).into());
        acts.push(Card::Stay);
    }
    for (_, x) in others {
        labels.push(names(card_of(x)).into());
        acts.push(Card::Join(x.id.clone()));
    }
    (labels, acts, if mates.is_empty() { 0 } else { 1 })
}

/// Whether two widget lists are the same to the user: widget `id`'s options compared by what they
/// mean (brought up to date by `migrate`; an option set back to its default isn't a change), the
/// others as they are.
fn same(a: &[WidgetInstance], b: &[WidgetInstance], id: &str, schema: &Schema, migrate: fn(&mut Value)) -> bool {
    let meaning = |w: &WidgetInstance| {
        let mut v = w.opts.clone();
        migrate(&mut v);
        let flag = |k: &str| v.get(k).and_then(Value::as_bool);
        // `pop` as the dock reads it: missing is on, whatever its options.json's default.
        let pop = flag("pop") != Some(false);
        let click = flag("popClick") == Some(true);
        let mut all = schema.read(&v).to_value();
        if let Some(m) = all.as_object_mut() {
            m.remove("pop");
        }
        (all, click, pop)
    };
    a.len() == b.len()
        && a.iter().zip(b).all(|(x, y)| {
            if x.id == id && y.id == id { x.kind == y.kind && x.place == y.place && x.group == y.group && meaning(x) == meaning(y) } else { x == y }
        })
}

/// Set `path` ("hover.calendar": through objects, made as needed) in `opts` to `v`.
pub(super) fn set_path(opts: &mut Value, path: &str, v: Value) {
    let mut at = opts;
    let mut keys = path.split('.').peekable();
    while let Some(k) = keys.next() {
        if !at.is_object() {
            *at = Value::Object(Map::new());
        }
        let Some(m) = at.as_object_mut() else { return };
        if keys.peek().is_none() {
            m.insert(k.to_owned(), v);
            return;
        }
        at = m.entry(k.to_owned()).or_insert(Value::Null);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn w(id: &str, kind: &str, place: Place, group: Option<&str>) -> WidgetInstance {
        WidgetInstance { id: id.into(), kind: kind.into(), place, group: group.map(Into::into), opts: json!({}) }
    }

    /// Every widget type's pages in the bar's editor, at its width and as tall as they are, as
    /// `quick-<type>-<tab>.png` in the folder `ZLAGDOCK_SHOTS` (popups/start/tests.rs `start_shots`
    /// tells how to run it).
    #[test]
    #[ignore = "writes pictures, for a person to look at"]
    fn quick_shots() {
        struct Fixed(Arc<Settings>);
        impl Book for Fixed {
            fn now(&self) -> Arc<Settings> {
                self.0.clone()
            }
            fn update(&self, _: &mut dyn FnMut(&mut Settings)) {}
        }
        crate::settings_app::headless::in_memory();
        for p in PORTS {
            let w = WidgetInstance { opts: defaults(p.kind).unwrap(), ..w("a", p.kind, Place::Bubble, None) };
            let s = Settings { lang: std::env::var("ZLAGDOCK_LANG").unwrap_or("es".into()), widgets: vec![w], ..zlagdock_core::settings::parse(None) };
            for tab in [0, 1] {
                let (ui, win) = platform::create(|| QuickUi::new().unwrap());
                kit::apply(&ui, &s);
                ui.show().unwrap();
                ui.set_margin(MARGIN);
                let mut session = Session::new("a", &s, &ui.global::<Quick>(), Box::new(Fixed(Arc::new(s.clone())))).unwrap();
                let (cx, cy) = (412, 1500);
                let mut layer = Layered::headless(win);
                layer.place(POINT::default(), SIZE { cx, cy }, 1.0);
                session.fill(&ui.global::<QuickSheet>(), &s);
                ui.set_tab(tab);
                ui.set_shown(true);
                for _ in 0..12 {
                    slint::platform::update_timers_and_animations();
                    layer.render();
                    std::thread::sleep(Duration::from_millis(25));
                }
                crate::popups::pour::tests::picture(&format!("quick-{}-{tab}", p.kind), (cx, cy), RECT::default(), None, &layer);
            }
        }
    }

    /// The wheel scrolls it whatever was left pressed: a Shift let go in another app, a mouse button
    /// whose release never came.
    #[test]
    fn it_scrolls_after_a_lost_release() {
        use i_slint_core::item_tree::ItemRc;
        use i_slint_core::items::Flickable;
        use i_slint_core::window::{WindowAdapter, WindowInner};
        fn find(i: &ItemRc) -> Option<ItemRc> {
            if i.downcast::<Flickable>().is_some() {
                return Some(i.clone());
            }
            std::iter::successors(i.first_child(), |c| c.next_sibling()).find_map(|c| find(&c))
        }
        struct Fixed(Arc<Settings>);
        impl Book for Fixed {
            fn now(&self) -> Arc<Settings> {
                self.0.clone()
            }
            fn update(&self, _: &mut dyn FnMut(&mut Settings)) {}
        }
        crate::settings_app::headless::in_memory();
        let w = WidgetInstance { opts: defaults("ai").unwrap(), ..w("a", "ai", Place::Bubble, None) };
        let s = Settings { widgets: vec![w], ..zlagdock_core::settings::parse(None) };
        let (ui, win) = platform::create(|| QuickUi::new().unwrap());
        kit::apply(&ui, &s);
        ui.show().unwrap();
        ui.set_margin(MARGIN);
        let mut session = Session::new("a", &s, &ui.global::<Quick>(), Box::new(Fixed(Arc::new(s.clone())))).unwrap();
        let mut layer = Layered::headless(win);
        layer.place(POINT::default(), SIZE { cx: 412, cy: 652 }, 1.0);
        session.fill(&ui.global::<QuickSheet>(), &s);
        ui.set_shown(true);
        layer.activate();
        let run = |layer: &mut Layered| {
            for _ in 0..15 {
                std::thread::sleep(Duration::from_millis(16));
                slint::platform::update_timers_and_animations();
                layer.render();
            }
        };
        run(&mut layer);
        let list = find(&ItemRc::new_root(WindowInner::from_pub(layer.win.window()).component())).unwrap();
        let wheel = |layer: &mut Layered, d: i32| {
            let y = || list.downcast::<Flickable>().unwrap().as_pin_ref().content_y().get();
            let was = y();
            layer.forward(Msg::Move(200, 300), 1.0);
            layer.forward(Msg::Wheel(d, 200, 300), 1.0);
            run(layer);
            y() - was
        };
        assert!(wheel(&mut layer, -120) < 0.0);
        layer.key(0x10, true);
        assert!(wheel(&mut layer, 120) > 0.0, "Shift left down");
        layer.forward(Msg::Down(platform::Button::Left, 200, 300), 1.0);
        layer.forward(Msg::Leave, 1.0); // what platform::input says of it
        assert!(wheel(&mut layer, -120) < 0.0, "a button left down");
    }

    #[test]
    fn paths_made_as_needed() {
        let mut o = json!({ "a": 1, "hover": 3 });
        set_path(&mut o, "b", json!(true));
        set_path(&mut o, "hover.calendar", json!(false));
        set_path(&mut o, "x.y.z", json!("k"));
        assert_eq!(o, json!({ "a": 1, "b": true, "hover": { "calendar": false }, "x": { "y": { "z": "k" } } }));
        let mut n = Value::Null;
        set_path(&mut n, "a", json!(1));
        assert_eq!(n, json!({ "a": 1 }));
    }

    #[test]
    fn group_with_items_as_settings() {
        let s = Settings {
            widgets: vec![
                w("c", "clock", Place::Bubble, Some("g1")),
                w("t", "weather", Place::Bubble, Some("g1")),
                w("m", "media", Place::Bubble, None),
                w("x", "ai", Place::Bubble, Some("g2")),
                w("y", "keyboard", Place::Bubble, Some("g2")),
                w("d", "display", Place::Dock, None),
            ],
            ..Default::default()
        };
        let (labels, acts, at) = cards(&s, &s.widgets[0], true);
        let labels: Vec<String> = labels.iter().map(|l| l.to_string()).collect();
        assert_eq!(labels, ["Ninguno (solo)", "Tiempo", "Reproduciendo", "Uso de IA + Distribución del teclado"]);
        assert_eq!(at, 1);
        assert!(matches!(acts[1], Card::Stay));
        assert!(matches!(&acts[2], Card::Join(id) if id == "m"));
        // A group's item joins its last widget (Settings' Map keeps the last one per bubble).
        assert!(matches!(&acts[3], Card::Join(id) if id == "y"));
        // Alone: no "shares" item; not in a bubble: the bubbles still listed.
        let (labels, _, at) = cards(&s, &s.widgets[5], false);
        assert_eq!((labels.len(), at), (4, 0));
    }

    #[test]
    fn a_default_set_back_is_no_change() {
        let schema = crate::widgets::schemas::clock();
        let before = vec![w("c", "clock", Place::Bubble, None), w("t", "weather", Place::Dock, None)];
        let mut now = before.clone();
        now[0].opts = json!({ "seconds": false, "hover": { "calendar": true } }); // the defaults
        assert!(same(&before, &now, "c", schema, as_is));
        now[0].opts = json!({ "seconds": true });
        assert!(!same(&before, &now, "c", schema, as_is));
        now[0].opts = json!({ "popClick": true });
        assert!(!same(&before, &now, "c", schema, as_is));
        // No `pop` is the panel on, as the bar reads it, though the clock's default is off.
        now[0].opts = json!({ "pop": true });
        assert!(same(&before, &now, "c", schema, as_is));
        now[0].opts = json!({ "pop": false });
        assert!(!same(&before, &now, "c", schema, as_is));
        let mut moved = before.clone();
        moved[0].place = Place::Tray;
        assert!(!same(&before, &moved, "c", schema, as_is));
        let mut other = before.clone();
        other[1].opts = json!({ "x": 1 });
        assert!(!same(&before, &other, "c", schema, as_is));
    }

    #[test]
    fn only_ported_types() {
        for k in ["clock", "weather", "display", "desktop", "peripherals", "system", "media", "ai", "agenda", "privacy", "clipboard", "command"] {
            assert!(ported(k), "{k}");
        }
        // Tray icons: taken out, they show the system's menu, not an editor.
        assert!(!ported("sound") && !ported("awake"));
        assert!(!ported(""));
    }
}
