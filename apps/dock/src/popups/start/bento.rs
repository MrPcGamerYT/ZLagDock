//! Start made of blocks ("bento"): the pins, the most used, the recent files, every app, the folders
//! and the panels of the widgets (widgets/guest.rs), each in a block of a grid the user arranges.
//! Its pencil turns on editing: blocks are dragged, resized by their corner, taken out and added; the
//! others make room, rising as far as they can (`settle`), so there are never two over each other nor
//! a hole over one; or a whole arrangement is taken (`STYLES`). By keys: the arrows go through them, with Ctrl they move the one marked, with
//! Shift they resize it, Del takes it out. The result is `Settings::start_blocks`.
use super::*;
use crate::popups::quick;
use crate::ui::{BentoBlock, BentoCell, BentoSpot};
use crate::widgets::{self, PopView, Registry, Sample, WIn};
use zlagdock_core::settings::{self, StartBlock};

/// The grid: its columns, how far apart the rows are (nearer when the screen hasn't the room), the
/// most there can be.
const COLS: i32 = 12;
const ROW: f32 = 50.0;
const MAX_ROWS: i32 = 24;
/// Of the box: its widest, its lowest, its tallest.
const WIDE: f32 = 1040.0;
const LOW: f32 = 420.0;
const TALL: f32 = 900.0;
/// What a panel leaves around it in its block (fluent.slint `Fl.pad-x`, `in-block`), and how much of
/// its own width it needs.
const PANEL_PAD: (f32, f32) = (14.0, 10.0);
/// The smallest block; a widget's is as wide as its panel (`Bento::least`).
const LEAST: (i32, i32) = (3, 2);
/// Editing: a row of the buttons that add a block, and the heading over them.
const ADD_ROW: f32 = 40.0;
const ADD_HEAD: f32 = 28.0;
/// And the arrangements, a row of cards.
const STYLE_H: f32 = 52.0;

const PENCIL: &str = "M4 20h4L19.5 8.5l-4-4L4 16z M13 7l4 4";
const UNDO: &str = "M4 12a8 8 0 1 0 2.3-5.6M4 4v4h4";

/// Start's own lists: (kind, en, es, icon, the size one is added with).
const OWN: [(&str, &str, &str, &str, (i32, i32)); 5] = [
    ("pins", "Pinned", "Fijadas", icon::PIN, (6, 5)),
    ("used", "Most used", "Más usadas", "M12 3.5l2.6 5.4 5.9.8-4.3 4.1 1 5.9-5.2-2.8-5.2 2.8 1-5.9L3.5 9.7l5.9-.8z", (4, 5)),
    ("files", "Recent files", "Archivos recientes", "M7.5 3H14l5 5v11.5a1.5 1.5 0 0 1-1.5 1.5h-10A1.5 1.5 0 0 1 6 19.5v-15A1.5 1.5 0 0 1 7.5 3z M14 3v5h5", (4, 5)),
    ("apps", "All apps", "Todas las apps", icon::APPS, (4, 7)),
    ("places", "Folders", "Carpetas", icon::FOLDER, (3, 5)),
];
/// The widgets offered to everyone; another one with a panel, once it's on the bar.
const OFFERED: [&str; 13] = ["clock", "media", "weather", "agenda", "system", "ai", "sound", "display", "network", "bluetooth", "battery", "peripherals", "clipboard"];

/// What kind `kind` is called and its icon (None: nothing Start knows).
fn about(kind: &str, es: bool) -> Option<(&'static str, &'static str)> {
    let t = crate::lang::tr(es);
    let own = OWN.iter().find(|o| o.0 == kind).map(|o| (t(o.1, o.2), o.3));
    own.or_else(|| widgets::widget_type(kind).map(|w| (t(w.en, w.es), w.icon)))
}

fn own(kind: &str) -> bool {
    OWN.iter().any(|o| o.0 == kind)
}

/// The arrangements there are to take, by name (en, es); the first, as it comes.
type Style = (&'static str, &'static str, &'static [(&'static str, i32, i32, i32, i32)]);
const STYLES: [Style; 6] = [
    ("Balanced", "Equilibrado", &[("pins", 0, 0, 8, 5), ("clock", 8, 0, 4, 8), ("weather", 0, 5, 5, 5), ("places", 5, 5, 3, 5), ("media", 8, 8, 4, 5), ("files", 0, 10, 8, 3)]),
    ("Essential", "Esencial", &[("pins", 0, 0, 8, 5), ("clock", 8, 0, 4, 8), ("places", 0, 5, 8, 3)]),
    ("Classic", "Clásico", &[("apps", 0, 0, 4, 11), ("pins", 4, 0, 8, 5), ("files", 4, 5, 5, 6), ("places", 9, 5, 3, 6)]),
    ("Work", "Trabajo", &[("agenda", 0, 0, 4, 8), ("pins", 4, 0, 8, 5), ("files", 4, 5, 4, 8), ("clock", 8, 5, 4, 8), ("clipboard", 0, 8, 4, 5)]),
    ("Leisure", "Ocio", &[("media", 0, 0, 5, 6), ("pins", 5, 0, 7, 5), ("weather", 5, 5, 7, 5), ("sound", 0, 6, 5, 6), ("places", 5, 10, 7, 2)]),
    ("Control", "Control", &[("system", 0, 0, 5, 5), ("pins", 5, 0, 7, 5), ("sound", 0, 5, 4, 6), ("network", 4, 5, 4, 6), ("bluetooth", 8, 5, 4, 6)]),
];

/// The weather has a city to be of.
fn city(s: &Settings) -> bool {
    widgets::guest_inst("weather", s).opts.get("place").is_some_and(|p| p.is_object())
}

/// Arrangement `i`. The weather asks for a city: until there is one, the PC's state in its place.
pub fn style(i: usize, city: bool) -> Vec<StartBlock> {
    STYLES[i].2.iter().map(|&(kind, x, y, w, h)| StartBlock { kind: if kind == "weather" && !city { "system" } else { kind }.into(), x, y, w, h }).collect()
}

/// As it comes.
fn factory(s: &Settings) -> Vec<StartBlock> {
    style(0, city(s))
}

/// The same blocks in the same places, in any order.
fn same(a: &[StartBlock], b: &[StartBlock]) -> bool {
    a.len() == b.len() && a.iter().all(|k| b.contains(k))
}

