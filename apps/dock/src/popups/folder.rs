//! A folder of the bar opened as a panel (`folderOpen: "panel"`): a grid of its apps over its tile,
//! on the panels' look (folder.slint). A click on the folder opens or closes it; a pick starts the
//! app or brings its front-most window up, and closes it; Esc or a click elsewhere closes it. A
//! right click on an app asks for its menu (app.rs), which the panel waits for under it. The pointer
//! on an app with windows shows their previews beside the panel, as over its tile on the bar
//! (preview.rs `hover_panel`); a hover panel waits for those too.
//!
//! An app is dragged to another place in the grid, or out of the panel: from there on it is a tile
//! dragged along the bar (app.rs `carry`: the same slots, and folders to drop it on), until it is
//! let go or comes back over the panel. Esc or the other button puts it back.
//!
//! Same life as the charms bar (charms.rs): one `Layered` window made on open, dropped after its
//! fade out; it takes the focus (so Esc and `Msg::Deactivate` reach it). Nothing runs while closed.
//! Opened by resting the pointer on the folder (`folderHover`) it is a hover panel instead: it
//! (In Islands it pours out of its tile's island: pour.rs.)
//! leaves the focus where it was and closes once the pointer has left it and its tile a moment.
use crate::platform::{self, Button, Layered, Msg};
use crate::bar::layout::Seg;
use crate::popups::pour::{Pour, Pours};
use crate::popups::{menu, preview::Spot};
use crate::widgets::grow::{Origin, RIM};
use crate::ui::{FolderApp, FolderUi};
use zlagdock_core::settings::Position;
use slint::{Color, ComponentHandle, Image, Model, ModelRc, VecModel};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HWND, POINT, RECT, SIZE};
use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_ESCAPE};

/// folder.slint's measures (logical px).
const MARGIN: f32 = 8.0;
const PAD: f32 = 12.0;
const HEAD: f32 = 34.0;
const CELL_W: f32 = 82.0;
const CELL_H: f32 = 80.0;
/// The centre of a cell's icon, from the cell's top.
const ICON_Y: f32 = 29.0;
/// Columns at most.
const COLS: usize = 5;
/// How long a closed panel's window stays for its fade out.
const OUT: Duration = Duration::from_millis(200);
/// How long the pointer may be off a hover panel and its tile before it closes.
const LEAVE: Duration = Duration::from_millis(400);
/// Logical px the pointer must travel before a press becomes a drag.
const DRAG_AFTER: f32 = 6.0;

/// One app of the folder: (app key, name, icon, its windows, front-most first: (hwnd, title)).
pub type Entry = (String, String, Image, Vec<(isize, String)>);

/// What input on the panel asks of app.rs.
pub enum Ask {
    /// An app picked: its key, the window to bring up (its front-most; the next one if that is in
    /// front already).
    Open(String, Option<isize>),
    /// A right click on an app: its menu.
    Menu(Entry),
    /// The pointer moved onto an app (its key, its windows, where it is), or off them.
    Hover(Option<(String, Vec<isize>, Spot)>),
    /// The app dragged is off the panel, the pointer at this screen point: the bar takes it.
    Out(String, POINT),
    /// ...let go there.
    Drop,
    /// An app is dragged over the panel (it just began, came back or was put back): not on the bar.
    In,
    /// Dropped in another place: the folder's id and its apps in their new order.
    Order(String, Vec<String>),
}

/// An app being dragged (`Open::press`'s).
struct Drag {
    /// The order it began with (`Open::order`).
    from: Vec<usize>,
    /// Off the panel.
    out: bool,
}

/// `row` moved to place `slot` of `order`.
fn put(order: &mut Vec<usize>, row: usize, slot: usize) {
    order.retain(|&r| r != row);
    order.insert(slot.min(order.len()), row);
}

/// A mark per window (three at most) and the one of the window in front, in the tiles' order
/// (apps/mod.rs `AppTile::wins`: by handle), so they don't shuffle.
fn marks(wins: &[(isize, String)], front: isize) -> (i32, i32) {
    let lit = wins.iter().any(|w| w.0 == front).then(|| wins.iter().filter(|w| w.0 < front).count().min(2) as i32);
    (wins.len().min(3) as i32, lit.unwrap_or(-1))
}

