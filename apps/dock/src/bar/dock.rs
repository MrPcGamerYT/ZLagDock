//! One dock per monitor: its layered window and `DockUi`, the geometry (the numbers Settings'
//! DockPreview mirrors), the appbar strip it reserves, the pointer and the magnifier animation.
//! It only reports what the user did ([`Action`]); app.rs decides what that means.
mod arrange;
mod input; // on_msg and the hit tests // moving the bar's pieces on the bar: drags, drops
pub use arrange::Arranged;

use super::edge::Tuck;
use super::layout::{BUBBLE_GAP, Slide, laid_out, long, part, tucked};
pub use super::layout::{Placed, Seg, Shape, bubble_order, place};
pub use super::monitors::{Monitor, monitors};
use crate::apps::Apps;
use crate::apps::tiles::Tiles;
use crate::bar::magnify::Magnifier;
use crate::platform::backdrop::{Backdrop, Look, Pane};
use crate::platform::resample::Sizes;
use crate::platform::{Button, EdgeLine, Layered, Msg, Over};
use crate::ui::{Bubble, Cap, DockUi, Leaving, Tile, WData, WPos};
use crate::widgets::{Anchor, WIn, WLay, grow::Origin};
use slint::{Color, ComponentHandle, Model, VecModel};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HWND, POINT, RECT, SIZE};
use zlagdock_core::presets;
use zlagdock_core::settings::{Glass, Place, Position, Settings};
use zlagdock_core::shell::{apps, taskbar};

/// Gap between the bar and the screen edge (logical px).
pub const EDGE_GAP: f32 = 10.0;
/// Between the bar and a piece of it being dragged, held off it (arrange.slint has the same).
const HELD_GAP: f32 = 8.0;
/// Room above the magnified icons for the hovered app's label.
const LABEL_ROOM: f32 = 34.0;
/// On a bar at the left or right edge the label stands beside the icon: room for one this wide
/// (dock.slint elides a longer name) and its gap.
const LABEL_ROOM_V: f32 = 8.0 + 200.0 + 4.0;
/// Bar padding and space between tiles.
const PAD: f32 = 14.0;
const GAP: f32 = 4.0;
/// How far the icons stand inside the bar, top and bottom: 7 px around Windows 7's buttons'
/// icons (a clear margin inside the button: its icons had transparent padding), 8 for Windows 10's
/// (24 px icons in its 40 px bar), 4 for Windows 8.1's (32 px icons in its 40 px bar), Z LAG Dock's 12.
/// The bar is the icon plus twice this, unless `barSize` says otherwise ([`thickness`]).
pub fn vpad(s: &Settings) -> f32 {
    match s.indicator.as_str() {
        "button" => 7.0,
        "line" => 8.0,
        "flat" => 4.0,
        _ => 12.0,
    }
}

/// The bar's thickness from its icons: the icon plus its padding. App slots and widgets are sized
/// from it whatever [`thickness`] the bar has.
pub fn icon_thickness(s: &Settings) -> f32 {
    s.icon_size + 2.0 * vpad(s)
}

/// The bar's thickness across it (a vertical bar's width): `barSize`, else what its icons take with
/// their padding. The icons stay their size, centred across it: thicker, like a widened Windows 10
/// taskbar's; thinner, down to a 4 px margin around them, with less padding everywhere.
pub fn thickness(s: &Settings) -> f32 {
    if s.bar_size > 0.0 {
        s.bar_size.max(s.icon_size + 8.0)
    } else {
        icon_thickness(s)
    }
}

/// How wide a tile's slot is in bar heights, per `indicator`: Windows 7's buttons 1.5 (60 px in its
/// 40 px bar), Windows 10's 1.2 (48), Windows 8.1's 1.55 (62: its 60 px box and 2 px between).
/// 0: Z LAG Dock's own tiles, which hug the icon.
fn slot_factor(indicator: &str) -> f32 {
    match indicator {
        "button" => 1.5,
        "line" => 1.2,
        "flat" => 1.55,
        _ => 0.0,
    }
}

/// The "show desktop" strip at an attached bar's right end: Windows 7's 15 px, Windows 10's 12,
/// Windows 8.1's 12 (invisible there: only its click zone).
const SD_W: f32 = 15.0;
const SD_W10: f32 = 12.0;
const SD_W81: f32 = 12.0;

/// Width of the "show desktop" strip for these settings (0: none). A "show desktop" widget is the
/// one then, wherever the user put it: never both.
fn sd_width(s: &Settings) -> f32 {
    if !s.show_desktop || s.widgets.iter().any(|w| w.kind == "desktop") {
        0.0
    } else if s.indicator == "flat" {
        SD_W81
    } else if s.indicator == "line" {
        SD_W10
    } else {
        SD_W
    }
}
/// Bubbles glide to a new order or width this long; in the Islands design longer: a little past
/// and back.
const SLIDE: Duration = Duration::from_millis(240);
const SLIDE_ISLANDS: Duration = Duration::from_millis(420);

/// How far a glide is at `x` (0..1) of its time.
fn glide(x: f32, bounce: bool) -> f32 {
    let y = x - 1.0;
    if bounce {
        1.0 + 2.4 * y.powi(3) + 1.4 * y * y
    } else {
        1.0 + y.powi(3)
    }
}

/// How blurred (logical px) a card is as it melts into its panel, and the panel's content before it forms.
pub const MELT: f32 = 9.0;

/// Cards that left the bar are numbered from here while they shrink: the others take their numbers.
const GONE: usize = 1000;
/// A widget's padding on each side (`.widget`), the extra room a tray widget keeps before the
/// bubble's edge (`.tray-widget`, once, after the last one), and gap + separator (1 px, 6 px margins) + gap before a widget
/// that follows the tiles or another widget of its card.
const WPAD: f32 = 4.0;
/// Between the tray row's last slot and the first tray widget's content (the clock's pill): what
/// the slots' own buttons leave between them (tray.rs `Look::slot_gap`).
const TRAY_WGAP: f32 = 2.0;
const TRAY_WPAD: f32 = 6.0;
const WSEP: f32 = GAP + 13.0 + GAP;
/// Motion channel for widgets to the left of an inline Start (WPos.mv in dock.slint).
const BEFORE_START: i32 = -2;

// Empty registry slots have a placeholder x near zero, unrelated to where they will appear. One in
// a card of its own grows with it; inside the bar (all of them, `merge`d) there's nothing to grow.
fn widget_appeared(wl: &[WLay], previous: &[(f32, f32, i32)], merge: bool) -> bool {
    wl.iter().enumerate().any(|(i, l)| {
        l.w > 0.0
            && (merge || l.place != Place::Bubble)
            && previous.get(i).is_none_or(|b| b.1 <= 0.0)
    })
}

/// Too many apps for the room the bar has: the arrows after their stretch (▲ back, ▼ on), this
/// wide with the gap before them.
const ARROWS_W: f32 = 20.0;
/// With room for fewer apps than these beside the other bubbles, the whole bar moves (`Dock::pan`)
/// instead of its apps scrolling in what's left.
const KEEP_APPS: f32 = 6.0;

/// Space between the last app tile and the tray row.
const TRAY_GAP: f32 = 10.0;
/// Height of the tray row's slots.
pub const TRAY_H: f32 = 32.0;

/// What the user did on a dock, for app.rs.
pub enum Action {
    /// Click on app tile i (Start is not an app tile).
    Click(usize),
    /// Click on the Start button.
    Start,
    /// The pointer moved onto the Start button.
    StartHover,
    /// Click on the "show desktop" strip.
    ShowDesktop,
    /// Dragging app tile `.0` onto slot `.1`, live: reorder, then `set_tiles`.
    Reorder(usize, usize),
    /// The drag ended: save the order. Held on another tile long enough (dock.rs `hold`): (the
    /// dragged app tile, the one it was dropped on), to make a folder of them or put it in that one.
    Drop(Option<(usize, usize)>),
    /// Right click (context menu).
    Menu(MenuAt),
    /// The pointer moved onto another tile, or off them (previews).
    Hover(Option<usize>),
    /// The pointer on the tray row (or dragging from it); see tray.rs.
    Tray(TrayIn),
    /// The pointer over widget card `.0` (registry slot; None: over none of them any more).
    Widget(Option<usize>, WIn),
    /// A piece of the bar picked up or dropped (arrange.rs).
    Arrange(Arranged),
    /// Files dropped on the bar: their paths and the app slot they landed at (0 = before the first app).
    Files(Vec<String>, usize),
    /// A drag (files, text...) moved onto an app tile or "show desktop", or off them: held there it
    /// brings that up, as on Windows' taskbar (popups/preview.rs `drag_hover`).
    DragHover(Option<Held>),
}

/// What a drag is held over on the bar.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Held {
    /// App tile i (Start is not an app tile).
    App(usize),
    /// The "show desktop" strip.
    Desktop,
}

/// What a right click landed on (widgets report their own through `Widget`).
#[derive(Clone, Copy, Debug)]
pub enum MenuAt {
    App(usize),
    Start,
    /// The bar's background.
    Bar,
}

/// What happened on the tray row. `x`: logical px from its left edge; `screen`: physical px.
#[derive(Clone, Copy, Debug)]
pub struct TrayIn {
    pub what: TrayWhat,
    pub x: f32,
    pub screen: POINT,
}

#[derive(Clone, Copy, Debug)]
pub enum TrayWhat {
    Move,
    /// The pointer left the row (or the dock).
    Out,
    Down(Button),
    Up(Button),
    /// Wheel delta (120 per notch).
    Wheel(i32),
}

/// Where a dock's tray row is on screen (physical px), for placing the panel and for drops.
#[derive(Clone, Copy)]
pub struct TrayCtx {
    pub mon: RECT,
    pub scale: f32,
    /// The screen edge the bar is at.
    pub edge: Position,
    /// The bar at rest.
    pub bar: RECT,
    /// Where the row starts along the bar: screen x of its left end (screen y of its top on a
    /// bar at the left or right edge).
    pub left: i32,
}

impl TrayCtx {
    /// How far along the bar screen point `p` is from the row's start (logical px).
    pub fn along(&self, p: POINT) -> f32 {
        (if self.edge.vertical() { p.y } else { p.x } - self.left) as f32 / self.scale
    }

    /// A row slot on screen: `x`..`x + w` along the row (logical px), `TRAY_H` across, centred on the bar.
    pub fn slot(&self, x: f32, w: f32) -> RECT {
        let (k, l) = (self.scale, self.left as f32);
        let (a0, a1) = ((l + x * k).round() as i32, (l + (x + w) * k).round() as i32);
        let (b0, b1) = if self.edge.vertical() {
            (self.bar.left, self.bar.right)
        } else {
            (self.bar.top, self.bar.bottom)
        };
        let c = (b0 + b1) as f32 / 2.0;
        let (c0, c1) = (
            (c - TRAY_H / 2.0 * k).round() as i32,
            (c + TRAY_H / 2.0 * k).round() as i32,
        );
        if self.edge.vertical() {
            RECT {
                left: c0,
                top: a0,
                right: c1,
                bottom: a1,
            }
        } else {
            RECT {
                left: a0,
                top: c0,
                right: a1,
                bottom: c1,
            }
        }
    }

    /// The screen point a slot's (or the row's) far end reaches, `x` logical px along the row.
    pub fn at(&self, x: f32) -> i32 {
        self.left + (x * self.scale).round() as i32
    }
}