/// The user's blocks, or as it comes; what the settings say can be anything.
pub(super) fn load(s: &Settings) -> Vec<StartBlock> {
    let mut all: Vec<StartBlock> = Vec::new();
    for b in &s.start_blocks {
        if about(&b.kind, false).is_some() && !all.iter().any(|a| a.kind == b.kind) {
            let w = b.w.clamp(LEAST.0, COLS);
            all.push(StartBlock { w, h: b.h.clamp(LEAST.1, MAX_ROWS), x: b.x.clamp(0, COLS - w), y: b.y.max(0), kind: b.kind.clone() });
        }
    }
    settle(&mut all, None);
    while rows(&all) > MAX_ROWS {
        all.pop();
        settle(&mut all, None);
    }
    if all.is_empty() { factory(s) } else { all }
}

/// How many rows they take.
fn rows(b: &[StartBlock]) -> i32 {
    b.iter().map(|b| b.y + b.h).max().unwrap_or(0)
}

/// Every block as high as those over it let it, from the top. `held`, the one being moved, goes over
/// those whose middle is under its top.
fn settle(b: &mut [StartBlock], held: Option<&str>) {
    let mut order: Vec<usize> = (0..b.len()).collect();
    order.sort_by_key(|&i| (b[i].y, b[i].x));
    if let Some(h) = b.iter().position(|b| Some(b.kind.as_str()) == held) {
        order.retain(|&i| i != h);
        let under = |o: &StartBlock| o.x < b[h].x + b[h].w && b[h].x < o.x + o.w && 2 * o.y + o.h > 2 * b[h].y;
        let at = order.iter().position(|&i| under(&b[i])).unwrap_or(order.len());
        order.insert(at, h);
    }
    let mut low = [0; COLS as usize];
    for i in order {
        let b = &mut b[i];
        let cols = b.x as usize..(b.x + b.w) as usize;
        b.y = low[cols.clone()].iter().copied().max().unwrap_or(0);
        low[cols].fill(b.y + b.h);
    }
}

/// `kind` made as wide as it is: those that were beside it (`right`: where it ended) are narrower
/// rather than under it, if `least` lets them.
fn squeeze(b: &mut [StartBlock], kind: &str, right: i32, least: impl Fn(&str) -> i32) {
    let Some(k) = b.iter().find(|b| b.kind == kind).cloned() else { return };
    for o in b.iter_mut().filter(|o| o.kind != kind && o.x >= right && o.x < k.x + k.w && o.y < k.y + k.h && k.y < o.y + o.h) {
        let cut = k.x + k.w - o.x;
        if o.w - cut >= least(&o.kind) {
            (o.x, o.w) = (o.x + cut, o.w - cut);
        }
    }
}

/// How many cells of `step` px `v` takes.
fn cells(v: f32, step: f32) -> i32 {
    ((v + B_GAP) / step - 0.1).ceil() as i32
}

/// `b` with another one of `kind`, `w` × `h`, as high as there's room for it. None: there is none.
fn with(b: &[StartBlock], kind: &str, (w, h): (i32, i32)) -> Option<Vec<StartBlock>> {
    let over = |x: i32| b.iter().filter(|b| b.x < x + w && x < b.x + b.w).map(|b| b.y + b.h).max().unwrap_or(0);
    let x = (0..=COLS - w).min_by_key(|&x| (over(x), x))?;
    let mut all = b.to_vec();
    all.push(StartBlock { kind: kind.into(), x, y: over(x), w, h });
    (rows(&all) <= MAX_ROWS).then_some(all)
}

/// The size (cells) a new block of `kind` takes: a widget's, its panel's; the columns `px` apart.
fn size(kind: &str, s: &Settings, px: f32) -> (i32, i32) {
    if let Some(o) = OWN.iter().find(|o| o.0 == kind) {
        return o.4;
    }
    let panel = Sample::new(&widgets::guest_inst(kind, s), s, widgets::scale(s)).and_then(|x| x.panel());
    let Some(p) = panel else { return (4, 3) };
    (cells(p.w + 2.0 * PANEL_PAD.0, px).clamp(LEAST.0, COLS), cells(p.h + 2.0 * PANEL_PAD.1, ROW).clamp(LEAST.1, 10))
}

/// What a button of it does.
#[derive(Clone, PartialEq, Debug)]
pub(super) enum Act {
    Edit,
    Done,
    /// Back to how it was before taking an arrangement.
    Undo,
    /// `STYLES`' one, and whether it's the one there is.
    Style(usize, bool),
    Add(String),
}