/// Columns and rows for `n` apps: as square as it gets, `COLS` wide at most.
fn grid(n: usize) -> (usize, usize) {
    let n = n.max(1);
    let cols = ((n as f32).sqrt().ceil() as usize).clamp(1, COLS).max(n.min(3));
    (cols, n.div_ceil(cols))
}

/// The app of `n` under logical (x, y) of the window.
fn cell_at(n: usize, x: f32, y: f32) -> Option<usize> {
    let cols = grid(n).0;
    let (c, r) = (((x - MARGIN - PAD) / CELL_W).floor(), ((y - MARGIN - HEAD) / CELL_H).floor());
    if c < 0.0 || r < 0.0 || c as usize >= cols {
        return None;
    }
    Some(r as usize * cols + c as usize).filter(|&i| i < n)
}

/// The centre of app `i`'s icon, of `n`: logical px in the window.
fn icon_centre(n: usize, i: usize) -> (f32, f32) {
    let cols = grid(n).0;
    (MARGIN + PAD + ((i % cols) as f32 + 0.5) * CELL_W, MARGIN + HEAD + (i / cols) as f32 * CELL_H + ICON_Y)
}

/// The window (physical px): x, y, width, height, from the folder tile's `anchor` (its icon's
/// centre, beyond its far end: apps/dock.rs `tile_anchor`), kept on its monitor.
fn geometry(n: usize, anchor: POINT, at: &menu::At) -> (i32, i32, i32, i32) {
    let (cols, rows) = grid(n);
    let k = at.scale;
    let w = ((2.0 * (MARGIN + PAD) + cols as f32 * CELL_W) * k).round() as i32;
    let h = ((2.0 * MARGIN + HEAD + rows as f32 * CELL_H + PAD) * k).round() as i32;
    let (x, y) = match at.edge {
        Position::Left => (anchor.x, anchor.y - h / 2),
        Position::Right => (anchor.x - w, anchor.y - h / 2),
        Position::Top => (anchor.x - w / 2, anchor.y),
        Position::Bottom => (anchor.x - w / 2, anchor.y - h),
    };
    let m = at.mon;
    (x.clamp(m.left, (m.right - w).max(m.left)), y.clamp(m.top, (m.bottom - h).max(m.top)), w, h)
}

struct Open {
    ui: FolderUi,
    layer: Layered,
    id: String,
    apps: Vec<Entry>,
    /// The app (row of `apps`) in each place of the grid.
    order: Vec<usize>,
    /// Out of its island (Islands): its window is bigger, the panel's own (`geometry`) somewhere in it.
    pour: Option<(Seg, Pour)>,
    /// The panel's own window: its corner in the real one, its size (physical px).
    base: POINT,
    size: SIZE,
    /// The window in front (this panel, once it takes the focus, doesn't count).
    front: isize,
    /// The left button went down on this app, here (logical px).
    press: Option<(usize, f32, f32)>,
    drag: Option<Drag>,
    /// A drag was put back with the button still down: letting it go is no click.
    spent: bool,
    /// `drag` is on, for `_watch`.
    dragging: Rc<Cell<bool>>,
    picked: Rc<RefCell<Option<usize>>>,
    /// The app right-clicked.
    asked: Rc<Cell<Option<usize>>>,
    /// An app's menu is up over it (it has the focus, and may reach out of the panel): stay open.
    ctx: Rc<Cell<bool>>,
    /// The previews of one of its apps are up: a hover panel stays open.
    hold: Rc<Cell<bool>>,
    /// The app under the pointer.
    over: Option<usize>,
    /// `dock::Monitor::key` of its dock.
    dock: String,
    scale: f32,
    hz: u32,
    fresh: bool,
    /// Opened by hovering: watches the pointer (`left` once it has gone).
    _watch: Option<slint::Timer>,
    left: Rc<Cell<bool>>,
}

impl Open {
    /// The app under logical (x, y) of the window.
    fn row_at(&self, x: f32, y: f32) -> Option<usize> {
        cell_at(self.apps.len(), x, y).map(|s| self.order[s])
    }

    /// Show the apps where `order` says.
    fn lay(&self) {
        let m = self.ui.get_items();
        for (slot, &r) in self.order.iter().enumerate() {
            if let Some(mut row) = m.row_data(r).filter(|a| a.slot != slot as i32) {
                row.slot = slot as i32;
                m.set_row_data(r, row);
            }
        }
    }