pub struct Dock {
    pub mon: Monitor,
    pub ui: DockUi,
    pub(crate) layer: Layered,
    tiles: Rc<VecModel<Tile>>,
    /// Open folders' capsules (dock.slint `caps`), from where their tiles are drawn.
    caps: Rc<VecModel<Cap>>,
    /// A dragged tile held on the middle of another (row): `armed` once held long enough
    /// (`HOLD_MERGE`; dock.slint `merge` rings it), dropped there they make a folder. A closed folder
    /// held on longer opens (`HOLD_SPRING`), so the tile can go anywhere in it.
    hold: Option<usize>,
    armed: Rc<std::cell::Cell<Option<usize>>>,
    /// Folders open on the bar (not as a panel): one a tile is held on does.
    springs: bool,
    hold_t: slint::Timer,
    spring_t: slint::Timer,
    /// Tile animation, drag, model diffing (tiles.rs).
    ts: Tiles,
    /// The icons at the sizes the magnifier draws them (1:1, see resample.rs).
    sizes: Sizes,
    /// Rest centre of each tile relative to the row's centre (what the magnifier works in).
    centers: Vec<f32>,
    mag: Magnifier,
    /// A split-off Start magnifies on its own: it is not part of the row's chain.
    smag: Magnifier,
    /// Logical px in the window; None = not over the dock.
    pointer: Option<(f32, f32)>,
    hovered: Option<usize>,
    /// What a drag over the bar is on (`Action::DragHover`).
    held: Option<Held>,
    /// Not on screen: a fullscreen app has the monitor, or it's tucked away.
    pub hidden: bool,
    /// A fullscreen app has the monitor.
    full: bool,
    /// Just uncovered (the fullscreen/maximized app let go): stay up until this passes, so the
    /// bar is given back at once instead of waiting for the pointer to find the screen's edge.
    grace: Option<Instant>,
    /// It hides by itself (`autoHide`), and comes over fullscreen apps too (`autoHideFull`).
    auto: (bool, bool),
    /// Smart hiding (`hideMode` "smart"): up and on top until a maximized app takes this monitor.
    smart: bool,
    /// That maximized app, last polled; `maxcov_at` when to poll again.
    maxcov: bool,
    maxcov_at: Instant,
    tuck: Tuck,
    /// Where the pointer calls it back, while it's away.
    line: Option<EdgeLine>,
    /// Something changed since the last step (pointer moved, tiles changed) or still easing.
    moving: bool,
    shell: bool,
    lift: f32,
    /// What the appbar was last reserved with: monitor bounds, edge, thickness px.
    reserved: Option<(RECT, Position, i32)>,
    /// Shell mode: the strip it reserves, window y from..to (logical px). It all counts as the
    /// dock, empty or not: clicks there must not fall through to the desktop.
    strip: (f32, f32),
    // Geometry, logical px, in the bar's own axes: x along it, y across it (on a bar at the left
    // or right edge x is the window's y and y its x; `vert`, and `screen` turns them back).
    icon: f32,
    tile: f32,
    max_scale: f32,
    /// The bar sits at the low end of the axis across it (the top or left edge).
    top: bool,
    /// At the left or right edge.
    vert: bool,
    pos: Position,
    /// The bar's thickness ([`thickness`]), at any edge: down a vertical bar the widgets fit it as a
    /// column of cells (widgets/stack.rs) instead of widening it.
    base_h: f32,
    /// Floating gap to the screen edge, and the window's size across the bar.
    gap: f32,
    win_h: f32,
    /// Along the bar: the monitor's width (its height on a vertical bar).
    win_w: f32,
    bar_x: f32,
    bar_w: f32,
    bar_y: f32,
    bar_h: f32,
    shape: Shape,
    /// The Islands design: every widget in a bubble (`laid_out`).
    apart: bool,
    saved_order: Vec<String>,
    split: (bool, bool),
    /// Content widths of the start / tray bubbles (logical px).
    seg_w: [f32; 2],
    bubbles: Rc<VecModel<Bubble>>,
    /// Where the bubbles are; `rest`, without the room they make for a grown one (`part`).
    placed: Vec<Placed>,
    rest: Vec<Placed>,
    /// The widgets whose bubbles are grown into their panels (widgets/grow.rs): which, the panel's
    /// ends on screen, how far (0 its bubble, 1 the panel).
    grown: Vec<(usize, (i32, i32), f32)>,
    /// What a drag starts from (tests: never this PC's settings).
    #[cfg(test)]
    pub saved: Option<Settings>,
    /// How far Start has poured out of its island (popups/start/pour.rs): its glass goes.
    poured: f32,
    /// The same of the other panels, and which islands those are.
    pouring: Vec<(Seg, f32)>,
    /// A press landed on a bubble on its way: its release is nothing either (`passing`).
    deaf: bool,
    /// Where the bubbles are headed; `placed` glides there (`Slide`) when they move, resize,
    /// split off or merge back.
    target: Vec<Placed>,
    slide: Option<Slide>,
    /// Until then the bubbles go straight to their places: another edge, or one bar turned into
    /// bubbles or back, has nothing to glide from (the cards crossed over each other).
    snap_until: Option<Instant>,
    /// Index of the main bubble in `placed`, and how far it may grow left / right before it
    /// pushes its neighbours (the free gap to them, or to 4 px from the window edge).
    main: usize,
    room: (f32, f32),
    /// How far the magnifier pushes the bubbles left / right of the main one (each as a whole).
    push: (f32, f32),
    /// Off: an attached taskbar (`Settings::floating`).
    floating: bool,
    /// Single bar with `align: "left"`: the row starts at the bar's left edge, the tray sits at its right end.
    left: bool,
    /// Single bar with the row in its middle and the tray at its right end (`Settings::tray_far`).
    far: bool,
    /// Left and right end of all the bubbles at rest (the window's hit area spans them).
    group: (f32, f32),
    row_w: f32,
    /// Width reserved before the first tile in the main row. Zero when Start is split off.
    before_w: f32,
    /// How far the first tile pushes those widgets left while magnified.
    before_dx: f32,
    /// Centre of the tile row (window x).
    row_cx: f32,
    /// How far the main bubble is grown left / right for the magnifier now: up to the row's
    /// reach (`magnify::reach`, cached with the centres it was measured for) while the pointer is
    /// over it, as far as the icons have zoomed in, so it doesn't resize while the pointer moves along them.
    grow: (f32, f32),
    reach: (Vec<f32>, f32, (f32, f32)),
    // Glass: the window in virtual-screen px, what was last baked, newest bake.
    win_rect: RECT,
    glass: Glass,
    baked: Option<(RECT, Glass)>,
    /// What blurs or bends what's behind the window (glass.rs `real`), and whether the glass shows it.
    behind: Option<Backdrop>,
    seen_through: bool,
    glass_seq: Arc<AtomicU64>,
    // The tray row at the right end of the main row (down a vertical bar: at its bottom).
    tray_w: f32,
    tray_x: f32,
    /// How far the magnifier pushed the in-row tray right of `tray_x`.
    tray_dx: f32,
    /// How far the magnifier pushed what follows the tiles in the main row (row-dx in Slint).
    row_dx: f32,
    /// The tray has its own bubble (splitTray with something in it).
    tray_split: bool,
    /// What moves the tray row (WPos.mv): 0 in the row, else its bubble's side of the bar.
    tray_mv: i32,
    /// A context menu opened over the hovered tile: no name label until the pointer moves on.
    no_label: bool,
    tray_in: bool,
    /// Width of the "show desktop" strip (0: none) and the pointer on it.
    sd_w: f32,
    /// Room inside the bar's ends (`PAD`); none on an attached bar with Windows' buttons, whose
    /// Start and "show desktop" sit at the screen's edges.
    pad: f32,
    /// Where the strip starts (logical x): the window's edge on an attached bar, inside the bar's end otherwise.
    sd_x: f32,
    sd_mv: i32,
    sd_hot: bool,
    /// How far the icons stand inside the bar, top and bottom.
    vpad: f32,
    /// A drag that started on the tray row: it gets the pointer wherever it goes.
    tray_grab: bool,
    // The widgets (registry order), the keys of this dock's widget cards (`Seg::Card(n)`), each
    // widget's box (x, w incl. padding; w = 0: not shown), the models the view reads, the hovered one.
    wl: Vec<WLay>,
    cards: Vec<String>,
    /// Each widget's box: x, width, and what moves it (WPos.mv, see `dx`).
    wbox: Vec<(f32, f32, i32)>,
    wpos: Rc<VecModel<WPos>>,
    /// The widgets just taken off the bar, while they fade ([`Dock::leave`]).
    leaving: Rc<VecModel<Leaving>>,
    wseps: Rc<VecModel<WPos>>,
    whov: Option<usize>,
    /// A piece of the bar being dragged (arrange.rs), and one pressed that may be: what, where.
    arr: Option<arrange::Arr>,
    grab: Option<(arrange::Grab, f32, f32)>,
    /// They stay put (`lockBar`).
    locked: bool,
    /// The UI language is Spanish: the Start tile's hover label.
    es: bool,
    /// Spread: the main bar centred (0) or next to the bubbles at its left / right edge (-1 / 1), from `align`.
    main_at: i32,
    /// Too many apps for the room the bar has: they show in a stretch of whole slots (`view`: window
    /// x, width; 0 wide while they all fit) and scroll in it, Start staying put. How far they are
    /// scrolled (logical px, gliding to `scroll_to`) and can be.
    scroll: f32,
    scroll_to: f32,
    scroll_max: f32,
    view: (f32, f32),
    /// The arrow under the pointer: -1 back, 1 on, 0 none.
    arrow_hot: i32,
    /// Its bubbles are longer than the screen: the wheel moves them all (`pan`, px towards the right
    /// end from the apps in the middle, gliding to `pan_to`, within `pan_ends`). (0, 0): they fit.
    pan: f32,
    pan_to: f32,
    pan_ends: (f32, f32),
    /// A press on an end that's cut off (`cut_at`).
    pan_press: i32,
    /// The app in front last brought into view (`Tiles` id): only once, the user may scroll away.
    shown_active: Option<u32>,
    /// Until then all that moves by itself is the widgets' rings and bars, gliding to their new
    /// values ([`Dock::glide`]).
    calm: Option<std::time::Instant>,
    /// When the pointer last did something here: what lights up under it fades at the display's rate.
    touched: Option<std::time::Instant>,
    /// When it was last drawn, and that a frame of its own was left for later (`render`).
    drawn: Option<std::time::Instant>,
    owed: bool,
}

/// What lights up under the pointer, moves along with it or goes out is done by then.
const TOUCH: std::time::Duration = std::time::Duration::from_millis(300);

/// A dragged tile held on another this long rings it: dropped, they make a folder.
const HOLD_MERGE: Duration = Duration::from_millis(380);
/// ...and on a closed folder this long, the folder opens to take it anywhere among its apps.
const HOLD_SPRING: Duration = Duration::from_millis(1000);

/// How near the screen's edge the bubbles that run off it start to fade.
const EDGE_FADE: f32 = 32.0;
/// How far a notch of the wheel moves a bar longer than its screen.
const PAN_STEP: f32 = 100.0;

/// The bubble (index in `placed`) of the card widget `slot` is in (None: it isn't in one).
fn bubble_of<'a>(
    wl: &[WLay],
    mut cards: impl Iterator<Item = &'a str>,
    placed: &[Placed],
    slot: usize,
) -> Option<usize> {
    let l = wl
        .get(slot)
        .filter(|l| l.w > 0.0 && l.place == Place::Bubble)?;
    let n = cards.position(|c| c == l.card)?;
    placed.iter().position(|p| p.seg == Seg::Card(n))
}

/// The one Start's button is in.
fn start_bubble(placed: &[Placed]) -> Option<usize> {
    let at = |s: Seg| placed.iter().position(|p| p.seg == s);
    at(Seg::Start).or_else(|| at(Seg::Main))
}

/// Spread: where `align` puts the main bar (`place`'s `side`).
fn main_side(align: &str) -> i32 {
    match align {
        "left" => -1,
        "right" => 1,
        _ => 0,
    }
}

impl Dock {
    /// `shell`: reserve the appbar strip (off with --dev-overlay). `lift`: logical px away from
    /// the edge (to sit above the installed dock while developing).
    pub fn new(mon: Monitor, s: &Settings, apps: &Apps, shell: bool, lift: f32) -> Self {
        let mut d = Self::with(Layered::new, mon, s, shell, lift);
        d.set_tiles(apps);
        d.layer.accept_files(true);
        d.layer.show(true);
        d
    }

    /// One drawn in memory only, without apps.
    pub fn headless(mon: Monitor, s: &Settings) -> Self {
        let mut d = Self::with(Layered::headless, mon, s, false, 0.0);
        d.snap_until = Instant::now().checked_add(Duration::from_secs(3600)); // a glide runs on the real clock
        d
    }

    fn with(
        layer: fn(Rc<slint::platform::software_renderer::MinimalSoftwareWindow>) -> Layered,
        mon: Monitor,
        s: &Settings,
        shell: bool,
        lift: f32,
    ) -> Self {
        let (ui, win) = crate::platform::create(|| DockUi::new().unwrap());
        ui.show().unwrap();
        let tiles = Rc::new(VecModel::default());
        ui.set_tiles(tiles.clone().into());
        let caps = Rc::new(VecModel::default());
        ui.set_caps(caps.clone().into());
        let mut d = Dock {
            mon,
            ui,
            layer: layer(win),
            tiles,
            caps,
            hold: None,
            armed: Rc::new(std::cell::Cell::new(None)),
            springs: true,
            hold_t: slint::Timer::default(),
            spring_t: slint::Timer::default(),
            ts: Tiles::new(),
            sizes: Sizes::default(),
            centers: Vec::new(),
            mag: Magnifier::new(),
            smag: Magnifier::new(),
            pointer: None,
            hovered: None,
            held: None,
            hidden: false,
            full: false,
            grace: None,
            auto: (false, false),
            smart: false,
            maxcov: false,
            maxcov_at: Instant::now(),
            tuck: Tuck::default(),
            line: None,
            moving: true,
            shell,
            lift,
            reserved: None,
            strip: (0.0, 0.0),
            icon: 0.0,
            tile: 0.0,
            max_scale: 1.0,
            top: false,
            vert: false,
            pos: Position::Bottom,
            base_h: 0.0,
            gap: 0.0,
            win_h: 0.0,
            win_w: 0.0,
            bar_x: 0.0,
            bar_w: 0.0,
            bar_y: 0.0,
            bar_h: 0.0,
            shape: Shape::Pill,
            apart: false,
            saved_order: Vec::new(),
            split: (false, false),
            seg_w: [0.0; 2],
            bubbles: Rc::new(VecModel::default()),
            placed: Vec::new(),
            rest: Vec::new(),
            grown: Vec::new(),
            #[cfg(test)]
            saved: None,
            poured: 0.0,
            pouring: Default::default(),
            deaf: false,
            target: Vec::new(),
            slide: None,
            snap_until: None,
            main: 0,
            room: (0.0, 0.0),
            push: (0.0, 0.0),
            floating: true,
            left: false,
            far: false,
            group: (0.0, 0.0),
            row_w: 0.0,
            before_w: 0.0,
            before_dx: 0.0,
            row_cx: 0.0,
            grow: (0.0, 0.0),
            reach: (Vec::new(), 0.0, (0.0, 0.0)),
            win_rect: RECT::default(),
            glass: s.glass.clone(),
            baked: None,
            behind: None,
            seen_through: false,
            glass_seq: Arc::new(AtomicU64::new(0)),
            tray_w: 0.0,
            tray_x: 0.0,
            tray_dx: 0.0,
            row_dx: 0.0,
            tray_split: false,
            tray_mv: 0,
            no_label: false,
            tray_in: false,
            sd_w: 0.0,
            pad: PAD,
            sd_x: 0.0,
            sd_mv: 0,
            sd_hot: false,
            vpad: 12.0,
            tray_grab: false,
            wl: Vec::new(),
            cards: Vec::new(),
            wbox: Vec::new(),
            wpos: Rc::new(VecModel::default()),
            leaving: Rc::new(VecModel::default()),
            wseps: Rc::new(VecModel::default()),
            whov: None,
            arr: None,
            grab: None,
            locked: false,
            es: false,
            main_at: 0,
            scroll: 0.0,
            scroll_to: 0.0,
            scroll_max: 0.0,
            pan: 0.0,
            pan_to: 0.0,
            pan_ends: (0.0, 0.0),
            pan_press: 0,
            view: (0.0, 0.0),
            arrow_hot: 0,
            shown_active: None,
            calm: None,
            touched: None,
            drawn: None,
            owed: false,
        };
        d.ui.set_bubbles(d.bubbles.clone().into());
        d.ui.set_wpos(d.wpos.clone().into());
        d.ui.set_leaving(d.leaving.clone().into());
        d.ui.set_wseps(d.wseps.clone().into());
        d.configure(s);
        d
    }

    pub fn hwnd(&self) -> HWND {
        self.layer.hwnd
    }

    /// Over the other topmost windows (Windows 8.1's Start screen lets the bar up over it).
    pub fn raise(&self) {
        self.layer.raise();
    }