/// One of them: what it does, its text and icon, and how wide it is.
pub(super) type Btn = (Act, String, &'static str, f32);

/// The blocks and what goes on with them while Start is open.
#[derive(Default)]
pub(super) struct Bento {
    pub(super) blocks: Vec<StartBlock>,
    /// Being edited.
    pub(super) edit: Option<Edit>,
    /// Where the box stands in the room for it at its tallest: 0 the top, 1 the bottom.
    pub(super) sit: f32,
    /// When it last opened or changed: it glides from there.
    pub(super) moved: Option<Instant>,
    model: Rc<VecModel<BentoBlock>>,
    tiles: HashMap<String, Rc<VecModel<StartTile>>>,
    /// What the widgets' panels hold, how far each is scrolled, when it came, how wide it is by itself.
    panels: HashMap<String, (Option<PopView>, f32, i64, f32)>,
    /// The rows of a list of tiles scrolled past.
    skip: HashMap<String, usize>,
    /// How often a panel that moves by itself wants to be drawn.
    pub(super) fps: Option<u32>,
    /// The panel under the pointer, and the one a button went down on.
    over: Option<String>,
    grab: Option<String>,
    /// Their input, for the registry (`Start::panels`).
    input: Vec<(String, WIn)>,
    acts: Rc<std::cell::RefCell<Vec<(SharedString, SharedString, f32)>>>,
}

#[derive(Default)]
pub(super) struct Edit {
    /// As they were when it began, and before taking an arrangement.
    was: Vec<StartBlock>,
    undo: Option<Vec<StartBlock>>,
    drag: Option<Drag>,
}

/// A block being dragged (or its corner): from where, its place then and now (px), the blocks then
/// and how far apart the rows were: they may close up meanwhile.
struct Drag {
    kind: String,
    corner: bool,
    from: (f32, f32),
    rect: [f32; 4],
    now: [f32; 4],
    base: Vec<StartBlock>,
    pitch: f32,
}

/// Where a block is, and what of Start's is in it.
#[derive(Clone, Debug, Default)]
pub(super) struct Laid {
    pub(super) rect: [f32; 4],
    /// Its tiles, in `Cells::tiles`.
    tiles: std::ops::Range<usize>,
    /// Their rows: scrolled past, that fit, there are.
    rows: (usize, usize, usize),
    /// Its folders: how many of them, each one's place.
    spots: Vec<[f32; 4]>,
}

/// The room for a panel's content in its block.
fn inner(l: &Laid) -> (f32, f32) {
    (l.rect[2] - 2.0 * PANEL_PAD.0, l.rect[3] - 2.0 * PANEL_PAD.1)
}

/// What `arrange` puts in the box besides `Cells`' usual.
#[derive(Clone, Debug, Default)]
pub(super) struct Grid {
    pub(super) laid: Vec<Laid>,
    pub(super) buttons: Vec<(Act, BentoSpot)>,
    ghost: [f32; 4],
    /// The headings over the arrangements and over the blocks there are to add.
    style_y: f32,
    add_y: f32,
    /// How far apart the columns and the rows are.
    pitch: (f32, f32),
}

/// The box's measures, with `w` × `h` of room for it.
pub(super) fn room(w: f32, h: f32) -> (f32, f32) {
    (w.min(WIDE), h.clamp(300.0, TALL))
}

/// Lays the blocks out (`g`: as `Geo::of` made it) with `btns`, its buttons: the ones on top first,
/// then those that add a block. The box is as tall as them, and while they're edited at its tallest.
pub(super) fn arrange(g: &Geo, show: Show, l: &Lists, more_w: f32, b: &Bento, btns: Vec<Btn>) -> (Geo, Cells, Grid) {
    let (mut g, mut c, mut out) = (*g, Cells::default(), Grid::default());
    let editing = b.edit.is_some();
    let spot = |x: f32, y: f32, w: f32, h: f32, b: &Btn| BentoSpot { x, y, w, h, label: b.1.as_str().into(), icon: b.2.into(), main: b.0 == Act::Done, ..Default::default() };
    // On top, from the right: power (not while editing) and its own buttons.
    let (adds, tops): (Vec<Btn>, Vec<Btn>) = btns.into_iter().partition(|b| matches!(b.0, Act::Add(_)));
    let (styles, tops): (Vec<Btn>, Vec<Btn>) = tops.into_iter().partition(|b| matches!(b.0, Act::Style(..)));
    let mut x = if editing { g.w - B_PAD } else { g.power_x - 4.0 };
    for t in tops.iter().rev() {
        x -= t.3;
        out.buttons.insert(0, (t.0.clone(), spot(x, 12.0, t.3, 36.0, t)));
        x -= 8.0;
    }
    if !editing {
        if show != Show::Found {
            c.controls.push((Hot::More, [x - more_w, 15.0, more_w, 30.0]));
        }
        // The same place with and without it: the field doesn't move as one types.
        g.search[2] = x - more_w - 8.0 - g.search[0];
    }
    // Those that add one, in rows at the bottom.
    let mut line = 0;
    x = B_PAD + 8.0;
    let mut chips = Vec::new();
    for a in &adds {
        if x + a.3 > g.w - B_PAD {
            (x, line) = (B_PAD + 8.0, line + 1);
        }
        chips.push((x, line as f32 * ADD_ROW, a));
        x += a.3 + 8.0;
    }
    // The arrangements over them, lower where there isn't much room.
    let style_h = if g.tall < 760.0 { 40.0 } else { STYLE_H };
    let over = if styles.is_empty() { 0.0 } else { ADD_HEAD + style_h + 8.0 };
    let foot = over + if adds.is_empty() { 0.0 } else { ADD_HEAD + (line + 1) as f32 * ADD_ROW };
    // The grid.
    let px = (g.w - 2.0 * B_PAD + B_GAP) / COLS as f32;
    let high = g.tall - G_TOP - B_PAD - foot + B_GAP;
    let drag = b.edit.as_ref().and_then(|e| e.drag.as_ref());
    let py = (high / rows(&b.blocks).max(1) as f32).min(ROW);
    out.pitch = (px, py);
    g.h = if editing { g.tall } else { (G_TOP + rows(&b.blocks) as f32 * py - B_GAP + B_PAD).clamp(LOW.min(g.tall), g.tall) };
    out.style_y = g.h - B_PAD - foot + 4.0;
    out.add_y = out.style_y + over;
    let w = (g.w - 2.0 * B_PAD - 16.0 + 8.0) / styles.len().max(1) as f32;
    for (i, b) in styles.iter().enumerate() {
        let Act::Style(k, on) = b.0 else { continue };
        let high = STYLES[k].2.iter().map(|s| s.2 + s.4).max().unwrap_or(1) as f32;
        let map: Vec<BentoCell> = STYLES[k].2.iter().map(|s| BentoCell { x: s.1 as f32 / COLS as f32, y: s.2 as f32 / high, w: s.3 as f32 / COLS as f32, h: s.4 as f32 / high }).collect();
        let at = spot(B_PAD + 8.0 + i as f32 * w, out.style_y + ADD_HEAD - 4.0, w - 8.0, style_h, b);
        out.buttons.push((b.0.clone(), BentoSpot { map: ModelRc::new(VecModel::from(map)), on, ..at }));
    }
    out.buttons.extend(chips.into_iter().map(|(x, y, a)| (a.0.clone(), spot(x, out.add_y + ADD_HEAD + y - 4.0, a.3, 32.0, a))));
    (g.cols, g.rows, g.cell_h, g.icon) = (1, 0, C_ROW, 28.0);
    if show != Show::Home {
        let (w, h) = (g.w - 2.0 * B_PAD, g.h - G_TOP - B_PAD);
        c.cards.push([B_PAD, G_TOP, w, h]);
        g.cols = if show == Show::All { (w / 230.0).floor().max(1.0) as usize } else { 1 };
        (g.list_x, g.list_y, g.cell_w) = (B_PAD + 8.0, G_TOP + 8.0, (w - 20.0) / g.cols as f32);
        g.rows = ((h - 16.0) / C_ROW).floor() as usize;
    } else {
        let place = |b: &StartBlock| [B_PAD + b.x as f32 * px, G_TOP + b.y as f32 * py, b.w as f32 * px - B_GAP, b.h as f32 * py - B_GAP];
        for k in &b.blocks {
            let held = drag.filter(|d| d.kind == k.kind);
            let r @ [x, y, w, h] = held.map_or_else(|| place(k), |d| d.now);
            if held.is_some() {
                out.ghost = place(k);
            }
            let from = c.tiles.len();
            let mut lines = (0, 0, 0);
            let mut put = |mut items: &[Prog], cols: f32, h1: f32| {
                let cols = cols.max(1.0);
                let (fit, all) = (((h - B_HEAD - 2.0) / h1).floor() as usize, items.len().div_ceil(cols as usize));
                let skip = b.skip.get(&k.kind).map_or(0, |s| (*s).min(all.saturating_sub(fit)));
                (lines, items) = ((skip, fit, all), &items[skip * cols as usize..]);
                let g = TileGeo { x: x + 12.0, y: y + 4.0, cols: cols as usize, w: (w - 24.0) / cols, h: h1, gap: 0.0, head: B_HEAD - 6.0, bottom: y + h - 4.0, most: 0 };
                c.tiles.extend(tile_cells(&g, items, &[], "-", "").0);
            };
            let mut spots = Vec::new();
            match k.kind.as_str() {
                // Nothing pinned: the most used, rather than an empty block.
                "pins" => put(if l.pins.is_empty() { l.freq } else { l.pins }, ((w - 24.0) / 96.0).floor(), 84.0),
                "used" => {
                    let pinned = b.blocks.iter().any(|b| b.kind == "pins");
                    let used: Vec<Prog> = l.freq.iter().filter(|f| !pinned || !l.pins.iter().any(|p| p.key.eq_ignore_ascii_case(&f.key))).cloned().collect();
                    if w > 1.4 * h { put(&used, ((w - 24.0) / 96.0).floor(), 84.0) } else { put(&used, (w / 300.0).floor(), B_ROW) }
                }
                "files" => put(l.files, (w / 300.0).floor(), B_ROW),
                "apps" => {
                    (g.list_x, g.list_y, g.cell_w, g.cell_h, g.icon) = (x + 8.0, y + B_HEAD, w - 22.0, G_ROW, 24.0);
                    g.rows = ((h - B_HEAD - 6.0) / G_ROW).floor().max(1.0) as usize;
                }
                "places" => {
                    let cols = ((w - 16.0) / 170.0).floor().max(1.0);
                    let lines = ((h - 12.0) / G_SUB_ROW).floor().max(1.0);
                    let (sw, n) = ((w - 16.0) / cols, G_PLACES.len().min((cols * lines) as usize));
                    let top = (h - (n as f32 / cols).ceil() * G_SUB_ROW) / 2.0;
                    spots = (0..n).map(|i| [8.0 + (i as f32 % cols) * sw, top + (i as f32 / cols).floor() * G_SUB_ROW, sw, G_SUB_ROW]).collect();
                }
                _ => {}
            }
            if !editing {
                c.controls.extend(spots.iter().enumerate().map(|(i, s)| (Hot::Rail(i), [x + s[0], y + s[1], s[2], s[3]])));
            }
            out.laid.push(Laid { rect: r, tiles: from..c.tiles.len(), rows: lines, spots });
        }
    }
    c.controls.extend(out.buttons.iter().enumerate().map(|(i, (_, s))| (Hot::Btn(i), [s.x, s.y, s.w, s.h])));
    if editing {
        // A block's × and corner before it: they're over it.
        for (i, l) in out.laid.iter().enumerate() {
            let [x, y, w, h] = l.rect;
            c.controls.push((Hot::Drop(i), [x + w - 34.0, y + 2.0, 32.0, 32.0]));
            c.controls.push((Hot::Size(i), [x + w - 32.0, y + h - 32.0, 32.0, 32.0]));
        }
        c.controls.extend(out.laid.iter().enumerate().map(|(i, l)| (Hot::Block(i), l.rect)));
    } else {
        c.controls.push((Hot::User, [g.user[0] - 4.0, g.user[1] - 2.0, 46.0 + g.user[2], 34.0]));
        c.controls.push((Hot::Arrow, [g.power_x, g.power_y, 36.0, 36.0]));
    }
    (g, c, out)
}

impl Bento {
    pub(super) fn new(ui: &StartUi, blocks: Vec<StartBlock>, sit: f32) -> Bento {
        let me = Bento { blocks, sit, moved: Some(Instant::now()), ..Default::default() };
        ui.set_blocks(ModelRc::from(me.model.clone()));
        ui.set_editing(false);
        let q = me.acts.clone();
        ui.on_panel_action(move |kind, id, v| q.borrow_mut().push((kind, id, v)));
        me
    }

    /// The buttons there are now.
    pub(super) fn btns(&self, es: bool) -> Vec<Btn> {
        let t = crate::lang::tr(es);
        let Some(e) = &self.edit else { return vec![(Act::Edit, String::new(), PENCIL, 36.0)] };
        let btn = |act: Act, text: &str, icon| {
            let w = 32.0 + widgets::text_w(text, 13.0, 400).ceil() + 14.0;
            (act, text.to_string(), icon, w)
        };
        let s = settings::get();
        let mut out: Vec<Btn> = e.undo.iter().map(|_| btn(Act::Undo, t("Undo", "Deshacer"), UNDO)).collect();
        out.push(btn(Act::Done, t("Done", "Listo"), icon::CHECK));
        let city = city(&s);
        out.extend(STYLES.iter().enumerate().map(|(i, st)| (Act::Style(i, same(&style(i, city), &self.blocks)), t(st.0, st.1).to_string(), "", 0.0)));
        let bar = s.widgets.iter().map(|w| w.kind.as_str()).filter(|k| quick::has_panel(k) && !OFFERED.contains(k));
        let mut kinds: Vec<&str> = OWN.iter().map(|o| o.0).chain(OFFERED).collect();
        bar.for_each(|k| if !kinds.contains(&k) { kinds.push(k) });
        out.extend(kinds.into_iter().filter(|k| !self.blocks.iter().any(|b| b.kind == *k)).filter_map(|k| about(k, es).map(|(name, icon)| btn(Act::Add(k.into()), name, icon))));
        out
    }

    /// The widgets' panels there are.
    fn kinds(&self) -> Vec<&str> {
        self.blocks.iter().map(|b| b.kind.as_str()).filter(|k| !own(k)).collect()
    }

    /// The fewest columns, `px` apart, a block of `kind` can take.
    fn least(&self, kind: &str, px: f32) -> i32 {
        self.panels.get(kind).filter(|p| p.0.is_some()).map_or(LEAST.0, |p| cells(p.3 * widgets::TIGHT + 2.0 * PANEL_PAD.0, px).clamp(LEAST.0, COLS))
    }

    /// The furthest the panel of block `i` scrolls.
    fn slack(&self, i: usize, laid: &Laid) -> f32 {
        let high = self.panels.get(&self.blocks[i].kind).and_then(|p| p.0.as_ref()).map_or(0.0, |p| p.h + 2.0 * PANEL_PAD.1);
        (high - laid.rect[3]).max(0.0)
    }
}

impl Open {
    /// The widget's block under box point (x, y), and the point on its panel (its content box).
    fn panel_at(&self, x: f32, y: f32, only: Option<&str>) -> Option<(usize, f32, f32)> {
        let b = &self.bento;
        (0..b.blocks.len().min(self.grid.laid.len())).find_map(|i| {
            let (kind, [bx, by, bw, bh]) = (b.blocks[i].kind.as_str(), self.grid.laid[i].rect);
            let inside = x >= bx && x < bx + bw && y >= by && y < by + bh;
            let (Some(p), off, ..) = b.panels.get(kind)? else { return None };
            let hit = only.map_or(inside, |o| o == kind);
            // As bento.slint puts it.
            let (w, h) = (p.w + 2.0 * PANEL_PAD.0, p.h + 2.0 * PANEL_PAD.1);
            hit.then(|| (i, x - bx - (bw - w) / 2.0 - PANEL_PAD.0, y - by - ((bh - h) / 2.0).max(0.0) + off - PANEL_PAD.1))
        })
    }

    /// The blocks onto bento.slint: where each is and what it holds. `when`: a file's time.
    pub(super) fn blocks(&mut self, apps: &mut Apps, pinned: bool, when: &dyn Fn(&str) -> SharedString) {
        let (es, scale) = (self.es, self.scale);
        let t = crate::lang::tr(es);
        let b = &mut self.bento;
        let drag = b.edit.as_ref().and_then(|e| e.drag.as_ref());
        let mut new = Vec::new();
        for (k, l) in b.blocks.iter().zip(&self.grid.laid) {
            let [x, y, w, h] = l.rect;
            let tiles: Vec<StartTile> = self.cells.tiles[l.tiles.clone()].iter().map(|c| {
                let px = if c.w > 2.0 * c.h { 24.0 } else { 32.0 };
                StartTile { x: c.x - x, y: c.y - y, w: c.w, h: c.h, label: c.name.as_str().into(), sub: if k.kind == "files" { when(&c.key) } else { Default::default() }, img: apps.icon_at(&c.key, (px * scale).round() as u32), ..Default::default() }
            }).collect();
            let shown = b.tiles.entry(k.kind.clone()).or_default();
            // The same rows while they're as many: they glide to their place.
            if shown.row_count() != tiles.len() {
                shown.set_vec(tiles);
            } else {
                tiles.into_iter().enumerate().filter(|(i, t)| shown.row_data(*i).as_ref() != Some(t)).for_each(|(i, t)| shown.set_row_data(i, t));
            }
            let spots: Vec<BentoSpot> = l.spots.iter().zip(&G_PLACES).map(|(s, p)| BentoSpot { x: s[0], y: s[1], w: s[2], h: s[3], label: t(p.0, p.1).into(), icon: p.2.into(), ..Default::default() }).collect();
            // Scrolled: what the bar at its side is of.
            let (skip, fit, all) = l.rows;
            let long = if fit > 0 && all > fit { h * all as f32 / fit as f32 } else { 0.0 };
            let (pv, off, at) = b.panels.get(&k.kind).map_or((None, 0.0, 0), |p| (p.0.as_ref(), p.1, p.2));
            let list = k.kind == "apps";
            let empty = pv.is_none() && !list && spots.is_empty() && shown.row_count() == 0;
            let (name, glyph) = about(&k.kind, es).unwrap_or_default();
            let title = match k.kind.as_str() {
                "pins" if empty && !pinned => t("Nothing pinned yet. Right-click an app and choose Pin to Start.", "Aún no hay nada anclado. Haz clic derecho en una app y elige Anclar a Inicio."),
                "pins" if !pinned => t("Most used", "Más usadas"),
                "places" => "",
                _ if pv.is_some() => "",
                _ => name,
            };
            new.push(BentoBlock {
                kind: k.kind.as_str().into(),
                x, y, w, h,
                held: drag.is_some_and(|d| d.kind == k.kind),
                title: title.into(),
                icon: if empty { glyph } else { "" }.into(),
                tiles: ModelRc::from(shown.clone()),
                first: l.tiles.start as i32,
                spots: ModelRc::new(VecModel::from(spots)),
                list,
                panel: pv.is_some(),
                d: pv.map(|p| p.d.clone()).unwrap_or_default(),
                pw: pv.map_or(0.0, |p| p.w + 2.0 * PANEL_PAD.0),
                ph: pv.map_or(long, |p| p.h + 2.0 * PANEL_PAD.1),
                off: if long > 0.0 { long * skip as f32 / all as f32 } else { off },
                clock_at: at,
            });
        }
        // Each keeps its element, to glide; the one picked up goes last, over the others.
        let kinds = |m: &VecModel<BentoBlock>| m.iter().map(|b| b.kind).collect::<Vec<_>>();
        for i in (0..b.model.row_count()).rev() {
            if !new.iter().any(|n| n.kind == b.model.row_data(i).unwrap().kind) {
                b.model.remove(i);
            }
        }
        if let Some((last, i)) = new.last().and_then(|n| Some((n.clone(), kinds(&b.model).iter().position(|k| *k == n.kind)?))).filter(|(_, i)| i + 1 < b.model.row_count()) {
            b.model.remove(i);
            b.model.push(last);
        }
        for (i, n) in new.into_iter().enumerate() {
            match kinds(&b.model).iter().position(|k| *k == n.kind) {
                Some(j) if j == i => {
                    // (Its folders are a new model each time: only told when it changes.)
                    let old = b.model.row_data(i).unwrap();
                    let same = old.spots.iter().eq(n.spots.iter());
                    let n = if same { BentoBlock { spots: old.spots.clone(), ..n } } else { n };
                    if n != old {
                        b.model.set_row_data(i, n);
                    }
                }
                Some(j) => {
                    b.model.remove(j);
                    b.model.insert(i, n);
                }
                None => b.model.insert(i, n),
            }
        }
    }

    /// Its buttons and what goes with editing, onto start.slint (`Start::lay`).
    pub(super) fn bento_chrome(&self) {
        let (ui, t, d) = (&self.ui, crate::lang::tr(self.es), &self.grid);
        let editing = self.bento.edit.is_some();
        ui.set_editing(editing);
        ui.set_buttons(ModelRc::new(VecModel::from(d.buttons.iter().map(|b| b.1.clone()).collect::<Vec<_>>())));
        ui.set_edit_note(t("Drag a block to move it, or its corner to resize it.", "Arrastra un bloque para moverlo, o su esquina para cambiar su tamaño.").into());
        let any = d.buttons.iter().any(|b| matches!(b.0, Act::Add(_)));
        ui.set_edit_add(if any { t("Add a block", "Añadir un bloque") } else { "" }.into());
        ui.set_edit_add_y(d.add_y);
        ui.set_edit_styles(t("Templates", "Plantillas").into());
        ui.set_edit_styles_y(d.style_y);
        let [x, y, w, h] = d.ghost;
        ui.set_ghost(BentoSpot { x, y, w, h, ..Default::default() });
        ui.set_search_w(self.g.search[2]);
    }

    /// What of it is under the pointer, onto start.slint.
    pub(super) fn bento_lit(&self) {
        let lit = |f: fn(Hot) -> Option<usize>| self.hot.and_then(f).map_or(-1, |i| i as i32);
        self.ui.set_button_lit(lit(|h| if let Hot::Btn(i) = h { Some(i) } else { None }));
        self.ui.set_block_lit(lit(|h| if let Hot::Block(i) | Hot::Drop(i) | Hot::Size(i) = h { Some(i) } else { None }));
        self.ui.set_drop_lit(lit(|h| if let Hot::Drop(i) = h { Some(i) } else { None }));
        self.ui.set_size_lit(lit(|h| if let Hot::Size(i) = h { Some(i) } else { None }));
    }

    /// The pointer at `p` with a block (or its corner) held: where it would go, if there's room.
    pub(super) fn drag(&mut self, p: (f32, f32)) {
        let (w, h) = (self.g.w, self.g.h);
        let b = &mut self.bento;
        let px = self.grid.pitch.0;
        let least: Vec<(String, i32)> = b.blocks.iter().map(|k| (k.kind.clone(), b.least(&k.kind, px))).collect();
        let least = |kind: &str| least.iter().find(|l| l.0 == kind).map_or(LEAST.0, |l| l.1);
        let Some(d) = b.edit.as_mut().and_then(|e| e.drag.as_mut()) else { return };
        let (dx, dy, [x, y, bw, bh], py) = (p.0 - d.from.0, p.1 - d.from.1, d.rect, d.pitch);
        let mut to = d.base.clone();
        let Some(k) = to.iter_mut().find(|k| k.kind == d.kind) else { return };
        let cells = |v: f32, step: f32| (v / step).round() as i32;
        if d.corner {
            // (One that was narrower, on a wider screen, can stay so.)
            let (min, right) = (least(&d.kind).min(k.w), k.x + k.w);
            d.now = [x, y, (bw + dx).clamp((min as f32 * px - B_GAP).min(bw), w - B_PAD - x), (bh + dy).clamp(LEAST.1 as f32 * py - B_GAP, (h - B_PAD - y).max(bh))];
            (k.w, k.h) = (cells(d.now[2] + B_GAP, px).clamp(min, COLS - k.x), cells(d.now[3] + B_GAP, py).max(LEAST.1));
            squeeze(&mut to, &d.kind, right, least);
        } else {
            d.now = [(x + dx).clamp(B_PAD, w - B_PAD - bw), (y + dy).clamp(G_TOP, (h - B_PAD - bh).max(G_TOP)), bw, bh];
            (k.x, k.y) = (cells(d.now[0] - B_PAD, px).clamp(0, COLS - k.w), cells(d.now[1] - G_TOP, py).max(0));
        }
        settle(&mut to, Some(&d.kind));
        if rows(&to) <= MAX_ROWS {
            b.blocks = to;
        }
    }
}

impl Start {
    /// Laid out and drawn again: a block moved, came or went.
    fn blocks_changed(&mut self, apps: &mut Apps) {
        if let Some(o) = &mut self.open {
            o.bento.moved = Some(Instant::now());
        }
        self.lay();
        self.relist();
        self.rows(apps);
    }

    /// Other blocks on the open menu, not kept: the announcement's (settings_app/show.rs).
    pub fn restyle(&mut self, blocks: Vec<StartBlock>, apps: &mut Apps) {
        if let Some(o) = &mut self.open {
            o.bento.blocks = blocks;
            self.blocks_changed(apps);
        }
    }

    /// A button of it (`Grid::buttons`).
    fn blocks_press(&mut self, i: usize) {
        let Some(o) = &mut self.open else { return };
        let Some((act, _)) = o.grid.buttons.get(i).cloned() else { return };
        let px = o.grid.pitch.0;
        let b = &mut o.bento;
        match (act, &mut b.edit) {
            (Act::Edit, _) => {
                (o.sub, b.over, b.grab) = (false, None, None);
                b.input.extend(b.blocks.iter().filter(|k| !own(&k.kind)).map(|k| (k.kind.clone(), WIn::Leave)));
                b.edit = Some(Edit { was: b.blocks.clone(), ..Default::default() });
            }
            (Act::Done, _) => self.blocks_done(),
            (Act::Undo, Some(e)) => b.blocks = e.undo.take().unwrap_or_else(|| b.blocks.clone()),
            (Act::Style(i, false), Some(e)) => {
                // One after another: back to the user's own.
                let was = std::mem::replace(&mut b.blocks, style(i, city(&settings::get())));
                e.undo.get_or_insert(was);
            }
            (Act::Add(kind), Some(e)) => {
                if let Some(all) = with(&b.blocks, &kind, size(&kind, &settings::get(), px)) {
                    (b.blocks, e.undo) = (all, None);
                }
            }
            _ => {}
        }
        self.bento_hot();
    }

    /// Nothing is marked: what was isn't there any more.
    fn bento_hot(&mut self) {
        if let Some(o) = &mut self.open {
            (o.hot, o.picked) = (None, false);
        }
    }

    /// Editing is over: what changed is saved.
    pub(super) fn blocks_done(&mut self) {
        let Some(o) = &mut self.open else { return };
        let Some(e) = o.bento.edit.take() else { return };
        let mut now = o.bento.blocks.clone();
        now.sort_by_key(|b| (b.y, b.x));
        if now.iter().any(|b| !e.was.contains(b)) || now.len() != e.was.len() {
            // As it comes: nothing of the user's to keep, and it follows what comes later.
            let saved = if same(&factory(&settings::get()), &now) { Vec::new() } else { now };
            if let Err(err) = settings::update(|s| s.start_blocks = saved) {
                eprintln!("settings.json: {err}");
            }
        }
    }

    /// Input that is the blocks': all of it while they're edited, else what's on a widget's panel.
    /// True: it isn't for the rest of Start.
    pub(super) fn blocks_msg(&mut self, m: Msg, apps: &mut Apps) -> bool {
        let Some(o) = &mut self.open else { return false };
        if o.bento.edit.is_some() {
            return self.edit_msg(m, apps);
        }
        if !o.home() || o.ctx {
            return false;
        }
        let (Msg::Move(wx, wy) | Msg::Down(_, wx, wy) | Msg::Up(_, wx, wy) | Msg::Wheel(_, wx, wy)) = m else {
            if matches!(m, Msg::Leave) {
                let b = &mut o.bento;
                b.input.extend(b.over.take().map(|k| (k, WIn::Leave)));
            }
            if matches!(m, Msg::Key(k) if k == VK_RETURN.0 as u32)
                && let Some(Hot::Btn(i)) = o.hot
            {
                self.blocks_press(i);
                self.blocks_changed(apps);
                return true;
            }
            return false;
        };
        let (x, y) = o.at(wx, wy);
        if let (Msg::Up(Button::Left, ..), Some(Hot::Btn(i)), None) = (m, o.hot_at(wx, wy), &o.bento.grab) {
            self.blocks_press(i);
            self.blocks_changed(apps);
            return true;
        }
        // Power's menu over a panel: it isn't the panel's.
        let on = if o.sub && o.g.tsub_hit(x, y).is_some() { None } else { o.panel_at(x, y, o.bento.grab.as_deref()) };
        let kind = on.map(|(i, ..)| o.bento.blocks[i].kind.clone());
        if o.bento.over != kind {
            let was = std::mem::replace(&mut o.bento.over, kind.clone());
            o.bento.input.extend(was.map(|k| (k, WIn::Leave)));
        }
        let (Some((i, px, py)), Some(kind)) = (on, kind) else {
            let more = |l: &&Laid| l.rows.2 > l.rows.1 && x >= l.rect[0] && x < l.rect[0] + l.rect[2] && y >= l.rect[1] && y < l.rect[1] + l.rect[3];
            if let (Msg::Wheel(d, ..), Some(i)) = (m, o.grid.laid.iter().position(|l| more(&l))) {
                let (skip, fit, all) = o.grid.laid[i].rows;
                let to = if d > 0 { skip.saturating_sub(1) } else { (skip + 1).min(all - fit) };
                o.bento.skip.insert(o.bento.blocks[i].kind.clone(), to);
                self.lay();
                self.rows(apps);
                return true;
            }
            // The wheel is the list's over the list only.
            return matches!(m, Msg::Wheel(..)) && !(x >= o.g.list_x && x < o.g.list_x + o.g.cell_w && y >= o.g.list_y && y < o.g.list_y + o.g.rows as f32 * o.g.cell_h);
        };
        let ev = match m {
            Msg::Move(..) => WIn::Move(px, py),
            Msg::Down(b, ..) => {
                o.bento.grab = Some(kind.clone());
                WIn::Down(b, px, py)
            }
            Msg::Up(b, ..) => {
                o.bento.grab = None;
                WIn::Up(b, px, py)
            }
            Msg::Wheel(d, ..) => {
                let max = o.bento.slack(i, &o.grid.laid[i]);
                if max > 0.0 {
                    if let Some(p) = o.bento.panels.get_mut(&kind) {
                        p.1 = (p.1 - d as f32 / 120.0 * ROW).clamp(0.0, max);
                    }
                    self.rows(apps);
                    return true;
                }
                WIn::Wheel(d, px, py)
            }
            _ => return false,
        };
        o.bento.input.push((kind, ev));
        matches!(m, Msg::Wheel(..))
    }

    /// Input while they're edited. A click elsewhere closes Start as always (what was done is kept).
    fn edit_msg(&mut self, m: Msg, apps: &mut Apps) -> bool {
        let Some(o) = &mut self.open else { return false };
        match m {
            Msg::Move(x, y) => {
                let p = o.at(x, y);
                if o.bento.edit.as_ref().is_some_and(|e| e.drag.is_some()) {
                    o.drag(p);
                    self.blocks_changed(apps);
                } else {
                    o.hot = o.hot_at(x, y);
                    o.sync(apps);
                }
            }
            Msg::Leave => {
                o.hot = None;
                o.sync(apps);
            }
            Msg::Down(b, x, y) => {
                let p = o.at(x, y);
                if !o.on_box(p.0, p.1) {
                    return false;
                }
                let (i, corner) = match o.hot_at(x, y) {
                    Some(Hot::Block(i)) => (i, false),
                    Some(Hot::Size(i)) => (i, true),
                    _ => return true,
                };
                if b == Button::Left {
                    let (rect, pitch) = (o.grid.laid[i].rect, o.grid.pitch.1);
                    // Last: over the others.
                    let k = o.bento.blocks.remove(i);
                    let kind = k.kind.clone();
                    o.bento.blocks.push(k);
                    let base = o.bento.blocks.clone();
                    if let Some(e) = &mut o.bento.edit {
                        e.drag = Some(Drag { kind, corner, from: p, rect, now: rect, base, pitch });
                    }
                    o.hot = Some(Hot::Block(o.bento.blocks.len() - 1));
                    self.blocks_changed(apps);
                }
            }
            Msg::Up(Button::Left, x, y) => {
                let Some(e) = &mut o.bento.edit else { return true };
                if let Some(d) = e.drag.take() {
                    if d.base != o.bento.blocks {
                        e.undo = None;
                    }
                } else {
                    match o.hot_at(x, y) {
                        Some(Hot::Drop(i)) => self.drop_block(i),
                        Some(Hot::Btn(i)) => self.blocks_press(i),
                        _ => return true,
                    }
                }
                self.blocks_changed(apps);
                if let Some(o) = &mut self.open {
                    o.hot = o.hot_at(x, y);
                    o.sync(apps);
                }
            }
            Msg::Key(k) => {
                self.edit_key(VIRTUAL_KEY(k as u16));
                self.blocks_changed(apps);
            }
            Msg::Deactivate => return false,
            _ => {}
        }
        true
    }

    /// A key while they're edited (the module's doc).
    fn edit_key(&mut self, k: VIRTUAL_KEY) {
        let held = |v: VIRTUAL_KEY| unsafe { GetKeyState(v.0 as i32) < 0 };
        self.edit_with(k, held(VK_CONTROL), held(VK_SHIFT));
    }

    fn edit_with(&mut self, k: VIRTUAL_KEY, ctrl: bool, shift: bool) {
        let Some(o) = &mut self.open else { return };
        let arrow = [VK_LEFT, VK_RIGHT, VK_UP, VK_DOWN].contains(&k);
        match (k, o.hot) {
            (VK_ESCAPE, _) => self.blocks_done(),
            (VK_RETURN, Some(Hot::Btn(i))) => self.blocks_press(i),
            (VK_DELETE, Some(Hot::Block(i))) => self.drop_block(i),
            (_, Some(Hot::Block(i))) if arrow && (ctrl || shift) => {
                let mut to = o.bento.blocks.clone();
                let kind = to[i].kind.clone();
                let least = |k: &str| o.bento.least(k, o.grid.pitch.0);
                let (dx, dy) = match k {
                    VK_LEFT => (-1, 0),
                    VK_RIGHT => (1, 0),
                    VK_UP => (0, -1),
                    _ => (0, 1),
                };
                if shift {
                    let b = &mut to[i];
                    let right = b.x + b.w;
                    (b.w, b.h) = ((b.w + dx).clamp(least(&kind).min(b.w), COLS - b.x), (b.h + dy).max(LEAST.1));
                    squeeze(&mut to, &kind, right, least);
                } else if dx != 0 {
                    let b = &mut to[i];
                    b.x = (b.x + dx).clamp(0, COLS - b.w);
                } else {
                    // Past the nearest one that way (it rises again to those over it).
                    let b = to[i].clone();
                    let beside = to.iter().filter(|o| o.kind != b.kind && o.x < b.x + b.w && b.x < o.x + o.w);
                    let next = if dy < 0 { beside.filter(|o| o.y < b.y).max_by_key(|o| o.y).map(|o| o.y) } else { beside.filter(|o| o.y > b.y).min_by_key(|o| o.y).map(|o| o.y + o.h) };
                    to[i].y = next.unwrap_or(b.y);
                }
                settle(&mut to, Some(&kind));
                if rows(&to) <= MAX_ROWS {
                    if let Some(e) = o.bento.edit.as_mut().filter(|_| to != o.bento.blocks) {
                        e.undo = None;
                    }
                    o.bento.blocks = to;
                }
            }
            (_, from) if arrow => {
                let stops: Vec<_> = o.cells.controls.iter().filter(|c| matches!(c.0, Hot::Btn(_) | Hot::Block(_))).copied().collect();
                o.hot = step(&stops, from, k).or(from);
            }
            _ => {}
        }
    }

    fn drop_block(&mut self, i: usize) {
        let Some(o) = &mut self.open else { return };
        o.bento.blocks.remove(i);
        settle(&mut o.bento.blocks, None);
        if let Some(e) = &mut o.bento.edit {
            e.undo = None;
        }
        self.bento_hot();
    }

    /// The widgets' panels: which there are now, what was done on them, what they hold. Once a frame.
    pub fn panels(&mut self, w: &mut Registry, s: &Settings, apps: &mut Apps) {
        let Some(o) = self.open.as_mut().filter(|o| o.g.kind == Kind::Bento) else { return w.set_guests(&[], s) };
        w.set_guests(&o.bento.kinds(), s);
        for (k, l) in o.bento.blocks.iter().zip(&o.grid.laid).filter(|(k, _)| !own(&k.kind)) {
            w.size_guest(&k.kind, inner(l));
        }
        for (kind, ev) in std::mem::take(&mut o.bento.input) {
            w.guest_input(&kind, ev);
        }
        let acts = std::mem::take(&mut *o.bento.acts.borrow_mut());
        for (kind, act, v) in acts {
            w.guest_action(&kind, &act, v);
        }
        let new = w.take_guests();
        if new.is_empty() {
            return;
        }
        for (kind, pv, fps) in new {
            if fps.is_some() {
                o.bento.fps = fps;
            }
            let p = o.bento.panels.entry(kind).or_default();
            (p.0, p.3) = pv.map_or((None, 0.0), |(pv, least)| (Some(pv), least));
            p.2 = platform::tick_ms();
        }
        for i in 0..o.bento.blocks.len().min(o.grid.laid.len()) {
            let max = o.bento.slack(i, &o.grid.laid[i]);
            if let Some(p) = o.bento.panels.get_mut(&o.bento.blocks[i].kind) {
                p.1 = p.1.min(max);
            }
        }
        self.rows(apps);
    }
}

#[cfg(test)]
mod tests;