    fn end_drag(&mut self) -> Option<Drag> {
        self.press = None;
        self.dragging.set(false);
        self.ui.set_held(-1);
        self.ui.set_away(false);
        self.drag.take()
    }

    /// The drag is over and the app goes back where it was.
    fn cancel(&mut self) -> Option<Ask> {
        self.order = self.end_drag()?.from;
        self.spent = true;
        self.lay();
        Some(Ask::In)
    }

    /// Pointer input of a drag: None, it isn't one.
    fn drag(&mut self, m: Msg) -> Option<Option<Ask>> {
        let k = self.scale;
        let at = |x: i32, y: i32| (x as f32 / k, y as f32 / k);
        match m {
            Msg::Down(Button::Left, x, y) if self.drag.is_none() => {
                let (x, y) = at(x, y);
                self.press = self.row_at(x, y).map(|r| (r, x, y));
                self.spent = false;
                None
            }
            // Another button (or a press whose release never came): put back.
            Msg::Down(..) => {
                self.spent = false;
                self.cancel().map(Some)
            }
            Msg::Move(px, py) => {
                let ((row, x0, y0), (x, y)) = (self.press?, at(px, py));
                let began = self.drag.is_none();
                if began {
                    if (x - x0).hypot(y - y0) <= DRAG_AFTER {
                        return None;
                    }
                    self.drag = Some(Drag { from: self.order.clone(), out: false });
                    self.dragging.set(true);
                    self.over = None;
                    self.ui.set_held_img(self.apps[row].2.clone());
                    self.ui.set_held(row as i32);
                } else if self._watch.is_some() && unsafe { GetAsyncKeyState(VK_ESCAPE.0 as i32) } < 0 {
                    return self.cancel().map(Some); // a hover panel doesn't have the keyboard
                }
                let (w, h) = at(self.size.cx, self.size.cy);
                let out = x < MARGIN || y < MARGIN || x >= w - MARGIN || y >= h - MARGIN;
                let was = std::mem::replace(&mut self.drag.as_mut()?.out, out);
                self.ui.set_away(out);
                if out {
                    let p = self.corner();
                    return Some(Some(Ask::Out(self.apps[row].0.clone(), POINT { x: p.x + px, y: p.y + py })));
                }
                self.ui.set_held_x(x);
                self.ui.set_held_y(y);
                if let Some(s) = cell_at(self.apps.len(), x, y).filter(|&s| self.order[s] != row) {
                    put(&mut self.order, row, s);
                    self.lay();
                }
                Some((began || was).then_some(Ask::In))
            }
            Msg::Up(Button::Left, ..) => {
                let Some(d) = self.end_drag() else { return self.spent.then_some(None) };
                if d.out {
                    return Some(Some(Ask::Drop));
                }
                Some((d.from != self.order).then(|| Ask::Order(self.id.clone(), self.order.iter().map(|&r| self.apps[r].0.clone()).collect())))
            }
            _ => None,
        }
    }

    /// The corner of the panel's own window on screen.
    fn corner(&self) -> POINT {
        POINT { x: self.layer.pos.x + self.base.x, y: self.layer.pos.y + self.base.y }
    }

    /// The poured shape as it is now.
    fn pour_on(&mut self) {
        if let Some((_, p)) = &mut self.pour {
            self.layer.cast = Some(p.cast(self.size.cy as f32 / self.scale - 2.0 * MARGIN, p.dt, self.scale));
        }
    }

    /// Where app `i` is, for its previews.
    fn spot(&self, i: usize) -> Spot {
        let (POINT { x, y }, SIZE { cx, cy }) = (self.corner(), self.size);
        let px = |v: f32| (v * self.scale).round() as i32;
        let (ix, iy) = icon_centre(self.apps.len(), self.order.iter().position(|&r| r == i).unwrap_or(i));
        let m = px(MARGIN);
        Spot { at: POINT { x: x + px(ix), y: y + px(iy) }, panel: RECT { left: x + m, top: y + m, right: x + cx - m, bottom: y + cy - m } }
    }
}