    /// Apply the settings: size, edge, magnification, look; place the window and reserve the strip.
    pub fn configure(&mut self, s: &Settings) {
        self.arr_cancel(); // a drag in progress ends: what came is laid out
        self.locked = s.lock_bar;
        self.es = crate::lang::is_es(&s.lang);
        self.smart = s.hide_kind() == "smart";
        self.auto = (s.hide_kind() == "auto", s.auto_hide_full);
        self.line = None; // made again where the bar is now
        let k = self.mon.scale;
        let r = self.mon.rect;
        self.icon = s.icon_size;
        let was = (self.pos, self.shape == Shape::Full);
        // Windows 7 buttons (`indicator` "button"): 1.5 times the bar's height wide (60 in its
        // 40 px bar), side by side; Z LAG Dock's tiles: the icon + 10 px, 12 px inside the bar.
        // Windows 10's (`indicator` "line"): 1.2 times (48 in its 40 px bar), a flat button with a line under it.
        // Windows 8.1's (`indicator` "flat"): 1.55 times (62 in its 40 px bar), a flat tinted box 2 px narrower.
        let wide = slot_factor(&s.indicator);
        self.pos = s.position;
        self.vert = s.position.vertical();
        self.top = s.position.near();
        // A thicker or thinner bar (`barSize`) keeps its icons centred across it.
        self.base_h = thickness(s);
        let thin = (self.base_h / icon_thickness(s)).min(1.0);
        self.vpad = (self.base_h - s.icon_size) / 2.0;
        // Down a vertical bar Windows' buttons are as tall as the bar is thick across them (Windows
        // 10's vertical taskbar), so a slot is one bar thickness: the icons', a widened bar's buttons
        // span its width without growing down it.
        let fit = icon_thickness(s);
        self.tile = if wide > 0.0 {
            (fit * if self.vert { 1.0 } else { wide }).round() - GAP
        } else {
            (s.icon_size + 10.0).min(self.base_h)
        };
        self.bar_h = self.base_h;
        self.ui.set_vert(self.vert);
        self.ui.set_vpad(self.vpad);
        self.ui.set_slot_w(self.tile + GAP);
        self.max_scale = if s.magnify {
            s.magnify_scale.max(1.0)
        } else {
            1.0
        };
        self.ui.set_magnify(s.magnify);
        self.ui.set_hover_label(s.hover_label);
        self.springs = s.folder_open != "panel";
        self.ui
            .set_folder_label(!(s.folder_open == "panel" && s.folder_hover));
        // Windows 8.1's boxes (`indicator` "flat") light up as such whatever `hoverStyle` says; the
        // Windows 7 glass button would only reach the tray and the clock, which are flat there. The
        // magnifier drops it everywhere, as Settings hides the choice while it's on.
        self.ui
            .set_hover_button(s.hover_style == "button" && s.indicator != "flat" && !s.magnify);
        self.ui.set_ind_button(s.indicator == "button");
        self.ui.set_ind_line(s.indicator == "line");
        self.ui.set_ind_flat(s.indicator == "flat");
        self.ui.set_tray_shape(crate::tray::shape(&s.tray_hover));
        self.ui.global::<crate::ui::Bar>().set_flat(
            s.indicator == "line"
                || s.indicator == "flat"
                || s.tray_style == "win10"
                || s.tray_style == "win8",
        );
        self.sd_w = sd_width(s);
        self.pad = if !s.floating && s.indicator != "dots" {
            0.0
        } else {
            (PAD * thin).round()
        };
        self.ui.set_sd_w(self.sd_w);
        // Not floating: one bar (no splits), edge to edge (`relayout`), flush with the edge, square.
        self.floating = s.floating;
        let gap = if s.floating { EDGE_GAP } else { 0.0 };
        // Bubbles only when centred (floating, not full width): full width and attached are one bar,
        // Start, tray and widget cards all merged in (`relayout`).
        let bubbles = s.floating && !s.full_width;
        self.shape = if !bubbles {
            Shape::Full
        } else if s.spread {
            Shape::Spread
        } else {
            Shape::Pill
        };
        if was != (self.pos, self.shape == Shape::Full) {
            self.snap_until = Some(Instant::now() + SLIDE); // the widgets' new widths come just after
        }
        self.left = !bubbles && s.align == "left";
        self.far = s.tray_far();
        self.main_at = main_side(&s.align);
        self.apart = s.islands();
        self.saved_order = laid_out(s).bubble_order.clone();
        self.split = (s.split_start && bubbles, s.split_tray && bubbles);
        self.glass = s.glass.clone();
        let pad_y = (self.icon * (self.max_scale - 1.0)).ceil()
            + 6.0
            + if self.vert { LABEL_ROOM_V } else { LABEL_ROOM };
        let pad_y = pad_y.max(self.bar_h + HELD_GAP + 8.0); // and its shadow
        self.gap = gap;
        self.win_h = self.bar_h + pad_y + gap;
        let (along, across) = if self.vert {
            (r.bottom - r.top, r.right - r.left)
        } else {
            (r.right - r.left, r.bottom - r.top)
        };
        self.win_w = along as f32 / k;

        // The window spans the monitor's width (its height on a vertical bar: the bar grows and
        // shrinks inside it, animated, without resizing the window) and reaches the screen edge.
        let deep = ((self.win_h * k).round() as i32).min(across);
        let lift = (self.lift * k).round() as i32;
        let (pos, size) = match self.pos {
            Position::Bottom => (
                POINT {
                    x: r.left,
                    y: r.bottom - deep - lift,
                },
                SIZE {
                    cx: along,
                    cy: deep,
                },
            ),
            Position::Top => (
                POINT {
                    x: r.left,
                    y: r.top + lift,
                },
                SIZE {
                    cx: along,
                    cy: deep,
                },
            ),
            Position::Left => (
                POINT {
                    x: r.left + lift,
                    y: r.top,
                },
                SIZE {
                    cx: deep,
                    cy: along,
                },
            ),
            Position::Right => (
                POINT {
                    x: r.right - deep - lift,
                    y: r.top,
                },
                SIZE {
                    cx: deep,
                    cy: along,
                },
            ),
        };
        self.layer.place(pos, size, k);
        self.win_rect = RECT {
            left: pos.x,
            top: pos.y,
            right: pos.x + size.cx,
            bottom: pos.y + size.cy,
        };
        self.fit_cross();
        let ui = &self.ui;
        let (tint, rim) = crate::bar::glass::colors(&s.glass);
        if self.baked.is_none() && ui.get_glass_image().size().width == 0 {
            ui.set_tint(tint); // until the first glass is there
        }
        ui.set_rim(rim);
        ui.set_glow(s.glass.glow);
        let (reach, a) = crate::bar::glass::neon(s.glass.neon);
        ui.set_neon(reach);
        ui.set_neon_color(crate::widgets::util::accent(s).with_alpha(a));
        ui.set_fg(if crate::bar::glass::is_light(&s.glass) {
            Color::from_rgb_u8(0x15, 0x17, 0x1c)
        } else {
            Color::from_rgb_u8(255, 255, 255)
        });
        ui.set_radius(if s.floating { s.radius } else { 0.0 });
        ui.set_top(self.top);
        ui.set_icon_size(self.icon);
        ui.set_wicon(crate::widgets::scale(s));
        self.relayout();
        self.refresh_glass(false);
    }

    /// The bar across its window (`bar_h` thick): where it sits and the strip it reserves (shell mode).
    fn fit_cross(&mut self) {
        let (k, gap) = (self.mon.scale, self.gap);
        self.bar_y = if self.top {
            gap
        } else {
            self.win_h - gap - self.bar_h
        };
        self.ui.set_bar_y(self.bar_y);
        self.ui.set_bar_h(self.bar_h);
        if self.shell {
            let th = self.bar_h + 2.0 * gap;
            self.strip = if self.top {
                (0.0, th)
            } else {
                (self.win_h - th, self.win_h)
            };
            self.ui.set_strip_y(self.strip.0);
            self.ui.set_strip_h(th);
            // Hiding by itself it takes no room: windows reach the edge. It stays registered (0 px
            // deep), which is how it hears of F11 (`apps::watch_fullscreen`). A floating pill/spread
            // bar is an overlay too: reserving a full-width strip for a centred pill left an empty
            // band under it and stopped maximized windows short of the edge.
            // Smart hiding leaves the screen to maximized apps too: no strip.
            let overlay = self.auto.0 || self.smart || self.shape != Shape::Full;
            let want = (
                self.mon.rect,
                self.pos,
                if overlay { 0 } else { (th * k).round() as i32 },
            );
            // A template held on the bar leaves the strip as it is: moving it resizes every
            // maximized window and wakes Windows' taskbar, and then again on letting go.
            if self.reserved != Some(want) && (self.reserved.is_none() || !presets::peeking()) {
                taskbar::reserve(self.hwnd(), want.0, want.1, want.2);
                self.reserved = Some(want);
            }
        }
    }

    /// Bar-axes point (logical px: `x` along the bar, `y` across it) on screen (physical px).
    fn screen(&self, x: f32, y: f32) -> POINT {
        let (k, p) = (self.mon.scale, self.layer.pos);
        let (wx, wy) = if self.vert { (y, x) } else { (x, y) };
        POINT {
            x: p.x + (wx * k).round() as i32,
            y: p.y + (wy * k).round() as i32,
        }
    }

    /// Bar-axes box (`x0`..`x1` along, `y0`..`y1` across) on screen.
    fn screen_rect(&self, x0: f32, y0: f32, x1: f32, y1: f32) -> RECT {
        let (a, b) = (self.screen(x0, y0), self.screen(x1, y1));
        RECT {
            left: a.x,
            top: a.y,
            right: b.x,
            bottom: b.y,
        }
    }

    /// The screen edge this dock's bar is at.
    pub fn edge(&self) -> Position {
        self.pos
    }

    /// The glass for this window, unless it already has it: what's really behind, or the wallpaper
    /// (`force`: it changed) baked on a worker, which arrives by itself.
    pub fn refresh_glass(&mut self, force: bool) {
        let key = (self.win_rect, self.glass.clone());
        if !force && self.baked.as_ref() == Some(&key) {
            return;
        }
        if cfg!(test) {
            return; // it's made of this PC's wallpaper
        }
        let mine = self.glass_seq.fetch_add(1, Ordering::Relaxed) + 1;
        if self.see_through() {
            if !self.seen_through {
                self.ui.set_glass_image(slint::Image::default());
            }
            self.seen_through = true;
            if self.behind.as_ref().is_some_and(Backdrop::is_lens) {
                self.ui.set_rim(Color::default()); // it lights its own
            }
            self.ui.set_tint(crate::bar::glass::clear(&self.glass));
            self.baked = Some(key);
            return;
        }
        if std::mem::take(&mut self.seen_through) {
            self.ui.set_tint(crate::bar::glass::colors(&self.glass).0); // until it lands
        }
        crate::bar::glass::bake(
            self.win_rect,
            self.mon.rect,
            self.glass.clone(),
            self.glass_seq.clone(),
            mine,
            self.ui.as_weak(),
        );
        self.baked = Some(key);
    }

    /// Leave it to what's really behind the window. False: it can't here.
    fn see_through(&mut self) -> bool {
        if self.hwnd().is_invalid() {
            return false; // Settings' previews
        }
        let Some(look) = crate::bar::glass::real(&self.glass) else {
            self.behind = None;
            return true;
        };
        if self.behind.as_mut().is_some_and(|b| b.relook(look)) {
            return true;
        }
        self.behind = None; // before the next one: the window has one owner
        let (at, strip) = (self.win_rect, self.glass_strip());
        self.behind = Backdrop::new(self.hwnd(), at, strip, look).ok();
        // Bending is Windows' insides: without them, the glass it can make.
        if self.behind.is_none() && look.liquid > 0.0 {
            self.behind = Backdrop::new(
                self.hwnd(),
                at,
                strip,
                Look {
                    liquid: 0.0,
                    ..look
                },
            )
            .ok();
        }
        if let Some(b) = self.behind.as_ref().filter(|_| !self.hidden) {
            b.show(true);
            self.layer.raise(); // and it right under
        }
        self.behind.is_some()
    }

    /// Where the bar is in its window, px: from end to end, as thick as it is.
    fn glass_strip(&self) -> RECT {
        let px = |v: f32| (v * self.mon.scale).round() as i32;
        let (y0, y1, size) = (px(self.bar_y), px(self.bar_y + self.bar_h), self.layer.size);
        if self.vert {
            RECT {
                left: y0,
                top: 0,
                right: y1,
                bottom: size.cy,
            }
        } else {
            RECT {
                left: 0,
                top: y0,
                right: size.cx,
                bottom: y1,
            }
        }
    }

    /// The glass behind goes where the bubbles were just drawn.
    fn follow_glass(&mut self) {
        let strip = self.glass_strip();
        let Some(b) = &mut self.behind else { return };
        let k = self.mon.scale;
        let px = |v: f32| (v * k).round();
        let (y0, y1) = (px(self.bar_y), px(self.bar_y + self.bar_h));
        let panes: Vec<_> = self
            .bubbles
            .iter()
            .map(|b| {
                let (x0, x1) = (px(b.x - b.gl), px(b.x + b.w + b.gr));
                let (x, y, w, h) = if self.vert {
                    (y0, x0, y1 - y0, x1 - x0)
                } else {
                    (x0, y0, x1 - x0, y1 - y0)
                };
                Pane {
                    x,
                    y,
                    w,
                    h,
                    r: self.ui.get_radius() * k,
                    o: 1.0 - b.up,
                }
            })
            .collect();
        b.follow(
            self.layer.shown_at(),
            self.layer.size,
            self.layer.alpha,
            strip,
            &panes,
        );
        if b.lost() {
            self.behind = None;
            self.refresh_glass(true);
        }
    }

    /// Widgets taken off the bar (the slot each had, its picture): they fade where they were while
    /// their bubble shrinks. Before [`Dock::set_widgets`].
    pub fn leave(&mut self, gone: &[(usize, WData)]) {
        let at = |i: usize| self.wpos.row_data(i).filter(|p| p.w > 0.0);
        let rows: Vec<_> = gone
            .iter()
            .filter_map(|(i, d)| {
                Some(Leaving {
                    d: d.clone(),
                    at: at(*i)?,
                })
            })
            .collect();
        if !rows.is_empty() {
            self.leaving.set_vec(rows);
            self.ui.set_leaving_o(1.0);
        }
    }

    /// The widgets changed place, card or width (`widgets::Registry::take_layout`).
    pub fn set_widgets(&mut self, wl: &[WLay]) {
        if self.arr_widgets(wl) {
            return; // under a drag's preview (arrange.rs)
        }
        if self.wl != wl {
            self.wl = wl.to_vec();
            self.whov = None;
            self.ui.set_whot(-1);
            self.relayout();
        }
    }

    /// Keep the HWND, its fullscreen state and its strip through display changes. Only
    /// a new Explorer needs a fresh registration when the geometry is unchanged.
    pub fn update_monitor(&mut self, mon: Monitor, s: &Settings, recreated: bool) {
        let resize = self.mon.rect != mon.rect || self.mon.scale != mon.scale;
        self.mon = mon;
        if recreated {
            self.reserved = None;
        }
        if resize {
            self.configure(s);
        } else if recreated {
            self.fit_cross();
        }
    }

    /// The apps changed: new tiles (icons, dots), new bar width.
    pub fn set_tiles(&mut self, apps: &Apps) {
        self.calm = None;
        self.ts.apply(
            &self.tiles,
            apps,
            &self.mon.key,
            crate::lang::tr(self.es)("Start menu", "Men\u00fa Inicio"),
            &self.ui,
            self.icon,
            self.tile + GAP,
        );
        self.relayout();
        self.show_active();
    }

    /// Scrolled apps: bring the one that came to the front into view (once per app).
    fn show_active(&mut self) {
        let front = (1..self.tiles.row_count())
            .find(|&i| self.tiles.row_data(i).is_some_and(|t| t.active >= 0));
        let id = front.map(|i| self.ts.id(i));
        if id == self.shown_active {
            return;
        }
        self.shown_active = id;
        let Some(i) = front.filter(|_| self.view.1 > 0.0) else {
            return;
        };
        let at = self.slot(i) - self.slot(1); // its slot, from the first app's
        let pitch = self.tile + GAP;
        if at < self.scroll_to {
            self.scroll_by(at - self.scroll_to);
        } else if at + pitch > self.scroll_to + self.view.1 {
            self.scroll_by(at + pitch - self.scroll_to - self.view.1);
        }
    }

    /// Scroll the apps `d` logical px (within what there is), gliding there.
    pub(super) fn scroll_by(&mut self, d: f32) {
        let to = (self.scroll_to + d).clamp(0.0, self.scroll_max);
        if to != self.scroll_to {
            self.scroll_to = to;
            self.moving = true;
        }
    }

    /// The bar is longer than its screen, and nothing has grown out of it: the wheel moves it,
    /// whatever is under the pointer (which changes as it goes).
    pub fn pans(&self) -> bool {
        self.pan_ends != (0.0, 0.0)
            && self.grown.is_empty()
            && self.pouring.is_empty()
            && self.poured == 0.0
    }

    /// Move the whole bar `d` logical px (within what there is), gliding there. False: it's at that end.
    pub(super) fn pan_by(&mut self, d: f32) -> bool {
        let to = (self.pan_to + d).clamp(self.pan_ends.0, self.pan_ends.1);
        let on = std::mem::replace(&mut self.pan_to, to) != to;
        self.moving |= on;
        on
    }

    /// The end of the bar logical x is at, if there's more of it past the screen: -1 left, 1 right, 0 none.
    pub(super) fn cut_at(&self, x: f32) -> i32 {
        if !self.pans() {
            0
        } else if x < EDGE_FADE && self.pan_to > self.pan_ends.0 {
            -1
        } else if x >= self.win_w - EDGE_FADE && self.pan_to < self.pan_ends.1 {
            1
        } else {
            0
        }
    }

    /// Start is split off into its own bubble (splitStart): row 0 then lives there, not in the row.
    fn start_split(&self) -> bool {
        self.split.0 && self.tiles.row_count() > 0
    }

    /// Where app slots start, relative to the plain `tile_origin + i * pitch`: the separator after an
    /// in-row Start, or one slot less when Start lives in its own bubble.
    fn lead(&self) -> f32 {
        if self.start_split() {
            -(self.tile + GAP)
        } else {
            self.ts.sep
        }
    }

    fn tile_origin(&self) -> f32 {
        self.pad + self.before_w
    }

    /// Left edge of row tile `i`'s slot within the row (rest position; i = 0 is an in-row Start).
    /// Opening and closing apps take part of a slot (tiles.rs `weight`).
    fn slot(&self, i: usize) -> f32 {
        self.tile_origin()
            + self.ts.before(i) * (self.tile + GAP)
            + if i > 0 { self.lead() } else { 0.0 }
    }

    /// Rest geometry from the tile count and the bubbles; the next `step` lays the tiles out.
    fn relayout(&mut self) {
        let n = self.tiles.row_count();
        let k = self.mon.scale;
        let snap = |v: f32| (v * k).round() / k; // whole physical px: the glass image stays 1:1
        let start_split = self.start_split();
        let in_row = n - start_split as usize;
        let wl = std::mem::take(&mut self.wl);
        // Attached or full width: bubble widgets join the bar like dock widgets (no room for bubbles).
        let merge = self.shape == Shape::Full;
        // In the settings' order (`rank`), not the registry's: sorted once, filtered per place.
        let mut ranked: Vec<(usize, &WLay)> =
            wl.iter().enumerate().filter(|(_, l)| l.w > 0.0).collect();
        ranked.sort_by_key(|(_, l)| l.rank);
        let shown = |p: Place| {
            ranked.iter().copied().filter(move |(_, l)| {
                (if merge && l.place == Place::Bubble {
                    Place::Dock
                } else {
                    l.place
                }) == p
            })
        };
        // Widget boxes; an empty widget (width 0) takes no room and gets no separator. Down a
        // vertical bar `l.w` is its length down the bar (a column of cells: widgets/stack.rs).
        let bw = |l: &WLay| if l.w > 0.0 { l.w + 2.0 * WPAD } else { 0.0 };
        // The leading widgets belong to Start, whether it shares the apps' bubble or not.
        let before: f32 = shown(Place::BeforeStart).map(|(_, l)| bw(l) + WSEP).sum();
        self.before_w = if start_split { 0.0 } else { before };
        let mut tiles_w = if in_row == 0 {
            0.0
        } else {
            (self.slot(n) - GAP - self.tile_origin()).max(0.0)
        };
        let dock_w: f32 = shown(Place::Dock).map(|(_, l)| WSEP + bw(l)).sum();
        // The tray row: its slots, then the tray widgets (the clock).
        // TRAY_WPAD only once, after the last widget (the room before the bubble's edge).
        // Before tray widget j: its content TRAY_WGAP after the icons' last button (the box's WPAD
        // reaches back over it); between two widgets their boxes overlap by their WPADs, so their
        // hover backgrounds sit GAP apart.
        let tray_gap = |j: usize| {
            if j > 0 {
                GAP - 2.0 * WPAD
            } else if self.tray_w == 0.0 {
                0.0
            } else {
                TRAY_WGAP - WPAD
            }
        };
        // The desktop pill (`edge`) last after something else sits where Windows' strip does, near
        // the bubble's edge: no room after its box, its own padding given back too.
        let flush = |last: Option<&WLay>, alone: bool| !alone && last.is_some_and(|l| l.edge);
        let tray_end = if shown(Place::Tray).next().is_none() {
            0.0
        } else if flush(
            shown(Place::Tray).next_back().map(|(_, l)| l),
            self.tray_w == 0.0 && shown(Place::Tray).count() == 1,
        ) {
            -WPAD
        } else {
            TRAY_WPAD
        };
        let tray_area = self.tray_w
            + shown(Place::Tray)
                .enumerate()
                .map(|(j, (_, l))| tray_gap(j) + bw(l))
                .sum::<f32>()
            + tray_end;
        // Widget cards in order of first appearance, with their content widths.
        let mut cards: Vec<(&str, f32)> = Vec::new();
        for (_, l) in shown(Place::Bubble) {
            match cards.iter_mut().find(|c| c.0 == l.card) {
                Some(c) => c.1 += WSEP + bw(l),
                None => cards.push((&l.card, bw(l))),
            }
        }
        for c in &mut cards {
            let mine: Vec<&WLay> = shown(Place::Bubble)
                .map(|(_, l)| l)
                .filter(|l| l.card == c.0)
                .collect();
            if flush(mine.last().copied(), mine.len() == 1) {
                c.1 -= WPAD;
            }
        }
        // "Show desktop"'s pill by itself is all there is: no bubble around it, nor its padding.
        let bare: Vec<bool> = cards
            .iter()
            .map(|c| {
                let mut mine = shown(Place::Bubble)
                    .filter(|(_, l)| l.card == c.0)
                    .map(|(i, _)| i);
                let one = mine
                    .next()
                    .filter(|_| mine.next().is_none())
                    .and_then(|i| self.ui.get_wdata().row_data(i));
                one.is_some_and(|d| d.kind == "desktop" && d.n.row_data(0) == Some(0.0))
            })
            .collect();
        for (c, _) in cards.iter_mut().zip(&bare).filter(|(_, b)| **b) {
            c.1 -= 2.0 * self.pad;
        }
        let bare = |s: Seg| matches!(s, Seg::Card(n) if bare.get(n) == Some(&true));
        // The tray row follows the tiles (and dock widgets) inside the main row, or gets its own bubble with splitTray.
        let tray_split = self.split.1 && tray_area > 0.0;
        // At the bar's end, away from the tiles, it isn't part of a row in the middle (`far_w`).
        let tray_w = if tray_area > 0.0 && !tray_split {
            TRAY_GAP + tray_area
        } else {
            0.0
        };
        let (tray_in_row, far_w) = if self.far {
            (0.0, tray_w)
        } else {
            (tray_w, 0.0)
        };
        let at_end = self.left || self.far;
        // A floating bar keeps the "show desktop" strip at the right end of its rightmost bubble,
        // whichever that is (the main row, the tray's, a widget card): room for it after that one's content.
        let sd_wanted = self.floating && !at_end && self.sd_w > 0.0;
        let sd_idx = {
            let mut names: Vec<&str> = vec!["main"];
            if start_split {
                names.push("start");
            }
            if tray_split {
                names.push("tray");
            }
            names.extend(cards.iter().map(|c| c.0));
            bubble_order(&self.saved_order, &names)
                .last()
                .copied()
                .unwrap_or(0)
        };
        let sd_room = if sd_wanted && sd_idx == 0 {
            self.sd_w
        } else {
            0.0
        };
        self.row_w = 2.0 * self.pad + self.before_w + tiles_w + dock_w + tray_in_row + sd_room;
        // The room the main row has: the window less the other bubbles (and the "show desktop" strip
        // where it sits outside the row). Past it the apps keep a stretch of whole slots and scroll
        // in it, the arrows after it; the rest of the row (Start, widgets, tray) stays as it is.
        let others: Vec<f32> = [
            start_split.then_some(before + self.tile),
            tray_split.then_some(tray_area),
        ]
        .into_iter()
        .flatten()
        .chain(cards.iter().map(|c| c.1))
        .map(|w| w + 2.0 * self.pad)
        .collect();
        let avail = if self.floating {
            let sd = if (sd_wanted && sd_idx != 0) || at_end {
                self.sd_w
            } else {
                0.0
            };
            self.win_w
                - 2.0 * EDGE_GAP
                - others.iter().sum::<f32>()
                - BUBBLE_GAP * others.len() as f32
                - sd
        } else if self.left {
            self.win_w - self.sd_w
        } else {
            self.win_w - 2.0 * self.sd_w // centred: the strip at the window's end
        };
        let avail = if far_w > 0.0 {
            avail - far_w - self.pad
        } else {
            avail
        };
        let pitch = self.tile + GAP;
        let apps_span = if n > 1 {
            self.slot(n) - self.slot(1)
        } else {
            0.0
        };
        let need = self.row_w - avail;
        let fit = |need: f32| ((apps_span - need - ARROWS_W) / pitch).floor() * pitch;
        // Too few would be left: the bubbles run past the screen instead, the row as wide as it at most.
        let longer = need > 0.0
            && self.floating
            && !merge
            && !others.is_empty()
            && fit(need) < apps_span.min(KEEP_APPS * pitch);
        let need = if longer {
            self.row_w - (self.win_w - 2.0 * EDGE_GAP)
        } else {
            need
        };
        let vis = if need > 0.0 && apps_span > 0.0 {
            fit(need).max(pitch)
        } else {
            apps_span
        };
        self.scroll_max = (apps_span - vis).max(0.0);
        if self.scroll_max > 0.0 {
            tiles_w += ARROWS_W - self.scroll_max;
            self.row_w += ARROWS_W - self.scroll_max;
        }
        self.scroll_to = self.scroll_to.clamp(0.0, self.scroll_max);
        self.scroll = self.scroll.clamp(0.0, self.scroll_max);
        self.seg_w[0] = if start_split { before + self.tile } else { 0.0 };
        self.seg_w[1] = if tray_split { tray_area } else { 0.0 };
        let w = self.seg_w;
        let mut keys: Vec<(&str, Seg, f32)> = vec![("main", Seg::Main, self.row_w)];
        if w[0] > 0.0 {
            keys.push(("start", Seg::Start, w[0] + 2.0 * self.pad));
        }
        if tray_split {
            keys.push(("tray", Seg::Tray, w[1] + 2.0 * self.pad));
        }
        for (n, c) in cards.iter().enumerate() {
            keys.push((c.0, Seg::Card(n), c.1 + 2.0 * self.pad));
        }
        let sd_seg = sd_wanted.then(|| keys[sd_idx].1);
        if sd_wanted && sd_idx != 0 {
            keys[sd_idx].2 += self.sd_w;
        }
        let names: Vec<&str> = keys.iter().map(|k| k.0).collect();
        let items: Vec<(Seg, f32)> = bubble_order(&self.saved_order, &names)
            .into_iter()
            .map(|i| (keys[i].1, keys[i].2))
            .collect();
        let (mut to, ends) = if longer {
            long(self.win_w, &items)
        } else {
            (
                place(self.win_w, self.shape, self.main_at, &items),
                (0.0, 0.0),
            )
        };
        self.pan_ends = ends;
        self.pan_to = self.pan_to.clamp(ends.0, ends.1);
        self.pan = self.pan.clamp(ends.0, ends.1);
        // `to`, `target` and the slides are where they'd be with the apps in the middle; what's drawn, moved.
        let pan = snap(self.pan);
        let moved = |by: f32| move |p: &Placed| Placed { x: p.x + by, ..*p };
        if !self.floating {
            to = vec![Placed {
                seg: Seg::Main,
                x: 0.0,
                w: self.win_w,
            }]; // the only bubble, edge to edge
        }
        for p in &mut to {
            (p.x, p.w) = (snap(p.x), snap(p.w));
        }
        let same = self.target.len() == to.len()
            && to
                .iter()
                .all(|p| self.target.iter().any(|q| q.seg == p.seg));
        let main_of = |v: &[Placed]| v.iter().find(|p| p.seg == Seg::Main).copied();
        // While apps open or close the bar moves a little every frame: a running slide keeps
        // going to the live target, otherwise the bubbles follow it directly.
        // Cards go by number: after one came or went, where they were under the number they have now.
        let mut same = same;
        let reassigned = !self
            .cards
            .iter()
            .map(String::as_str)
            .eq(cards.iter().map(|c| c.0));
        if reassigned {
            let now = |p: &mut Placed| {
                if let Seg::Card(n) = p.seg
                    && let Some(key) = self.cards.get(n)
                {
                    p.seg = Seg::Card(cards.iter().position(|c| c.0 == key).unwrap_or(GONE + n));
                }
            };
            self.rest.iter_mut().for_each(now);
            same = false;
        }
        // A newly visible widget has no previous position.
        let at_once = self.placed.is_empty()
            || widget_appeared(&wl, &self.wbox, merge)
            || self.snap_until.is_some_and(|t| Instant::now() < t);
        self.ui.set_snap_widgets(at_once || reassigned);
        if at_once {
            self.slide = None;
        } else if !same || (self.target != to && !self.ts.fading()) {
            let old: Vec<Placed> = self.rest.iter().map(moved(pan)).collect();
            let (om, nm) = (
                main_of(&old).unwrap_or(to[0]),
                main_of(&to).unwrap_or(to[0]),
            );
            let mut from = old.clone();
            from.extend(
                to.iter()
                    .filter(|p| !old.iter().any(|q| q.seg == p.seg))
                    .map(|p| tucked(p, &om)),
            );
            let gone = old
                .iter()
                .filter(|q| !to.iter().any(|p| p.seg == q.seg))
                .map(|q| (*q, tucked(q, &nm)))
                .collect();
            self.slide = Some(Slide {
                from,
                gone,
                tray_x: (self.tray_split != tray_split).then_some(self.tray_x + pan),
                t0: Instant::now(),
            });
        }
        self.target = to.clone();
        let mut tray_t = None;
        let long = if self.apart { SLIDE_ISLANDS } else { SLIDE };
        let mut up = Vec::new(); // how far each bubble's glass is gone
        self.placed = match &self.slide {
            Some(sl) if sl.t0.elapsed() < long => {
                let t = glide(
                    sl.t0.elapsed().as_secs_f32() / long.as_secs_f32(),
                    self.apart,
                );
                self.ui.set_leaving_o((1.0 - 2.0 * t).max(0.0));
                tray_t = sl.tray_x.map(|x0| (x0 - pan, t));
                let lerp = |f: &Placed, p: &Placed| Placed {
                    seg: p.seg,
                    x: snap(f.x + (p.x - f.x) * t),
                    w: snap(f.w + (p.w - f.w) * t).max(0.0),
                };
                let mut v: Vec<Placed> = to
                    .iter()
                    .map(|p| lerp(sl.from.iter().find(|q| q.seg == p.seg).unwrap_or(p), p))
                    .collect();
                v.extend(sl.gone.iter().map(|(a, b)| lerp(a, b)));
                v.sort_by(|a, b| (a.x + a.w / 2.0).total_cmp(&(b.x + b.w / 2.0)));
                // A card comes and goes with its glass.
                let card = |p: &&Placed| matches!(p.seg, Seg::Card(_));
                up = v
                    .iter()
                    .map(|p| {
                        if sl.gone.iter().any(|g| g.0.seg == p.seg && card(&p)) {
                            t.min(1.0)
                        } else if sl.from.iter().any(|q| q.seg == p.seg && q.w == 0.0) {
                            (1.0 - t).max(0.0)
                        } else {
                            0.0
                        }
                    })
                    .collect();
                v
            }
            _ => {
                self.slide = None;
                if self.leaving.row_count() > 0 {
                    self.leaving.set_vec(Vec::new());
                }
                to
            }
        };
        if pan != 0.0 {
            self.placed = self.placed.iter().map(moved(-pan)).collect();
        }
        // The bubbles make room for a grown one; two on the way (one closes, another opens) add up.
        self.rest = self.placed.clone();
        self.layer.melt.clear();
        up.resize(self.rest.len(), 0f32);
        let mut melting = Vec::new();
        for &(slot, ends, t) in &self.grown {
            let Some(i) = bubble_of(&wl, cards.iter().map(|c| c.0), &self.rest, slot) else {
                continue;
            };
            let end = |x: i32| (x - self.win_rect.left) as f32 / k;
            // The panel pushes them as it goes; back past its bubble, they close in on it a little.
            let (l, r) = (self.rest[i].x, self.rest[i].x + self.rest[i].w);
            let (l, r) = if t > 0.0 {
                (l + (end(ends.0) - l) * t, r + (end(ends.1) - r) * t)
            } else {
                (end(ends.0), end(ends.1))
            };
            for (p, d) in self.placed.iter_mut().zip(part(&self.rest, i, l, r)) {
                p.x = snap(p.x + if t > 0.0 { d } else { (d * t).clamp(-5.0, 5.0) });
            }
            // Gone early, no pill nor its card in the panel: they melt into it.
            up[i] = up[i].max((t * 2.2).clamp(0.0, 1.0));
            if up[i] < 1.0 && !self.vert {
                melting.push(i);
            }
        }
        let out: Vec<_> = self
            .pouring
            .iter()
            .filter_map(|&(s, t)| Some((self.placed.iter().position(|p| p.seg == s)?, t)))
            .collect();
        for (i, t) in start_bubble(&self.placed)
            .map(|i| (i, self.poured))
            .into_iter()
            .chain(out)
        {
            up[i] = up[i].max((t * 2.2).min(1.0));
        }
        // Where they end up, with all of them moved.
        for i in melting {
            let at = |v: f32| (v * k).round() as i32;
            let b = self.placed[i];
            self.layer.melt.push((
                RECT {
                    left: at(b.x),
                    top: at(self.bar_y),
                    right: at(b.x + b.w),
                    bottom: at(self.bar_y + self.bar_h),
                },
                up[i] * MELT * k,
            ));
        }
        // What runs off the screen fades out by its edge.
        let off = |i: usize, free: f32| {
            if free < EDGE_FADE {
                ((self.placed[i].x - self.rest[i].x).abs() / EDGE_FADE).min(1.0)
            } else {
                0.0
            }
        };
        let cut = |free: f32| {
            if longer {
                ((EDGE_GAP - free) / EDGE_FADE).clamp(0.0, 1.0)
            } else {
                0.0
            }
        };
        let last = self.placed.len() - 1;
        let free = (
            self.placed[0].x,
            self.win_w - self.placed[last].x - self.placed[last].w,
        );
        self.layer.fade = (
            EDGE_FADE * k,
            off(0, free.0).max(cut(free.0)),
            off(last, free.1).max(cut(free.1)),
        );
        self.main = self
            .placed
            .iter()
            .position(|p| p.seg == Seg::Main)
            .unwrap_or(0);
        let m = self.placed[self.main];
        (self.bar_x, self.bar_w) = (m.x, m.w);
        // The row's reference point: everything that follows (tiles, magnifier, hit tests, drag,
        // previews, Start anchor, dock widgets) derives from it.
        self.row_cx = if self.left {
            m.x + self.row_w / 2.0
        } else if far_w > 0.0 {
            // In the middle until it would run into the tray: then it moves left, as Windows 11's.
            (m.x + m.w / 2.0).min(m.x + m.w - self.sd_w - self.pad - far_w - self.row_w / 2.0)
        } else {
            m.x + m.w / 2.0
        };
        let (first, last) = (self.placed[0], self.placed[self.placed.len() - 1]);
        self.group = (first.x, last.x + last.w);
        // The main bubble grows into the free gap to its neighbour (or up to 4 px from the window
        // edge); beyond that it pushes the neighbours (`step`).
        self.room = (
            self.main
                .checked_sub(1)
                .map_or(m.x - 4.0, |i| {
                    m.x - self.placed[i].x - self.placed[i].w - BUBBLE_GAP
                })
                .max(0.0),
            self.placed
                .get(self.main + 1)
                .map_or(self.win_w - m.x - m.w - 4.0, |p| {
                    p.x - m.x - m.w - BUBBLE_GAP
                })
                .max(0.0),
        );
        let bubbles = self.placed.iter().zip(&up).map(|(p, &up)| Bubble {
            x: p.x,
            w: p.w,
            gl: 0.0,
            gr: 0.0,
            gv: 0.0,
            up: if bare(p.seg) { 1.0 } else { up },
        });
        if self.bubbles.row_count() == self.placed.len() {
            bubbles
                .enumerate()
                .for_each(|(i, b)| self.bubbles.set_row_data(i, b)); // no reset mid-slide
        } else {
            self.bubbles.set_vec(bubbles.collect::<Vec<_>>());
        }
        let content = |s: Seg| {
            self.placed
                .iter()
                .find(|p| p.seg == s)
                .map_or(0.0, |p| p.x + if bare(s) { 0.0 } else { self.pad })
        };
        let ui = &self.ui;
        // Each widget's box: dock widgets after the tiles, tray widgets after the tray slots,
        // bubble widgets in their card, with separators between them.
        let row_x = self.row_cx - self.row_w / 2.0;
        let before_x = if start_split {
            content(Seg::Start)
        } else {
            row_x + self.pad
        };
        let start_x = before_x + before;
        ui.set_start_x(start_x);
        self.view = if self.scroll_max > 0.0 {
            (row_x + self.slot(1) - GAP / 2.0, vis)
        } else {
            (0.0, 0.0)
        };
        self.ui.set_view_x(self.view.0);
        self.ui.set_view_w(self.view.1);
        self.ui.set_arrows_w(ARROWS_W - GAP / 2.0);
        self.ui.set_can_back(self.scroll_to > 0.0);
        self.ui.set_can_on(self.scroll_to < self.scroll_max);
        // The "show desktop" strip is the last thing of the rightmost bubble: in the main row it
        // moves with the magnifier's push like the tray (`sd_mv` 0), in another bubble with that
        // bubble; on a left-aligned or attached bar it sits at the bar's end.
        let sd_bubble = sd_seg
            .filter(|&g| g != Seg::Main)
            .and_then(|g| self.placed.iter().find(|p| p.seg == g).map(|p| (g, *p)));
        (self.sd_x, self.sd_mv) = if !self.floating {
            (self.win_w - self.sd_w, 1)
        } else if at_end {
            (m.x + m.w - self.sd_w - 5.0, 1)
        } else if let Some((g, p)) = sd_bubble {
            (p.x + p.w - self.pad - self.sd_w + 4.0, self.side(g))
        } else {
            (row_x + self.row_w - self.pad - self.sd_w + 4.0, 0)
        };
        self.ui.set_sd_x(self.sd_x);
        self.ui.set_sd_mv(self.sd_mv);
        self.ui.set_sd_flush(!self.floating);
        self.tray_split = tray_split;
        // Left-aligned (or `far`), the tray sits at the bar's right end, away from the tiles: the magnifier
        // doesn't push it (1: the right-hand bubbles' push, always 0 with one bar).
        self.tray_mv = if tray_split {
            self.side(Seg::Tray)
        } else if at_end {
            1
        } else {
            0
        };
        let mut wbox = vec![(0.0, 0.0, 0); wl.len()];
        let mut seps: Vec<WPos> = Vec::new();
        let before_mv = if start_split {
            self.side(Seg::Start)
        } else {
            BEFORE_START
        };
        let mut at = before_x;
        for (i, l) in shown(Place::BeforeStart) {
            wbox[i] = (at, bw(l), before_mv);
            at += bw(l) + WSEP;
            seps.push(WPos {
                x: at - GAP - 7.0,
                mv: before_mv,
                ..Default::default()
            });
        }
        let mut at = row_x + self.tile_origin() + tiles_w;
        for (i, l) in shown(Place::Dock) {
            at += WSEP;
            seps.push(WPos {
                x: at - GAP - 7.0,
                ..Default::default()
            });
            wbox[i] = (at, bw(l), 0);
            at += bw(l);
        }
        self.tray_x = if tray_split {
            content(Seg::Tray)
        } else if at_end {
            m.x + m.w - self.pad - tray_area - self.sd_w
        } else {
            at + TRAY_GAP
        };
        if let Some((x0, t)) = tray_t {
            self.tray_x = snap(x0 + (self.tray_x - x0) * t); // between the row and its own bubble
        }
        let mut at = self.tray_x + self.tray_w;
        for (j, (i, l)) in shown(Place::Tray).enumerate() {
            at += tray_gap(j);
            wbox[i] = (at, bw(l), self.tray_mv);
            at += bw(l);
        }
        // How far each widget's bubble is gone.
        let mut wup = vec![0f32; wl.len()];
        for (n, c) in cards.iter().enumerate() {
            let mut at = content(Seg::Card(n));
            let mv = self.side(Seg::Card(n));
            let up = self
                .placed
                .iter()
                .position(|p| p.seg == Seg::Card(n))
                .map_or(0.0, |i| up[i]);
            for (j, (i, l)) in shown(Place::Bubble)
                .filter(|(_, l)| l.card == c.0)
                .enumerate()
            {
                if j > 0 {
                    at += WSEP;
                    seps.push(WPos {
                        x: at - GAP - 7.0,
                        mv,
                        up,
                        ..Default::default()
                    });
                }
                wup[i] = up;
                wbox[i] = (at, bw(l), mv);
                at += bw(l);
            }
        }
        let wpos: Vec<WPos> = wbox
            .iter()
            .zip(&wl)
            .zip(wup)
            .map(|((&(x, w, mv), l), up)| WPos {
                x: x + WPAD,
                w: if w > 0.0 { l.w } else { 0.0 },
                mv,
                up,
            })
            .collect();
        if !self.wpos.iter().eq(wpos.iter().cloned()) {
            self.wpos.set_vec(wpos);
        }
        if !self.wseps.iter().eq(seps.iter().cloned()) {
            self.wseps.set_vec(seps);
        }
        self.wbox = wbox;
        self.cards = cards.iter().map(|c| c.0.to_owned()).collect();
        self.wl = wl;
        let ui = &self.ui;
        ui.set_tray_x(self.tray_x);
        ui.set_tray_mv(self.tray_mv);
        ui.set_tray_y(self.bar_y + (self.bar_h - TRAY_H) / 2.0);
        ui.set_bar_x(self.bar_x);
        ui.set_bar_w(self.bar_w);
        ui.set_hit_x(self.group.0);
        ui.set_hit_w(self.group.1 - self.group.0);
        // Attached, full-width bars (the Windows templates, Shape::Full) reserve a strip: every
        // pixel of the bar is dock territory, even the faded ones, so the bar never feels
        // unclickable. Floating docks stay per-bubble: their empty gaps are really transparent,
        // so clicks pass through to whatever is behind (a maximized app, the desktop).
        // No solid overrides: only pixels the dock actually drew (alpha >= 16) take the click.
        // Transparent gaps and faded backgrounds are really transparent, so clicks fall through to
        // the app behind instead of hitting the dock's invisible ghost.
        self.layer.solid_rects(&[]);
        // Rest centres relative to the row centre (what the magnifier works in); a split Start sits in its bubble.
        let start_cx = start_x + self.tile / 2.0;
        // Scrolled apps move by the scroll; Start (row 0) stays.
        self.centers = (0..n)
            .map(|i| if i == 0 && start_split { start_cx } else { row_x + self.slot(i) + self.tile * self.ts.weight(i) / 2.0 - if i > 0 { self.scroll } else { 0.0 } } - self.row_cx)
            .collect();
        // Separator line: 1 px, 6 px margin and a gap before the first app.
        self.ui.set_sep_on(self.ts.sep > 0.0 && !start_split);
        self.ui.set_sep_x(row_x + self.slot(1) - GAP - 7.0);
        self.moving = true;
    }