impl Pours for FolderPanel {
    fn each(&mut self, f: &mut dyn FnMut(Seg, &mut Pour, POINT, f32)) {
        for o in self.open.iter_mut().filter(|o| !o.fresh).chain(self.dying.as_mut().map(|d| &mut d.0)) {
            if let Some((seg, p)) = &mut o.pour {
                f(*seg, p, o.layer.pos, o.scale);
            }
        }
    }
}

/// An app's icon in the panel (folder.slint draws it 1:1, centred on this box).
pub const ICON: f32 = 40.0;

#[derive(Default)]
pub struct FolderPanel {
    open: Option<Open>,
    dying: Option<(Open, Instant)>,
    /// The folder last closed and when: the press on its tile closes it (`close_popups`) before
    /// the click arrives, which must not open it again (as start.rs `closed`).
    closed: Option<(String, Instant)>,
}

impl FolderPanel {
    /// Folder `id` is open as a panel.
    pub fn is_open_for(&self, id: &str) -> bool {
        self.open.as_ref().is_some_and(|o| o.id == id)
    }

    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// An app is being dragged.
    pub fn dragging(&self) -> bool {
        self.open.as_ref().is_some_and(|o| o.drag.is_some())
    }

    /// The dock it's over, by its monitor's key.
    pub fn dock(&self) -> Option<&str> {
        self.open.as_ref().map(|o| o.dock.as_str())
    }

    /// The app under the pointer: its key.
    pub fn hovered(&self) -> Option<&str> {
        let o = self.open.as_ref()?;
        o.apps.get(o.over?).map(|e| e.0.as_str())
    }

    /// The previews of one of its apps are up (or not): a hover panel waits for them.
    pub fn hold(&self, on: bool) {
        if let Some(o) = &self.open {
            o.hold.set(on);
        }
    }

    /// Open folder `id` (named `title`, coloured `tint`: alpha 0 none) with `apps`, over its tile;
    /// `from`: the island it's in (Islands); `front`: the window in front; `hover`: the pointer resting on it opened it.
    #[allow(clippy::too_many_arguments)]
    pub fn show(&mut self, id: &str, title: &str, tint: Color, apps: Vec<Entry>, front: isize, anchor: POINT, from: Option<(Seg, Origin)>, at: &menu::At, es: bool, hover: bool) {
        self.close();
        // The same one on its way back turns round from there.
        let back = self.dying.take().filter(|d| d.0.id == id).and_then(|(o, _)| o.pour);
        let (ui, win) = platform::create(|| FolderUi::new().unwrap());
        crate::ui::panel(&ui);
        ui.show().unwrap();
        let n = apps.len();
        ui.set_heading(title.into());
        ui.set_sub(match n {
            0 => (if es { "Vacía" } else { crate::lang::en("Empty") }).into(),
            1 => "1 app".into(),
            _ => format!("{n} apps").into(),
        });
        ui.set_cols(grid(n).0 as i32);
        ui.set_up(at.edge != Position::Top);
        ui.set_tint(tint);
        ui.set_tinted(tint.alpha() > 0);
        let row = |(i, (_, name, img, wins)): (usize, &Entry)| {
            let (dots, lit) = marks(wins, front);
            FolderApp { name: name.as_str().into(), img: img.clone(), slot: i as i32, dots, lit }
        };
        let model: Vec<FolderApp> = apps.iter().enumerate().map(row).collect();
        ui.set_items(ModelRc::new(VecModel::from(model)));
        let picked: Rc<RefCell<Option<usize>>> = Default::default();
        let q = picked.clone();
        ui.on_pick(move |i| *q.borrow_mut() = usize::try_from(i).ok());
        let (asked, ctx): (Rc<Cell<Option<usize>>>, Rc<Cell<bool>>) = Default::default();
        let q = asked.clone();
        ui.on_ask_menu(move |i| q.set(usize::try_from(i).ok()));
        let (mut x, mut y, cx, cy) = geometry(n, anchor, at);
        let k = at.scale;
        let (w, h) = (cx as f32 / k - 2.0 * MARGIN, cy as f32 / k - 2.0 * MARGIN);
        let mut layer = Layered::new(win);
        let (mut base, mut pour) = (POINT::default(), None);
        match from.and_then(|(seg, o)| Some((seg, Pour::fit(back.filter(|b| b.0 == seg && b.1.dock == o.dock).map(|b| b.1), &o, at, (w, h), anchor.x)?))) {
            Some((seg, (pos, size, mut p))) => {
                p.g.head(1.0);
                base = POINT { x: ((p.panel[0] + RIM - MARGIN) * k).round() as i32, y: ((p.top(h) - MARGIN) * k).round() as i32 };
                (x, y) = (pos.x + base.x, pos.y + base.y);
                ui.set_poured(true);
                ui.set_box_x(base.x as f32 / k);
                ui.set_box_y(base.y as f32 / k);
                ui.set_box_w(cx as f32 / k);
                ui.set_box_h(cy as f32 / k);
                layer.cast = Some(p.closed());
                layer.place(pos, size, k);
                layer.show(true);
                pour = Some((seg, p));
            }
            None => {
                layer.place(POINT { x, y }, SIZE { cx, cy }, k);
                layer.show(true);
            }
        }
        let (left, hold, dragging): (Rc<Cell<bool>>, Rc<Cell<bool>>, Rc<Cell<bool>>) = Default::default();
        let watch = if hover {
            // Kept while the pointer is on the panel or between it and the bar's edge (its tile).
            let m = at.mon;
            let keep = match at.edge {
                Position::Bottom => RECT { left: x, top: y, right: x + cx, bottom: m.bottom },
                Position::Top => RECT { left: x, top: m.top, right: x + cx, bottom: y + cy },
                Position::Left => RECT { left: m.left, top: y, right: x + cx, bottom: y + cy },
                Position::Right => RECT { left: x, top: y, right: m.right, bottom: y + cy },
            };
            let (flag, menu, previews, drag, since) = (left.clone(), ctx.clone(), hold.clone(), dragging.clone(), Cell::new(None::<Instant>));
            let t = slint::Timer::default();
            t.start(slint::TimerMode::Repeated, Duration::from_millis(100), move || {
                let mut p = POINT::default();
                _ = unsafe { GetCursorPos(&mut p) };
                let inside = p.x >= keep.left && p.x < keep.right && p.y >= keep.top && p.y < keep.bottom;
                if inside || menu.get() || previews.get() || drag.get() {
                    return since.set(None);
                }
                let t0 = since.get().unwrap_or_else(Instant::now);
                since.set(Some(t0));
                if t0.elapsed() >= LEAVE && !flag.replace(true) {
                    zlagdock_core::bus::emit(zlagdock_core::bus::Event::Windows); // app.rs closes it: `gone`
                }
            });
            Some(t)
        } else {
            layer.take_focus();
            None
        };
        if let Some((_, p)) = &pour {
            layer.show_under(p.dock); // the bar's icons go over the neck
        }
        self.open = Some(Open { ui, layer, id: id.to_string(), apps, order: (0..n).collect(), pour, base, size: SIZE { cx, cy }, front, press: None, drag: None, spent: false, dragging, picked, asked, ctx, hold, over: None, dock: at.dock.clone(), scale: at.scale, hz: at.hz, fresh: true, _watch: watch, left });
    }

    /// The apps changed since it opened: their windows (one closed from its preview), the one in
    /// front, icons that arrived (`Apps::icon`).
    pub fn sync(&mut self, apps: &mut crate::apps::Apps) {
        let Some(o) = &mut self.open else { return };
        if apps.active != o.layer.hwnd.0 as isize {
            o.front = apps.active;
        }
        let m = o.ui.get_items();
        for (i, e) in o.apps.iter_mut().enumerate() {
            e.3 = apps.wins_of(&o.dock, &e.0);
            let (dots, lit) = marks(&e.3, o.front);
            let came = e.2.size().width == 0 && {
                e.2 = apps.icon_at(&e.0, (ICON * o.scale).round() as u32);
                e.2.size().width > 0
            };
            if let Some(row) = m.row_data(i).filter(|r| came || (r.dots, r.lit) != (dots, lit)) {
                m.set_row_data(i, FolderApp { img: e.2.clone(), dots, lit, ..row });
            }
        }
    }

    /// A hover panel the pointer has left: close it.
    pub fn gone(&mut self) {
        if self.open.as_ref().is_some_and(|o| o.left.get()) {
            self.close();
        }
    }

    /// Folder `id` closed just now (the press of this click closed it): don't open it again.
    pub fn just_closed(&mut self, id: &str) -> bool {
        self.closed.take().is_some_and(|(c, t)| c == id && t.elapsed() < Duration::from_millis(500))
    }