    /// The widgets whose bubbles are grown into their panels, or on the way (`Registry::grown`): the
    /// others make room and their glass gives way to the panel behind.
    pub fn part(&mut self, by: impl Iterator<Item = (usize, (i32, i32), f32)> + Clone) {
        if !self.grown.iter().copied().eq(by.clone()) {
            self.grown = by.collect();
            self.drawn = None; // its bubble goes with the panel, at its pace
            self.relayout();
        }
    }

    /// Start is `t` of the way out of its island, the other panels as much as `other` says out of theirs.
    pub fn pour(&mut self, t: f32, other: Vec<(Seg, f32)>) {
        if t != self.poured || other != self.pouring {
            (self.poured, self.pouring) = (t, other);
            self.drawn = None;
            self.relayout();
        }
    }

    /// It doesn't all fit: its apps scroll, or something runs past the screen.
    pub fn tight(&self) -> bool {
        self.scroll_max > 0.0
            || self
                .islands()
                .iter()
                .any(|b| b.0 < self.win_rect.left + 4 || b.1 > self.win_rect.right - 4)
    }

    /// Its bubbles from left to right: where each starts and ends, screen px.
    pub fn islands(&self) -> Vec<(i32, i32)> {
        let mut v: Vec<_> = self
            .placed
            .iter()
            .map(|p| (self.screen(p.x, 0.0).x, self.screen(p.x + p.w, 0.0).x))
            .collect();
        v.sort_unstable();
        v
    }

    /// The glass of a picture of the monitor, not of this PC's wallpaper (as `refresh_glass`, without its blur).
    #[cfg(test)]
    pub fn glass_over(&mut self, wall: &slint::SharedPixelBuffer<slint::Rgba8Pixel>) {
        let r = self.win_rect;
        let mut px = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(
            (r.right - r.left) as u32,
            (r.bottom - r.top) as u32,
        );
        let from = &wall.as_slice()[(r.top as u32 * wall.width()) as usize..];
        for (d, s) in px.make_mut_slice().iter_mut().zip(from) {
            let [r, g, b] =
                crate::bar::glass::shade([s.r, s.g, s.b].map(|c| c as f32 / 255.0), &self.glass)
                    .map(|c| (c * 255.0) as u8);
            *d = slint::Rgba8Pixel { r, g, b, a: 255 };
        }
        self.ui
            .set_glass_image(slint::Image::from_rgba8_premultiplied(px));
        self.ui.set_tint(Color::from_argb_u8(0, 0, 0, 0));
    }

    /// Island `s`, for a panel to pour out of, as drawn now. None: another design, a vertical bar, or
    /// it's hidden.
    pub fn island(&self, s: Seg) -> Option<Origin> {
        let p = self
            .placed
            .iter()
            .find(|p| p.seg == s)
            .filter(|_| self.apart && !self.vert && !self.hidden)?;
        Some(self.origin(self.screen_rect(p.x, self.bar_y, p.x + p.w, self.bar_y + self.bar_h)))
    }

    /// The one Start's button is in.
    pub fn start_origin(&self) -> Option<Origin> {
        self.island(self.placed.get(start_bubble(&self.placed)?)?.seg)
    }

    /// The one with the apps; with none, Start's.
    pub fn apps_island(&self) -> Option<(Seg, Origin)> {
        let s = self
            .placed
            .iter()
            .find(|p| p.seg == Seg::Main && p.w > 20.0)
            .map_or(Seg::Start, |p| p.seg);
        Some((s, self.island(s)?))
    }

    /// The one at screen x `at` (the nearest), and the middle of what's there: a widget, else `at`.
    pub fn island_at(&self, at: i32) -> Option<(Seg, Origin, i32)> {
        let k = self.mon.scale;
        let x = (at - self.win_rect.left) as f32 / k;
        let s = self.placed.iter().min_by(|a, b| {
            let far = |p: &Placed| (p.x - x).max(x - p.x - p.w).max(0.0);
            far(a).total_cmp(&far(b))
        })?;
        let mid = self
            .wbox
            .iter()
            .find(|b| x >= b.0 && x < b.0 + b.1)
            .map_or(at, |b| {
                self.win_rect.left + ((b.0 + b.1 / 2.0) * k).round() as i32
            });
        Some((s.seg, self.island(s.seg)?, mid))
    }

    /// Widget `slot`'s bubble on screen: as drawn now, and at rest.
    pub fn bubble(&self, slot: usize) -> Option<(RECT, RECT)> {
        let i = bubble_of(
            &self.wl,
            self.cards.iter().map(String::as_str),
            &self.rest,
            slot,
        )?;
        let on = |p: &Placed| self.screen_rect(p.x, self.bar_y, p.x + p.w, self.bar_y + self.bar_h);
        Some((on(&self.placed[i]), on(&self.rest[i])))
    }

    /// Message `m` is a press (or its release) while the bubbles make room, on one going past: it
    /// would do what happens to be there. Only the growing one's counts, to turn it back.
    pub fn passing(&mut self, m: Msg) -> bool {
        match m {
            Msg::Down(_, x, _) => {
                let x = x as f32 / self.mon.scale;
                let on = |g: &(usize, (i32, i32), f32)| {
                    bubble_of(
                        &self.wl,
                        self.cards.iter().map(String::as_str),
                        &self.placed,
                        g.0,
                    )
                    .is_some_and(|i| {
                        x >= self.placed[i].x && x < self.placed[i].x + self.placed[i].w
                    })
                };
                self.deaf = self.grown.iter().any(|g| g.2 < 0.95) && !self.grown.iter().any(on);
                self.deaf
            }
            Msg::Up(..) => std::mem::take(&mut self.deaf),
            _ => false,
        }
    }

    /// The tray row's length along the bar changed (0: no tray).
    pub fn set_tray_width(&mut self, w: f32) {
        if w != self.tray_w {
            self.tray_w = w;
            self.relayout();
        }
    }

    pub fn set_tray_grab(&mut self, on: bool) {
        self.tray_grab = on;
    }

    pub fn tray_ctx(&self) -> TrayCtx {
        // The bubble the tray lives in: its own with splitTray (clicks there are not "outside").
        let (bx, bw) = self
            .placed
            .iter()
            .find(|p| p.seg == Seg::Tray && self.tray_split)
            .map_or((self.bar_x, self.bar_w), |p| (p.x, p.w));
        let start = self.screen(self.tray_x + self.tray_dx, 0.0);
        TrayCtx {
            mon: self.mon.rect,
            scale: self.mon.scale,
            edge: self.pos,
            bar: self.screen_rect(bx, self.bar_y, bx + bw, self.bar_y + self.bar_h),
            left: if self.vert { start.y } else { start.x },
        }
    }

    /// The Start menu is open (its button stays lit in the Windows 10 look).
    pub fn set_start_open(&self, on: bool) {
        self.ui.set_start_open(on);
    }

    /// Screen x of the Start tile's left edge (at rest, not magnified); its top's screen y on a
    /// vertical bar.
    pub fn start_x(&self) -> i32 {
        let c = self.centers.first().copied().unwrap_or(0.0);
        let p = self.screen(self.row_cx + c - self.icon / 2.0, 0.0);
        if self.vert { p.y } else { p.x }
    }

    /// One animation frame. `sweep`: synthetic pointer (-1..1 across the row) for measuring.
    /// True while it still animates.
    pub fn step(&mut self, dt: f32, sweep: Option<f32>) -> bool {
        if !self.moving && sweep.is_none() {
            return false;
        }
        // Scrolled apps, and a bar longer than its screen, glide to where they were sent.
        let scrolling = self.scroll != self.scroll_to || self.pan != self.pan_to;
        let nearer = |at: f32, to: f32| {
            if (to - at).abs() < 0.5 {
                to
            } else {
                at + (to - at) * (1.0 - (-dt / 0.06).exp())
            }
        };
        self.scroll = nearer(self.scroll, self.scroll_to);
        self.pan = nearer(self.pan, self.pan_to);
        if self.slide.is_some() || self.ts.fading() || scrolling {
            self.relayout(); // the next frame of the bubbles' glide / of the slots opening or closing / of the scroll
        }
        // On only with the pointer over the icons (`over_row`); a dragged tile lets the others
        // rest, and nothing moves under a drag of the bar's pieces.
        let x = match (sweep, self.pointer) {
            _ if self.ts.drag.is_some() || self.arr.is_some() || !self.grown.is_empty() => None,
            (Some(f), _) => Some(f * self.row_w / 2.0),
            (None, Some(p)) if self.over_row(p) => Some(p.0 - self.row_cx),
            _ => None,
        };
        // A split-off Start is outside the row: its own `smag` with max 1.0, so it never grows
        // (and in the row's chain the growth of the apps before the pointer would slide it).
        let s = self.start_split() as usize;
        let n = self.centers.len();
        let moving = self
            .mag
            .step(&self.centers[s..], x, self.tile, self.max_scale, dt)
            | self.smag.step(&self.centers[..s], x, self.tile, 1.0, dt)
            | self.ts.step(dt);
        // The bubble's room for the magnified row: all of it as far as the icons have zoomed in,
        // so it doesn't resize while the pointer moves along them.
        if self.reach.0 != self.centers[s..] || self.reach.1 != self.tile {
            self.reach = (
                self.centers[s..].to_vec(),
                self.tile,
                crate::bar::magnify::reach(&self.centers[s..], self.tile),
            );
        }
        let g = if self.scroll_max == 0.0 {
            (self.max_scale - 1.0) * self.mag.amount()
        } else {
            0.0
        };
        self.grow = (g * self.reach.2.0, g * self.reach.2.1);
        let m = self.placed[self.main];
        let k = self.mon.scale;
        // The bubble widens to hold every tile of its row, magnified or just pushed aside by
        // one (the end tiles move out without growing). Its height never changes: magnified
        // icons rise out of it.
        // Scrolled apps stay in their stretch (clipped there): nothing grows or pushes for them.
        let (mut gl, mut gr, mut last_dx) = (0f32, 0f32, 0f32);
        // The room to the screen's edges (4 px short of them); one that already runs past them has all it needs.
        let edge = if self.pan_ends != (0.0, 0.0) {
            (f32::MAX, f32::MAX)
        } else {
            (self.group.0 - 4.0, self.win_w - self.group.1 - 4.0)
        };
        // Keep the leading widgets clear of the enlarged Start tile. At the screen edge
        // any excess growth goes to the right instead of pushing a widget off screen.
        let mut before_dx = 0.0;
        if self.before_w > 0.0 && n > 0 && self.scroll_max == 0.0 {
            let first = self.mag_at(0, 0).0;
            let delta = (first - (self.row_cx + self.centers[0] - self.icon / 2.0)).min(0.0);
            let room = self.room.0 + if self.main > 0 { edge.0.max(0.0) } else { 0.0 };
            let margin = self.row_cx - self.row_w / 2.0 - m.x;
            before_dx = delta.max(-(room + margin).max(0.0));
            if before_dx > delta {
                for offset in &mut self.mag.offsets {
                    *offset += before_dx - delta;
                }
            }
            gl = (-before_dx - margin).max(0.0);
        }
        if self.before_dx != before_dx {
            self.before_dx = before_dx;
            self.ui.set_before_dx(before_dx);
        }
        for i in (s..n).filter(|_| self.scroll_max == 0.0) {
            let (x, size) = self.mag_at(i, s);
            gl = gl.max(m.x + self.pad + 5.0 - x);
            gr = gr.max(x + size + self.pad + 5.0 - (m.x + m.w));
            last_dx = x + size - (self.row_cx + self.centers[i] + self.icon / 2.0);
        }
        // At least the room the magnified row may need anywhere along it (measured from the end
        // tiles at rest), so moving along the icons doesn't resize the bubble.
        if n > s && self.scroll_max == 0.0 {
            let (first, last) = (
                self.row_cx + self.centers[s] - self.icon / 2.0,
                self.row_cx + self.centers[n - 1] + self.icon / 2.0,
            );
            gl = gl.max(m.x + self.pad + 5.0 - first + self.grow.0);
            gr = gr.max(last + self.pad + 5.0 - (m.x + m.w) + self.grow.1);
        }
        // What follows the tiles in the main row (dock widgets, the in-row tray) moves with the
        // last tile when the magnifier pushes it right, instead of being covered by it.
        let row_dx = if n > s { last_dx.max(0.0) } else { 0.0 };
        gr = gr.max(self.row_cx + self.row_w / 2.0 + row_dx - (m.x + m.w));
        // Past the free gap beside it, the bubbles on that side move out of the way, each as a
        // whole (up to 4 px from the window edge).
        let out = |g: f32, free: f32, edge: f32| (g - free).clamp(0.0, edge.max(0.0));
        let push = (
            out(gl, self.room.0, if self.main > 0 { edge.0 } else { 0.0 }),
            out(
                gr,
                self.room.1,
                if self.main + 1 < self.placed.len() {
                    edge.1
                } else {
                    0.0
                },
            ),
        );
        let (gl, gr) = (
            gl.clamp(0.0, self.room.0 + push.0),
            gr.clamp(0.0, self.room.1 + push.1),
        );
        if (row_dx, push) != (self.row_dx, self.push) {
            (self.row_dx, self.push) = (row_dx, push);
            self.ui.set_row_dx(row_dx);
            self.ui.set_ldx(-push.0);
            self.ui.set_rdx(push.1);
        }
        self.tray_dx = self.dx(self.tray_mv);
        for (i, p) in self.placed.iter().enumerate() {
            let (x, g) = match i.cmp(&self.main) {
                std::cmp::Ordering::Less => (p.x - push.0, (0.0, 0.0)),
                std::cmp::Ordering::Equal => (p.x, (gl, gr)),
                std::cmp::Ordering::Greater => (p.x + push.1, (0.0, 0.0)),
            };
            if let Some(mut b) = self.bubbles.row_data(i)
                && (b.x, b.gl, b.gr, b.gv) != (x, g.0, g.1, 0.0)
            {
                (b.x, b.gl, b.gr, b.gv) = (x, g.0, g.1, 0.0);
                self.bubbles.set_row_data(i, b);
            }
        }
        let start_dx = self.dx(self.side(Seg::Start));
        let (mut start_r, mut app_l) = (0f32, 0f32);
        for i in 0..n {
            let (x, size) = self.mag_at(i, s);
            let x = if i < s { x + start_dx } else { x }; // a split Start rides with its bubble
            let (px, psize, dy, a) = self.ts.place(i, x + size / 2.0, size); // fade, glide, drag
            // Whole physical pixels, and the icon resampled to exactly that: drawn 1:1.
            let phys = (psize * k).round().max(1.0);
            let psize = phys / k;
            let src = &self.ts.src[i];
            // A styled icon's image has room for its effects around it: that much bigger, the
            // room even so the icon inside stays on whole pixels (apps.slint draws it 1:1).
            let room = self.ts.room.get(i).copied().unwrap_or(1.0);
            let out = crate::apps::with_room(phys as u32, room) as f32;
            let img = if src.size().width == 0 {
                src.clone()
            } else {
                self.sizes.get(self.ts.id(i), src, out as u32)
            };
            if let Some(mut row) = self.tiles.row_data(i) {
                if row.x != px || row.size != psize || row.dy != dy || row.a != a || row.img != img
                {
                    (row.x, row.size, row.dy, row.a, row.img) = (px, psize, dy, a, img);
                    self.tiles.set_row_data(i, row);
                }
            }
            match i {
                0 => start_r = x + size,
                1 => app_l = x,
                _ => {}
            }
        }
        self.place_caps();
        // The separator stays halfway between Start and the first app while they move.
        if self.ts.sep > 0.0 && s == 0 && n > 1 && self.scroll_max == 0.0 {
            let sx = ((start_r + app_l) / 2.0).round();
            if sx != self.ui.get_sep_x() {
                self.ui.set_sep_x(sx);
            }
        }
        self.ui
            .set_hover((self.pointer.is_some() || sweep.is_some()) && self.grown.is_empty()); // (else the panel's pointer)
        let hov = match self.hovered {
            Some(h)
                if self.pointer.is_some()
                    && self.ts.drag.is_none()
                    && !self.no_label
                    && !apps::start_open() =>
            {
                h as i32
            }
            _ => -1,
        };
        self.ui.set_hov(hov);
        if hov >= 0 && hov != self.ui.get_lab() {
            self.ui.set_lab(hov);
        }
        let moving = moving
            || self.slide.is_some()
            || self.scroll != self.scroll_to
            || self.pan != self.pan_to;
        self.moving = moving;
        self.arr_sync(); // the grips follow the bubbles' glide
        if !moving && self.pointer.is_none() {
            self.sizes.clear();
        }
        moving || sweep.is_some()
    }

    /// Open folders' capsules, from their tiles as drawn now: from the folder's tile to its last
    /// app's (a dragged one doesn't stretch it), faded with its apps.
    fn place_caps(&mut self) {
        const PAD: f32 = 5.0;
        let drag = self.ts.drag.and_then(|id| self.ts.row_of(id));
        let mut caps: Vec<Cap> = Vec::new();
        let mut cur: Option<Cap> = None;
        let s = self.icon + 8.0;
        let end = |cur: &mut Option<Cap>, caps: &mut Vec<Cap>| {
            if let Some(c) = cur.take().filter(|c| c.a > 0.0) {
                caps.push(c);
            }
        };
        for i in 1..self.tiles.row_count() {
            let Some(r) = self.tiles.row_data(i) else {
                continue;
            };
            match r.fold {
                3 => {
                    if let Some(c) = cur.as_mut().filter(|_| Some(i) != drag) {
                        c.w = (r.x + r.size + PAD - c.x).max(c.w);
                        c.a = c.a.max(r.a);
                    }
                }
                f => {
                    end(&mut cur, &mut caps);
                    if f == 1 || f == 2 {
                        cur = Some(Cap {
                            x: r.x - PAD,
                            w: r.size + 2.0 * PAD,
                            s,
                            tint: r.ftint,
                            tinted: r.ftinted,
                            a: 0.0,
                        });
                    }
                }
            }
        }
        end(&mut cur, &mut caps);
        let same = caps.len() == self.caps.row_count()
            && caps
                .iter()
                .enumerate()
                .all(|(i, c)| self.caps.row_data(i).as_ref() == Some(c));
        if !same {
            self.caps.set_vec(caps);
        }
    }

    /// A dragged tile is held on the middle of row `k` (None: on none). See `hold`.
    pub(super) fn hold_on(&mut self, k: Option<usize>) {
        if k == self.hold {
            return;
        }
        self.hold = k;
        self.armed.set(None);
        self.ui.set_merge(-1);
        self.hold_t.stop();
        self.spring_t.stop();
        let Some(k) = k else { return };
        let (armed, ui) = (self.armed.clone(), self.ui.as_weak());
        self.hold_t
            .start(slint::TimerMode::SingleShot, HOLD_MERGE, move || {
                armed.set(Some(k));
                if let Some(ui) = ui.upgrade() {
                    ui.set_merge(k as i32);
                }
            });
        if self.springs && self.tiles.row_data(k).is_some_and(|r| r.fold == 1) {
            let (armed, ui, key) = (self.armed.clone(), self.ui.as_weak(), self.mon.key.clone());
            self.spring_t
                .start(slint::TimerMode::SingleShot, HOLD_SPRING, move || {
                    armed.set(None);
                    if let Some(ui) = ui.upgrade() {
                        ui.set_merge(-1);
                    }
                    crate::apps::folder::ask(crate::apps::folder::Ask::OpenAt(key.clone(), k - 1));
                });
        }
    }

    /// The row the drag was dropped on, if it was held there long enough.
    pub(super) fn take_armed(&mut self) -> Option<usize> {
        let a = self.armed.get().filter(|&a| Some(a) == self.hold);
        self.hold_on(None);
        a
    }

    /// App tile `i` came out of a folder's panel with the pointer, which that panel's window keeps:
    /// it is dragged from now on with `carry`, until `let_go`.
    pub fn grab(&mut self, i: usize) {
        self.ts.grab(i + 1);
    }

    /// The pointer of a `grab` moved to screen point `p`.
    pub fn carry(&mut self, p: POINT) -> Option<Action> {
        let (x, y) = (p.x - self.layer.pos.x, p.y - self.layer.pos.y);
        let act = self.on_msg(Msg::Move(x, y));
        // Beside the bar it is only out of its folder: it goes into another (or back) on the bar.
        let across = if self.vert { x } else { y } as f32 / self.mon.scale;
        if across < self.bar_y || across >= self.bar_y + self.bar_h {
            self.hold_on(None);
        }
        act
    }