    pub fn close(&mut self) {
        if let Some(mut o) = self.open.take() {
            if let Some((_, p)) = &mut o.pour {
                p.g.head(0.0);
            }
            self.closed = Some((o.id.clone(), Instant::now()));
            o.ui.set_shown(false);
            o.layer.click_through();
            self.dying = Some((o, Instant::now()));
        }
    }

    pub fn owns(&self, h: HWND) -> bool {
        self.open.as_ref().is_some_and(|o| o.layer.hwnd == h)
    }

    /// Input on its window: what it asks of app.rs. A pick closes it.
    pub fn msg(&mut self, m: Msg) -> Option<Ask> {
        let o = self.open.as_mut()?;
        let mut close = matches!(m, Msg::Deactivate) && !o.ctx.get();
        // The menu has the focus and a click here doesn't take it: take it, so the menu closes.
        if matches!(m, Msg::Down(..)) && o.ctx.get() {
            o.layer.take_focus();
        }
        match m {
            Msg::Key(k) if k == VK_ESCAPE.0 as u32 => {
                if let Some(back) = o.cancel() {
                    return Some(back);
                }
                close = true;
            }
            _ => o.layer.forward(m, o.scale),
        }
        // From here on where it is on the panel.
        let m = match m {
            Msg::Move(x, y) => Msg::Move(x - o.base.x, y - o.base.y),
            Msg::Down(b, x, y) => Msg::Down(b, x - o.base.x, y - o.base.y),
            Msg::Up(b, x, y) => Msg::Up(b, x - o.base.x, y - o.base.y),
            m => m,
        };
        // A drag: neither a click nor a hover.
        if let Some(ask) = o.drag(m) {
            (o.picked.take(), o.asked.take());
            if matches!(ask, Some(Ask::Drop)) {
                self.close();
            }
            return ask;
        }
        if close && let Some(back) = o.cancel() {
            self.close();
            return Some(back);
        }
        let over = match m {
            Msg::Move(x, y) => o.row_at(x as f32 / o.scale, y as f32 / o.scale),
            Msg::Leave => None,
            _ => o.over,
        };
        let moved = std::mem::replace(&mut o.over, over) != over;
        if let Some(e) = o.asked.take().and_then(|i| o.apps.get(i)) {
            o.ctx.set(true);
            return Some(Ask::Menu(e.clone()));
        }
        let picked = o.picked.borrow_mut().take().and_then(|i| o.apps.get(i)).map(|(app, _, _, wins)| {
            let hwnds = wins.iter().map(|w| w.0);
            let next = if hwnds.clone().any(|h| h == o.front) { crate::apps::next_win(hwnds, o.front) } else { hwnds.clone().next() };
            Ask::Open(app.clone(), next)
        });
        if close || picked.is_some() {
            self.close();
            return picked;
        }
        moved.then(|| Ask::Hover(over.map(|i| (o.apps[i].0.clone(), o.apps[i].3.iter().map(|w| w.0).collect(), o.spot(i)))))
    }

    /// The app menu it asked for is gone: closed after a pick (it may have changed the folder) or a
    /// click elsewhere; by Esc or a click on the panel, it stays (as start.rs `menu_done`).
    pub fn menu_done(&mut self, picked: bool) {
        use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
        let Some(o) = self.open.as_ref().filter(|o| o.ctx.replace(false)) else { return };
        let mut p = POINT::default();
        _ = unsafe { GetCursorPos(&mut p) };
        let (x, y) = (p.x - o.corner().x, p.y - o.corner().y);
        let on_panel = x >= 0 && x < o.size.cx && y >= 0 && y < o.size.cy;
        let esc = unsafe { GetAsyncKeyState(VK_ESCAPE.0 as i32) } != 0;
        if picked || !(on_panel || esc) {
            return self.close();
        }
        // A hover panel never had the focus: its timer closes it.
        if o._watch.is_none() {
            o.layer.take_focus();
            if unsafe { GetForegroundWindow() } != o.layer.hwnd {
                self.close();
            }
        }
    }