    /// A `grab` ends: the app tiles it was dropped on, if held there (as `Action::Drop`).
    pub fn let_go(&mut self) -> Option<(usize, usize)> {
        let from = self.ts.row_of(self.ts.drag?);
        let onto = self.take_armed();
        self.ts.release(None);
        _ = self.on_msg(Msg::Leave);
        from.zip(onto)
            .filter(|&(a, b)| a > 0 && b > 0)
            .map(|(a, b)| (a - 1, b - 1))
    }

    /// Row `k` can take dragged row `from` (made a folder with it, or into it): an app onto an app
    /// on the bar or onto a folder; not Start, not a folder onto anything, not an app in an open
    /// folder (that's a move among its apps).
    pub(super) fn can_merge(&self, from: usize, k: usize) -> bool {
        let (Some(a), Some(b)) = (self.tiles.row_data(from), self.tiles.row_data(k)) else {
            return false;
        };
        k > 0
            && from != k
            && a.kind == 0
            && (a.fold == 0 || a.fold == 3)
            && b.kind == 0
            && b.fold < 3
            && b.a >= 0.99
    }

    /// What moves by itself keeps to its own rate (`rate`) though a menu or a panel opening has the
    /// loop going at the display's: the rings drew the whole bar again 240 times a second meanwhile.
    pub fn render(&mut self) {
        if self.hidden {
            return;
        }
        self.waves();
        let (rate, now) = (self.rate(), std::time::Instant::now());
        self.owed = rate < self.mon.hz
            && self.layer.win.has_active_animations()
            && self
                .drawn
                .is_some_and(|t| (now - t).as_secs_f32() < 0.8 / rate as f32);
        if !self.owed {
            if self.layer.render() {
                self.drawn = Some(now);
            }
            self.follow_glass();
        } else {
            self.layer.relay();
        }
    }

    /// Media's waves, many times a second, laid over the bar instead of having Slint go through all of
    /// it for them. Slint draws them where that isn't enough: a vertical bar, one being arranged or
    /// that runs past the screen, a monitor at another scale.
    fn waves(&mut self) {
        let mut v = Vec::new();
        let own = !self.vert
            && self.arr.is_none()
            && self.leaving.row_count() == 0
            && self.pan_ends == (0.0, 0.0)
            && (0..self.wpos.row_count()).all(|i| self.wave(i, &mut v));
        if !own {
            v.clear();
        }
        self.ui.global::<crate::ui::Bar>().set_waves(own);
        self.layer.lay(v);
    }

    /// Widget `i`'s waves, if it has them, to `to` (media.slint `Spr`: its numbers). False: Slint has to.
    fn wave(&self, i: usize, to: &mut Vec<Over>) -> bool {
        let Some(p) = self.wpos.row_data(i).filter(|p| p.w > 0.0 && p.up < 1.0) else {
            return true;
        };
        let Some(d) = self
            .ui
            .get_wdata()
            .row_data(i)
            .filter(|d| d.kind == "media")
        else {
            return true;
        };
        let Some(img) = d
            .live
            .row_data(0)
            .and_then(|w| w.to_rgba8())
            .filter(|b| b.width() > 0)
        else {
            return true;
        };
        let (k, n) = (self.mon.scale, |j: usize| d.n.row_data(j).unwrap_or(0.0));
        let dx = match p.mv {
            -2 => self.ui.get_before_dx(),
            0 => self.ui.get_row_dx(),
            m if m < 0 => self.ui.get_ldx(),
            _ => self.ui.get_rdx(),
        };
        for b in (0..n(0) as usize)
            .map(|j| 32 + j * 13)
            .filter(|b| n(b + 1) < 0.0)
        {
            if (n(b + 6) * k).round() != img.width() as f32
                || (n(b + 7) * k).round() != img.height() as f32
            {
                return false;
            }
            let (fg, accent) = (self.ui.get_fg(), self.ui.get_accent());
            let tint = match n(b + 8) as i32 {
                0 => None,
                1 => Some([fg.red(), fg.green(), fg.blue()]),
                2 => Some([accent.red(), accent.green(), accent.blue()]),
                3 => Some([255; 3]),
                _ => Some([n(b + 9), n(b + 10), n(b + 11)].map(|c| c.round() as u8)),
            };
            let idle = if n(1) == 1.0 { 0.45 } else { 1.0 };
            let at = |v: f32| (v * k).round() as i32;
            to.push(Over {
                at: (at(p.x + dx + n(b + 4)), at(self.bar_y + n(b + 5))),
                img: img.clone(),
                tint,
                opacity: n(b + 12) * idle * (1.0 - p.up),
            });
        }
        true
    }

    /// The refresh rate to draw at (None: still). The monitor's while the bar itself moves or the
    /// pointer does something on it (resting there it doesn't: the rings went at 240 under it);
    /// what animates by itself (a widget's ring gliding to its next sample) looks the same at 60
    /// and costs a fraction of 144 or 240. Hidden (a fullscreen app has the
    /// monitor) it isn't drawn, so an animation cut halfway would never end: still.
    pub fn animating(&self) -> Option<u32> {
        let moves = self.tuck.moving()
            || self.moving
            || self.owed
            || self.layer.win.has_active_animations();
        (moves && !self.hidden).then(|| self.rate())
    }

    /// The rate [`Dock::animating`] draws at.
    fn rate(&self) -> u32 {
        if self.tuck.moving()
            || self.moving
            || (self.touched.is_some_and(|t| t.elapsed() < TOUCH)
                && self.layer.win.has_active_animations())
        {
            return self.mon.hz;
        }
        // A ring's glide moves its end less than a pixel a frame: half as many look the same.
        let most = if self.calm.is_some_and(|t| t > std::time::Instant::now()) {
            30
        } else {
            60
        };
        // A whole part of the display's rate, so each frame stays up as long as the last: 60 on
        // one of 144 fell on every second refresh, then a third.
        self.mon.hz / self.mon.hz.div_ceil(most).max(1)
    }

    /// The widgets' data changed: unless something else was moving, what moves next is their glide
    /// (ring.slint: 700 ms).
    pub fn glide(&mut self, now: std::time::Instant) {
        if self.calm.is_some_and(|t| t > now) || !self.layer.win.has_active_animations() {
            self.calm = Some(now + std::time::Duration::from_millis(750));
        }
    }

    /// A fullscreen app took / left this monitor.
    pub fn set_full(&mut self, full: bool) {
        let was = self.covered();
        self.full = full;
        if was && !self.covered() {
            // The app let go of the monitor: take the bar back at once. The tuck would
            // otherwise keep it gone until the pointer finds the edge again.
            self.reveal();
            self.grace = Some(Instant::now() + Duration::from_millis(2500));
            return;
        }
        if self.covered() || !self.auto.0 {
            self.set_hidden(self.covered());
        }
    }

    /// A fullscreen app has the monitor and the bar doesn't show over it.
    pub fn covered(&self) -> bool {
        self.full && self.auto != (true, true)
    }

    /// A fullscreen app has this monitor (the bar may still show over it with `autoHideFull`).
    pub fn fullscreen(&self) -> bool {
        self.full
    }

    /// Hiding by itself: one frame of going or coming back. `busy`: something of the bar's is open.
    /// When to look again (None: with the next event).
    pub fn tuck(&mut self, busy: bool, now: Instant, dt: f32) -> Option<Duration> {
        // The edge band the pointer must be in to call the bar back: the same depth as the
        // transparent gap the floating dock leaves at the screen edge (`EDGE_GAP`).
        let gap_px = (EDGE_GAP * self.mon.scale).round() as i32;
        if self.smart {
            // Smart: up and on top until a maximized app has this monitor (or a fullscreen one:
            // `covered`), then away until that app lets go. To bring it back, the pointer must
            // touch the screen edge (like the Windows taskbar), not just hover where the bar was.
            if now >= self.maxcov_at {
                self.maxcov_at = now + Duration::from_millis(200);
                self.maxcov = zlagdock_core::shell::apps::any_maximized(self.layer.hwnd.0 as isize);
            }
            let mut p = POINT::default();
            unsafe { _ = windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut p) };
            let at_edge = {
                let r = taskbar::strip_of(self.mon.rect, self.pos, gap_px);
                (r.left..r.right).contains(&p.x) && (r.top..r.bottom).contains(&p.y)
            };
            let on_bar = self.pointer.is_some() || at_edge;
            self.line = None;
            self.layer.shift(POINT::default(), 255);
            // A panel or menu open on the bar keeps it up while the user is using it.
            self.set_hidden((self.maxcov || self.covered()) && !on_bar && !busy);
            return Some(Duration::from_millis(200));
        }
        if self.covered() || !self.auto.0 {
            self.tuck = if self.auto.0 {
                Tuck::GONE
            } else {
                Tuck::default()
            };
            self.line = None;
            self.layer.shift(POINT::default(), 255);
            self.set_hidden(self.covered());
            return None;
        }
        let (m, at) = (self.mon.rect, self.pos);
        if self.grace.is_some_and(|g| now >= g) {
            self.grace = None;
        }
        // How far the bar goes off screen, and the edge band that calls it back (`gap_px`: the
        // same transparent bottom gap the floating dock leaves, `EDGE_GAP`).
        let deep = ((self.bar_h + 2.0 * self.gap) * self.mon.scale).round() as i32;
        let line = taskbar::strip_of(m, at, gap_px);
        let near = {
            // Auto: only the screen edge band brings the bar back, like the Windows taskbar.
            // While visible, being over the bar keeps it (busy covers pointer/menus/drag).
            let r = if self.tuck.gone {
                taskbar::strip_of(m, at, gap_px)
            } else {
                taskbar::strip_of(m, at, deep)
            };
            let mut p = POINT::default();
            unsafe { _ = windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut p) };
            (r.left..r.right).contains(&p.x) && (r.top..r.bottom).contains(&p.y)
        };
        // Just uncovered (`set_full`): stay up a while, the pointer anywhere or nowhere.
        let near = near || self.grace.is_some_and(|g| now < g);
        let busy = busy || self.pointer.is_some() || self.arr.is_some() || self.ts.drag.is_some();
        let wait = self.tuck.step(near, busy, now, dt);
        // Off the edge of the screen; with another monitor right there it fades in its place instead.
        let t = self.tuck.at();
        let (far, beyond) = match at {
            Position::Bottom => (
                POINT { x: 0, y: deep },
                RECT {
                    top: m.bottom,
                    bottom: m.bottom + deep,
                    ..m
                },
            ),
            Position::Top => (
                POINT { x: 0, y: -deep },
                RECT {
                    top: m.top - deep,
                    bottom: m.top,
                    ..m
                },
            ),
            Position::Left => (
                POINT { x: -deep, y: 0 },
                RECT {
                    left: m.left - deep,
                    right: m.left,
                    ..m
                },
            ),
            Position::Right => (
                POINT { x: deep, y: 0 },
                RECT {
                    left: m.right,
                    right: m.right + deep,
                    ..m
                },
            ),
        };
        if t == 0.0 || taskbar::on_a_monitor(beyond) {
            self.layer
                .shift(POINT::default(), ((1.0 - t) * 255.0).round() as u8);
        } else {
            self.layer.shift(
                POINT {
                    x: (far.x as f32 * t).round() as i32,
                    y: (far.y as f32 * t).round() as i32,
                },
                255,
            );
        }
        self.set_hidden(!self.tuck.seen());
        if !self.tuck.gone {
            self.line = None;
        } else if self.line.is_none() && !self.layer.hwnd.is_invalid() {
            self.line = Some(EdgeLine::new(line));
        }
        wait
    }

    /// A taskbar is waiting for an event (a strip or a message)

    /// Back in its place for what's about to open on it: at once with islands, which open out of it.
    pub fn reveal(&mut self) {
        if self.pan != 0.0 || self.pan_to != 0.0 {
            (self.pan, self.pan_to) = (0.0, 0.0);
            self.relayout();
            self.moving = true;
        }
        if self.auto.0 && !self.covered() && self.tuck.gone {
            self.tuck.gone = false;
            if self.apart {
                self.tuck = Tuck::default();
                self.layer.shift(POINT::default(), 255);
            }
            self.set_hidden(false);
        }
    }

    pub fn set_hidden(&mut self, hidden: bool) {
        if hidden != self.hidden {
            self.hidden = hidden;
            if let Some(b) = &self.behind {
                b.show(!hidden);
            }
            self.layer.show(!hidden);
        }
    }

    /// For the previews of app tile `i`: the screen point (physical px) at the centre of the
    /// icon as drawn now, `lift` logical px beyond its far end, or the bar's when it's inside it.
    pub fn tile_anchor(&self, i: usize, lift: f32) -> Option<POINT> {
        let t = self.tiles.row_data(i + 1)?;
        let reach = (self.vpad + t.size).max(self.bar_h) + lift; // apps.slint: icons stand `vpad` inside the bar
        let y = if self.top {
            self.bar_y + reach
        } else {
            self.bar_y + self.bar_h - reach
        };
        Some(self.screen(t.x + t.size / 2.0, y))
    }

    /// Which side of the main bubble bubble `s` is on (-1 / 1; 0: the main one or gone).
    fn side(&self, s: Seg) -> i32 {
        self.placed
            .iter()
            .position(|p| p.seg == s)
            .map_or(0, |i| (i as i32 - self.main as i32).signum())
    }

    /// How far the magnifier moves what `mv` names (WPos.mv): the main row's tail, or a whole bubble.
    fn dx(&self, mv: i32) -> f32 {
        match mv {
            BEFORE_START => self.before_dx,
            0 => self.row_dx,
            m if m < 0 => -self.push.0,
            _ => self.push.1,
        }
    }

    /// The magnifier is on for pointer `p` (logical, bar axes): over the row's icons
    /// (`magnify::over_row`), not over the bar's empty stretches, widgets or tray. Magnified, the
    /// icons as drawn count: risen out of the bar and spread past the row's ends.
    fn over_row(&self, p: (f32, f32)) -> bool {
        let s = self.start_split() as usize;
        let n = self.centers.len();
        if n <= s {
            return false;
        }
        let (l, mut r) = (
            self.row_cx + self.centers[s] - self.tile / 2.0,
            self.row_cx + self.centers[n - 1] + self.tile / 2.0,
        );
        let (vx, vw) = self.view;
        if vw > 0.0 {
            r = r.min(vx + vw); // scrolled: the apps past the stretch are hidden
        }
        let on = (self.mag.amount() > 0.0).then(|| {
            (
                self.icon * (self.max_scale - 1.0) * self.mag.amount(),
                self.grow,
            )
        });
        crate::bar::magnify::over_row(
            p,
            (l, r),
            (self.bar_y, self.bar_y + self.bar_h),
            self.top,
            on,
        )
    }

    /// Row tile `i` as the magnifier lays it out (left edge, size); a split Start has its own.
    fn mag_at(&self, i: usize, s: usize) -> (f32, f32) {
        let (sc, o) = if i < s {
            (self.smag.scales[0], self.smag.offsets[0])
        } else {
            (self.mag.scales[i - s], self.mag.offsets[i - s])
        };
        let size = self.icon * sc;
        (self.row_cx + self.centers[i] + o - size / 2.0, size)
    }

    /// Widget `i`'s box where it is drawn now (x, width).
    fn wx(&self, i: usize) -> (f32, f32) {
        let (x, w, mv) = self.wbox[i];
        (x + self.dx(mv), w)
    }

    /// Where widget `i`'s card is on screen, for its popover.
    pub fn widget_anchor(&self, i: usize) -> Option<Anchor> {
        let (x, w) = Some(i)
            .filter(|&i| i < self.wbox.len())
            .map(|i| self.wx(i))
            .filter(|b| b.1 > 0.0)?;
        let grow = Some(())
            .filter(|_| self.apart && !self.vert)
            .and_then(|_| self.bubble(i))
            .map(|(_, rect)| self.origin(rect));
        Some(Anchor {
            grow,
            ..self.anchor_at(self.screen_rect(x, self.bar_y, x + w, self.bar_y + self.bar_h))
        })
    }

    /// The bubble at `rect` (screen px), for a panel to grow out of.
    fn origin(&self, rect: RECT) -> Origin {
        let o = self.win_rect;
        let at = RECT {
            left: rect.left - o.left,
            top: rect.top - o.top,
            right: rect.right - o.left,
            bottom: rect.bottom - o.top,
        };
        Origin {
            dock: self.hwnd(),
            rect,
            radius: self.ui.get_radius(),
            bg: crate::bar::glass::surface(&self.glass, &self.ui.get_glass_image(), at),
        }
    }

    /// A popover anchor on this dock over tray icon `card` (screen px; widgets.rs `HOSTED`): its panel
    /// pours out of its island.
    pub fn tray_anchor(&self, card: RECT) -> Anchor {
        Anchor {
            pour: self
                .island_at((card.left + card.right) / 2)
                .map(|(s, o, _)| (s, o)),
            ..self.anchor_at(card)
        }
    }

    fn anchor_at(&self, card: RECT) -> Anchor {
        Anchor {
            card,
            mon: self.mon.rect,
            scale: self.mon.scale,
            edge: self.pos,
            hz: self.mon.hz,
            grow: None,
            pour: None,
        }
    }
}

impl Drop for Dock {
    fn drop(&mut self) {
        apps::unwatch_fullscreen(self.hwnd().0 as isize);
        if self.reserved.is_some() {
            taskbar::unreserve(self.hwnd());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The neon fades out before the screen's edge, at any strength.
    #[test]
    fn neon_fits_the_gap() {
        let neon = crate::bar::glass::neon;
        assert_eq!(neon(0.0), (0.0, 0.0));
        assert!(neon(0.3).0 < neon(1.0).0 && neon(1.0).0 < EDGE_GAP && neon(1.0).1 <= 1.0);
    }

    fn with(indicator: &str, icon: f32) -> Settings {
        Settings {
            indicator: indicator.into(),
            icon_size: icon,
            ..Settings::default()
        }
    }

    /// The bar's height and a tile's slot width, as `configure` derives them.
    fn bar_and_slot(s: &Settings) -> (f32, f32) {
        let bar = icon_thickness(s);
        (bar, (bar * slot_factor(&s.indicator)).round())
    }

    #[test]
    fn a_thicker_bar_keeps_its_icons_and_widgets() {
        let mut s = with("line", 24.0);
        assert_eq!(thickness(&s), 40.0);
        // Thinner than its icons' padding: that shrinks, to 4 px, and the widgets fill what's left.
        s.bar_size = 34.0;
        assert_eq!((thickness(&s), crate::widgets::scale(&s)), (34.0, 26.0));
        s.icon_size = 18.0;
        s.bar_size = 20.0;
        assert_eq!((thickness(&s), crate::widgets::scale(&s)), (26.0, 20.0));
        s.icon_size = 24.0;
        s.bar_size = 120.0;
        assert_eq!(
            (thickness(&s), icon_thickness(&s), crate::widgets::scale(&s)),
            (120.0, 40.0, 26.0)
        );
    }

    #[test]
    fn a_removed_widget_shrinks_away_and_the_others_glide() {
        crate::settings_app::headless::in_memory();
        let s = zlagdock_core::presets::apply(
            &Settings::default(),
            zlagdock_core::presets::template("islands").unwrap(),
        );
        let mon = Monitor {
            rect: RECT {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1080,
            },
            key: "main".into(),
            device: String::new(),
            scale: 1.0,
            hz: 60,
        };
        let mut d = Dock::headless(mon, &s);
        let w = |id: &str, rank| WLay {
            id: id.into(),
            place: Place::Bubble,
            card: format!("w:{id}"),
            w: 80.0,
            rank,
            edge: false,
        };
        d.set_widgets(&[w("a", 0), w("b", 1), w("c", 2)]);
        d.snap_until = None;
        let was = d.bubble(2).unwrap().0;
        d.leave(&[(
            0,
            WData {
                w: 80.0,
                ..Default::default()
            },
        )]);
        d.set_widgets(&[w("b", 0), w("c", 1)]);
        // Its bubble is still there, and c (now card 1, before 2) starts from where it was.
        assert!(
            d.placed
                .iter()
                .any(|p| p.seg == Seg::Card(GONE) && p.w > 0.0)
                && d.leaving.row_count() == 1
        );
        assert!((d.bubble(1).unwrap().0.left - was.left).abs() < 60);
        std::thread::sleep(SLIDE_ISLANDS);
        d.relayout();
        assert!(
            d.placed.len() == d.target.len() && d.placed == d.target && d.leaving.row_count() == 0
        );
        // Back: it grows from its middle.
        d.set_widgets(&[w("b", 0), w("c", 1), w("a", 2)]);
        let new = d.placed.iter().find(|p| p.seg == Seg::Card(2)).unwrap();
        assert!(new.w < 60.0 && d.wpos.row_data(2).unwrap().up > 0.0);
    }

    /// A widget pressed and moved goes with the pointer and its drop is saved; pressed only, it's a
    /// click; on a locked bar, nothing moves.
    #[test]
    fn dragging_moves_the_bar_s_pieces_unless_it_s_locked() {
        use crate::bar::arrange::Change;
        crate::settings_app::headless::in_memory();
        let mut s = zlagdock_core::presets::apply(
            &Settings::default(),
            zlagdock_core::presets::template("islands").unwrap(),
        );
        let mon = Monitor {
            rect: RECT {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1080,
            },
            key: "main".into(),
            device: String::new(),
            scale: 1.0,
            hz: 60,
        };
        let mut d = Dock::headless(mon, &s);
        let w = |id: &str, rank| WLay {
            id: id.into(),
            place: Place::Bubble,
            card: format!("w:{id}"),
            w: 80.0,
            rank,
            edge: false,
        };
        d.set_widgets(&[w("a", 0), w("b", 1), w("c", 2)]);
        d.snap_until = None;
        d.placed = d.target.clone();
        d.relayout();
        let at = |d: &Dock, i: usize| ((d.wx(i).0 + 20.0) as i32, (d.bar_y + d.bar_h / 2.0) as i32);
        // To c's end: beside it (on its middle, a would join its bubble).
        let ((x, y), to) = (at(&d, 0), d.bubble(2).unwrap().1.right - d.layer.pos.x - 4);
        // A click.
        assert!(matches!(
            d.on_msg(Msg::Down(Button::Left, x, y)),
            Some(Action::Widget(Some(0), WIn::Down(..)))
        ));
        assert!(d.on_msg(Msg::Move(x + 3, y)).is_none() && !d.arranging());
        assert!(matches!(
            d.on_msg(Msg::Up(Button::Left, x + 3, y)),
            Some(Action::Widget(Some(0), WIn::Up(..)))
        ));
        // A drag from the right end to between c, at the left end, and b.
        d.on_msg(Msg::Down(Button::Left, x, y));
        assert!(
            matches!(
                d.on_msg(Msg::Move(x + 9, y)),
                Some(Action::Arrange(Arranged::Start))
            ) && d.arranging()
        );
        assert!(d.on_msg(Msg::Move(to, y)).is_none());
        let Some(Action::Arrange(Arranged::Save(Change::Order(o)))) =
            d.on_msg(Msg::Up(Button::Left, to, y))
        else {
            panic!("no drop")
        };
        let pos = |k: &str| o.iter().position(|x| x == k).unwrap();
        assert!(pos("w:c") + 1 == pos("w:a") && pos("w:a") < pos("w:b") && !d.arranging());
        // Onto b: it joins b's bubble, shown so at once; far from the bar, all is as it was.
        d.configure(&s);
        d.set_widgets(&[w("a", 0), w("b", 1), w("c", 2)]);
        s.widgets = ["a", "b", "c"]
            .map(|id| zlagdock_core::settings::WidgetInstance {
                id: id.into(),
                kind: "clock".into(),
                place: Place::Bubble,
                group: None,
                opts: Default::default(),
            })
            .into();
        d.saved = Some(s.clone());
        let ((x, y), b) = (at(&d, 0), d.bubble(1).unwrap().1);
        d.on_msg(Msg::Down(Button::Left, x, y));
        d.on_msg(Msg::Move(x + 9, y));
        d.on_msg(Msg::Move((b.left + b.right) / 2 - d.layer.pos.x, y));
        assert!(
            d.wl[0].card == d.wl[1].card
                && d.cards.len() == 2
                && d.ui.get_arr().target_on
                && !d.ui.get_arr().caret_on
        );
        d.on_msg(Msg::Move(x, y - 200));
        assert!(d.wl[0].card == "w:a" && d.cards.len() == 3 && d.ui.get_arr().away);
        assert!(d.on_msg(Msg::Up(Button::Left, x, y - 200)).is_none() && !d.arranging());
        // Esc: nothing dropped, and the release does nothing.
        d.configure(&s);
        d.on_msg(Msg::Down(Button::Left, x, y));
        d.on_msg(Msg::Move(x + 9, y));
        d.arr_cancel();
        assert!(!d.arranging() && d.deaf);
        d.deaf = false;
        // Locked.
        s.lock_bar = true;
        d.configure(&s);
        d.on_msg(Msg::Down(Button::Left, x, y));
        assert!(
            !matches!(d.on_msg(Msg::Move(x + 60, y)), Some(Action::Arrange(_))) && !d.arranging()
        );
    }

    #[test]
    fn newly_visible_widgets_have_no_slide_origin() {
        let mut widgets = [WLay {
            id: "media".into(),
            place: Place::Bubble,
            card: "w:media".into(),
            w: 0.0,
            rank: 0,
            edge: false,
        }];
        assert!(!widget_appeared(&widgets, &[], true));
        widgets[0].w = 96.0;
        assert!(widget_appeared(&widgets, &[], true));
        assert!(widget_appeared(&widgets, &[(0.0, 0.0, 0)], true));
        assert!(!widget_appeared(&widgets, &[(0.0, 80.0, 0)], true));
    }

    /// Windows 11's: the apps in the middle of the screen, the clock at its right end; with more apps
    /// than fit in between, they move left rather than under it.
    #[test]
    fn windows_11_keeps_the_tray_at_the_end() {
        crate::settings_app::headless::in_memory();
        let s = zlagdock_core::presets::apply(
            &Settings::default(),
            zlagdock_core::presets::template("win11").unwrap(),
        );
        assert!(s.tray_far());
        let mon = Monitor {
            rect: RECT {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1080,
            },
            key: "main".into(),
            device: String::new(),
            scale: 1.0,
            hz: 60,
        };
        let w = |id: &str, place, w| WLay {
            id: id.into(),
            place,
            card: format!("w:{id}"),
            w,
            rank: 0,
            edge: false,
        };
        let mut d = Dock::headless(mon, &s);
        d.set_widgets(&[w("clock", Place::Tray, 80.0), w("wide", Place::Dock, 200.0)]);
        assert_eq!(d.row_cx, 960.0);
        assert!(d.wbox[0].0 + d.wbox[0].1 > 1880.0 && d.wbox[0].0 + d.wbox[0].1 <= 1920.0);
        d.set_widgets(&[
            w("clock", Place::Tray, 80.0),
            w("wide", Place::Dock, 1700.0),
        ]);
        assert!(d.row_cx < 960.0 && d.row_cx + d.row_w / 2.0 <= d.wbox[0].0 + WPAD);
    }

    /// Islands on a small screen: the wheel, or a click on an end that's cut off, brings the rest.
    #[test]
    fn a_bar_longer_than_its_screen_moves_with_the_wheel() {
        crate::settings_app::headless::in_memory();
        let s = zlagdock_core::presets::apply(
            &Settings::default(),
            zlagdock_core::presets::template("islands").unwrap(),
        );
        let mon = Monitor {
            rect: RECT {
                left: 0,
                top: 0,
                right: 1280,
                bottom: 1024,
            },
            key: "main".into(),
            device: String::new(),
            scale: 1.0,
            hz: 60,
        };
        let mut d = Dock::headless(mon, &s);
        let w = |id: &str, w, rank| WLay {
            id: id.into(),
            place: Place::Bubble,
            card: format!("w:{id}"),
            w,
            rank,
            edge: false,
        };
        d.set_widgets(&[w("a", 200.0, 0), w("b", 200.0, 1)]);
        assert!(!d.pans() && d.layer.fade.1 == 0.0 && d.layer.fade.2 == 0.0);
        d.set_widgets(&[w("a", 700.0, 0), w("b", 700.0, 1)]);
        assert!(d.pans() && (d.layer.fade.1 > 0.0 || d.layer.fade.2 > 0.0));
        let y = (d.bar_y + d.bar_h / 2.0) as i32;
        let turn = |d: &mut Dock, z: i32| {
            for _ in 0..40 {
                d.on_msg(Msg::Wheel(z, 640, y));
            }
            for _ in 0..200 {
                d.step(0.016, None);
            }
        };
        turn(&mut d, -120);
        let last = *d.placed.last().unwrap();
        assert!(
            (last.x + last.w - (1280.0 - EDGE_GAP)).abs() < 1.5
                && d.layer.fade.1 == 1.0
                && d.layer.fade.2 < 0.1
        );
        assert!(d.cut_at(5.0) == -1 && d.cut_at(1275.0) == 0);
        turn(&mut d, 120);
        assert!(
            (d.placed[0].x - EDGE_GAP).abs() < 1.5 && d.layer.fade.1 < 0.1 && d.layer.fade.2 == 1.0
        );
        d.on_msg(Msg::Down(Button::Left, 1275, y));
        d.on_msg(Msg::Up(Button::Left, 1275, y));
        assert!(d.pan_to > d.pan_ends.0 && d.pan_press == 0);
        // Start opens from where it is with the apps in the middle.
        d.reveal();
        assert!(d.pan == 0.0 && d.pan_to == 0.0);
        // It fits again: nothing to move.
        turn(&mut d, 120);
        d.set_widgets(&[w("a", 200.0, 0), w("b", 200.0, 1)]);
        assert!(!d.pans() && d.pan == 0.0 && d.pan_to == 0.0);
    }

    #[test]
    fn windows_81_bar_is_40_high_with_62_slots() {
        assert_eq!(bar_and_slot(&with("flat", 32.0)), (40.0, 62.0));
    }

    #[test]
    fn the_other_looks_keep_their_geometry() {
        assert_eq!(bar_and_slot(&with("button", 26.0)), (40.0, 60.0));
        assert_eq!(bar_and_slot(&with("line", 24.0)), (40.0, 48.0));
        // Z LAG Dock's own tiles: icon + 2 * 12, no button.
        assert_eq!(bar_and_slot(&with("dots", 24.0)), (48.0, 0.0));
    }

    #[test]
    fn show_desktop_strip_width() {
        let mut s = with("flat", 32.0);
        s.show_desktop = true;
        assert_eq!(sd_width(&s), SD_W81);
        s.indicator = "line".into();
        assert_eq!(sd_width(&s), SD_W10);
        s.indicator = "button".into();
        assert_eq!(sd_width(&s), SD_W);
        // A "show desktop" widget, however it was added, replaces the strip.
        s.widgets.push(zlagdock_core::settings::WidgetInstance {
            id: "d".into(),
            kind: "desktop".into(),
            place: zlagdock_core::settings::Place::Bubble,
            group: None,
            opts: Default::default(),
        });
        assert_eq!(sd_width(&s), 0.0);
        s.widgets.clear();
        s.show_desktop = false;
        assert_eq!(sd_width(&s), 0.0);
    }
}