    pub fn frame(&mut self) {
        if let Some((d, since)) = &mut self.dying {
            d.pour_on();
            d.layer.render();
            if d.pour.as_ref().map_or(since.elapsed() >= OUT, |p| p.1.g.gone()) {
                self.dying = None;
            }
        }
        let Some(o) = &mut self.open else { return };
        o.pour_on();
        o.layer.render();
        if o.fresh {
            o.fresh = false;
            o.ui.set_shown(true);
        }
    }

    pub fn animating(&self) -> Option<u32> {
        self.open.as_ref().filter(|o| o.fresh || o.pour.as_ref().is_some_and(|p| p.1.g.moving()) || o.layer.win.has_active_animations()).map(|o| o.hz).or(self.dying.as_ref().map(|d| d.0.hz))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Foundation::RECT;

    #[test]
    fn grids_stay_square_and_narrow() {
        assert_eq!(grid(1), (1, 1));
        assert_eq!(grid(2), (2, 1));
        assert_eq!(grid(3), (3, 1));
        assert_eq!(grid(4), (3, 2));
        assert_eq!(grid(9), (3, 3));
        assert_eq!(grid(10), (4, 3));
        assert_eq!(grid(40), (5, 8));
    }

    #[test]
    fn a_mark_per_window_the_front_one_lit() {
        let w = |hs: &[isize]| hs.iter().map(|&h| (h, String::new())).collect::<Vec<_>>();
        assert_eq!(marks(&w(&[]), 5), (0, -1));
        assert_eq!(marks(&w(&[9]), 5), (1, -1));
        // Front-most first here, by handle on the bar.
        assert_eq!(marks(&w(&[30, 10, 20]), 30), (3, 2));
        assert_eq!(marks(&w(&[10, 30, 20]), 10), (3, 0));
        assert_eq!(marks(&w(&[50, 10, 20, 30, 40]), 50), (3, 2)); // past the third, the last
        // A click goes on to the next window, and round.
        assert_eq!(crate::apps::next_win([30, 10, 20].into_iter(), 10), Some(20));
        assert_eq!(crate::apps::next_win([30, 10, 20].into_iter(), 30), Some(10));
        assert_eq!(crate::apps::next_win([7].into_iter(), 7), Some(7));
    }

    /// The panel on a monitor far off the real ones: its window never shows on screen.
    #[test]
    fn an_app_is_dragged_in_the_panel_and_out_of_it() {
        crate::settings_app::headless::in_memory();
        platform::classes();
        let at = menu::At { dock: "main".into(), mon: RECT { left: -32000, top: -32000, right: -30000, bottom: -31000 }, scale: 1.0, hz: 60, up: true, edge: Position::Bottom };
        let apps: Vec<Entry> = ["a", "b", "c", "d", "e"].iter().map(|a| (a.to_string(), a.to_string(), Image::default(), vec![(1, String::new()), (2, String::new())])).collect();
        let mut p = FolderPanel::default();
        p.show("f", "F", Color::default(), apps, 1, POINT { x: -31000, y: -31100 }, None, &at, false, true);
        let pos = |i: usize| (icon_centre(5, i).0 as i32, icon_centre(5, i).1 as i32);
        let down = |p: &mut FolderPanel, i: usize| p.msg(Msg::Down(Button::Left, pos(i).0, pos(i).1));
        let to = |p: &mut FolderPanel, i: usize| p.msg(Msg::Move(pos(i).0, pos(i).1));
        let up = |p: &mut FolderPanel| p.msg(Msg::Up(Button::Left, 40, 60));

        // The first to the third place: the others make room.
        assert!(down(&mut p, 0).is_none());
        assert!(p.msg(Msg::Move(pos(0).0 + 3, pos(0).1)).is_none_or(|a| matches!(a, Ask::Hover(_))) && !p.dragging());
        assert!(matches!(to(&mut p, 2), Some(Ask::In)) && p.dragging());
        let Some(Ask::Order(id, order)) = up(&mut p) else { panic!("no new order") };
        assert_eq!((id.as_str(), order.join("")), ("f", "bcade".into()));
        assert!(p.is_open() && !p.dragging());

        // Out of it, back over it (nothing on the bar any more), out again and let go: it closes.
        down(&mut p, 0);
        let Some(Ask::Out(app, at)) = p.msg(Msg::Move(60, 900)) else { panic!("not out") };
        let o = p.open.as_ref().unwrap().layer.pos;
        assert_eq!((app.as_str(), at.x - o.x, at.y - o.y), ("b", 60, 900));
        assert!(matches!(to(&mut p, 1), Some(Ask::In)));
        assert!(to(&mut p, 1).is_none());
        // Put back with Esc: in its place, and letting go is no click.
        assert!(matches!(p.msg(Msg::Key(VK_ESCAPE.0 as u32)), Some(Ask::In)));
        assert_eq!(p.open.as_ref().unwrap().order, [1, 2, 0, 3, 4]);
        assert!(up(&mut p).is_none() && p.is_open());
        down(&mut p, 4);
        assert!(matches!(p.msg(Msg::Move(60, -50)), Some(Ask::Out(..))));
        assert!(matches!(up(&mut p), Some(Ask::Drop)) && !p.is_open());
    }

    /// In Islands it comes out of its tile's island; its apps are where the pointer looks for them.
    #[test]
    fn it_pours_out_of_its_island() {
        crate::settings_app::headless::in_memory();
        platform::classes();
        let at = menu::At { dock: "main".into(), mon: RECT { left: 0, top: 0, right: 1920, bottom: 1080 }, scale: 1.0, hz: 60, up: true, edge: Position::Bottom };
        let rect = RECT { left: 700, top: 1030, right: 1200, bottom: 1070 };
        let from = (Seg::Main, Origin { dock: HWND::default(), rect, radius: 18.0, bg: slint::Color::from_rgb_u8(24, 25, 30) });
        let apps = || ["Correo", "Notas", "Mapas"].map(|a| (a.to_string(), a.to_string(), Image::default(), vec![(1, String::new())])).to_vec();
        let mut p = FolderPanel::default();
        let t0 = Instant::now();
        let mut n = 0;
        let mut run = |p: &mut FolderPanel, frames: usize| {
            for _ in 0..frames {
                n += 7;
                p.pour_step(t0 + Duration::from_millis(n));
                slint::platform::update_timers_and_animations();
                p.frame();
            }
        };
        p.show("f", "Trabajo", Color::from_rgb_u8(90, 160, 250), apps(), 1, POINT { x: 900, y: 1020 }, Some(from), &at, true, true);
        run(&mut p, 100);
        let o = p.open.as_ref().unwrap();
        assert!(o.pour.is_some() && !p.pouring(), "nothing runs once it's open");
        let o = p.open.as_ref().unwrap();
        let (x, y) = icon_centre(3, 1);
        let (px, py) = (o.base.x + x as i32, o.base.y + y as i32);
        if std::env::var_os("ZLAGDOCK_SHOTS").is_some() {
            crate::popups::pour::tests::picture("folder", (1920, 1080), rect, Some(rect), &o.layer);
        }
        assert!(matches!(p.msg(Msg::Move(px, py)), Some(Ask::Hover(Some((app, ..)))) if app == "Notas"));
        p.close();
        run(&mut p, 100);
        assert!(p.open.is_none() && p.dying.is_none());
    }

    #[test]
    fn the_app_under_the_pointer() {
        // Each icon's centre is in its own cell: 5 apps, 3 + 2.
        for i in 0..5 {
            let (x, y) = icon_centre(5, i);
            assert_eq!(cell_at(5, x, y), Some(i));
        }
        let (x, y) = icon_centre(5, 4);
        assert_eq!(cell_at(5, x + CELL_W, y), None); // the empty sixth cell
        assert_eq!(cell_at(5, x, y + CELL_H), None);
        assert_eq!(cell_at(5, x, MARGIN + 5.0), None); // the heading
        assert_eq!(cell_at(5, MARGIN + 2.0, y), None); // the side padding
        assert_eq!(cell_at(0, x, y), None);
    }

    #[test]
    fn above_a_bottom_bar_and_on_the_monitor() {
        let at = menu::At { dock: "main".into(), mon: RECT { left: 0, top: 0, right: 1920, bottom: 1080 }, scale: 1.0, hz: 60, up: true, edge: Position::Bottom };
        let (x, y, w, h) = geometry(4, POINT { x: 960, y: 1000 }, &at);
        assert_eq!((x + w / 2, y + h), (960, 1000));
        let (x, ..) = geometry(4, POINT { x: 5, y: 1000 }, &at);
        assert_eq!(x, 0);
    }
}
