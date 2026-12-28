//! A dock's pointer input: `on_msg` (also forwarded to Slint) and the hit tests behind it.
use super::*;
use crate::platform::Msg;
use slint::LogicalPosition;

impl Dock {
    /// App tile under logical x: the nearest one, so the gap between two tiles belongs to them
    /// (magnified tiles spread apart; a "no tile" there would flicker the label). Beyond the
    /// row's ends, or across the wide gap to a split-off bubble, there is none. Scrolled apps are
    /// only there inside their stretch.
    pub(super) fn tile_at(&self, x: f32) -> Option<usize> {
        // Not over the in-row tray (it sits within reach of the last tile).
        let tx = self.tray_x + self.tray_dx;
        if self.tray_w > 0.0 && x >= tx - TRAY_GAP / 2.0 && x < tx + self.tray_w {
            return None;
        }
        let reach = GAP / 2.0 + 5.0 + self.tile / 2.0;
        let (vx, vw) = self.view;
        let in_view = vw <= 0.0 || (x >= vx && x < vx + vw);
        (0..self.tiles.row_count())
            .filter(|&i| i == 0 || in_view)
            .map(|i| {
                let t = self.tiles.row_data(i).unwrap();
                (i, (t.x - x).max(x - t.x - t.size).max(0.0))
            })
            .filter(|&(_, d)| d < reach)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    }

    /// The app slot a drop at logical x lands in: before the app whose slot the pointer is nearest
    /// the start of, from the rest geometry (0 = before the first app, one past the last = at the end).
    pub(super) fn drop_slot(&self, x: f32) -> usize {
        let row_x = self.row_cx - self.row_w / 2.0;
        let n = self.tiles.row_count().max(1); // Start counts: row index 0
        let at = ((x + self.scroll - row_x - self.tile_origin() - self.lead()) / (self.tile + GAP))
            .round()
            .clamp(1.0, n as f32) as usize;
        at - 1
    }

    /// The scroll arrows at logical (x, y), when the apps scroll: -1 back (the upper one), 1 on
    /// (the lower one), 0 neither.
    pub(super) fn arrow_at(&self, x: f32, y: f32) -> i32 {
        let (vx, vw) = self.view;
        let x0 = vx + vw;
        if vw <= 0.0
            || x < x0
            || x >= x0 + ARROWS_W - GAP / 2.0
            || y < self.bar_y
            || y >= self.bar_y + self.bar_h
        {
            return 0;
        }
        if y < self.bar_y + self.bar_h / 2.0 {
            -1
        } else {
            1
        }
    }

    /// The pointer is on the apps' stretch or its arrows (logical px).
    fn on_scroller(&self, x: f32, y: f32) -> bool {
        let (vx, vw) = self.view;
        vw > 0.0
            && x >= vx
            && x < vx + vw + ARROWS_W
            && y >= self.bar_y
            && y < self.bar_y + self.bar_h
    }

    /// The apps moved under a still pointer: nothing is hovered until it moves.
    fn unhover(&mut self) -> Option<Action> {
        self.hovered.take().map(|_| Action::Hover(None))
    }

    fn set_arrow_hot(&mut self, a: i32) {
        if a != self.arrow_hot {
            self.arrow_hot = a;
            self.ui.set_arrow_hot(a);
        }
    }

    /// A right click at logical (x, y): on a tile itself (not just near it, as `tile_at`
    /// counts for hovering), else on a bubble's background.
    pub(super) fn menu_at(&self, x: f32, y: f32) -> Option<MenuAt> {
        let on = |i: usize| {
            self.tiles
                .row_data(i)
                .is_some_and(|t| x >= t.x - GAP && x < t.x + t.size + GAP)
        };
        match self.tile_at(x).filter(|&i| on(i)) {
            Some(0) => Some(MenuAt::Start),
            Some(i) => Some(MenuAt::App(i - 1)),
            None => ((x >= self.group.0
                && x < self.group.1
                && y >= self.bar_y
                && y < self.bar_y + self.bar_h)
                || (y >= self.strip.0 && y < self.strip.1))
                .then_some(MenuAt::Bar),
        }
    }

    /// Logical y is off the bar with nothing rising out of it (no magnifier) and no drag holding
    /// the pointer. Right at its edge, like Windows' taskbar: a margin past it kept a tile hovered
    /// with the pointer already above the bar.
    pub(super) fn off_bar(&self, x: f32, y: f32) -> bool {
        if self.ts.drag.is_some() || self.tray_grab {
            return false;
        }
        let out = if self.top {
            y >= self.bar_y + self.bar_h
        } else {
            y < self.bar_y
        };
        if !out || self.max_scale <= 1.0 {
            return out;
        }
        // With the magnifier only the icons rise out of the bar: past the bar, the dock is the
        // column over a tile up to the top of the grown icon. Elsewhere (over widgets, the tray, the
        // label) the windows behind take the pointer.
        let grown = self.tile * self.max_scale + 4.0;
        let past = if self.top {
            y > self.bar_y + (self.bar_h - self.tile) / 2.0 + grown
        } else {
            y < self.bar_y + (self.bar_h + self.tile) / 2.0 - grown
        };
        past || self.tile_at(x).is_none()
    }

    /// Logical x; in the room an island leaves around what it holds, the nearest thing in it: a
    /// click anywhere on the island of a lone icon is the icon's.
    fn into(&self, x: f32) -> f32 {
        let at = |p: &Placed| p.x + self.dx(self.side(p.seg));
        let Some(p) = self
            .placed
            .iter()
            .find(|p| !matches!(p.seg, Seg::Main | Seg::Start) && x >= at(p) && x < at(p) + p.w)
        else {
            return x;
        };
        if self.on_sd(x) {
            return x;
        }
        let (l, r) = (at(p), at(p) + p.w);
        let row = Some((self.tray_x + self.tray_dx, self.tray_w)).filter(|_| p.seg == Seg::Tray);
        let boxes = (0..self.wbox.len())
            .map(|i| self.wx(i))
            .chain(row)
            .filter(|b| b.1 > 0.0 && b.0 < r && b.0 + b.1 > l);
        // Just inside its far end, which isn't its own.
        boxes
            .map(|(bx, bw)| x.clamp(bx, bx + bw - 0.01))
            .min_by(|a, b| (a - x).abs().total_cmp(&(b - x).abs()))
            .unwrap_or(x)
    }

    /// Is logical (x, y) on the tray row (or is a drag from it in progress)?
    pub(super) fn tray_hit(&self, x: f32, y: f32) -> bool {
        let x = self.into(x);
        self.tray_w > 0.0
            && (self.tray_grab
                || (x >= self.tray_x + self.tray_dx
                    && x < self.tray_x + self.tray_dx + self.tray_w
                    && y >= self.bar_y
                    && y < self.bar_y + self.bar_h))
    }

    /// Logical x is on the "show desktop" strip.
    pub(super) fn on_sd(&self, x: f32) -> bool {
        {
            let at = self.sd_x + self.dx(self.sd_mv);
            self.sd_w > 0.0 && x >= at && x < at + self.sd_w + 5.0
        }
    }

    /// The widget card under logical (x, y) (its box over the bar).
    pub(super) fn widget_at(&self, x: f32, y: f32) -> Option<usize> {
        if y < self.bar_y || y >= self.bar_y + self.bar_h {
            return None;
        }
        let x = self.into(x);
        // The first tray widget's box reaches back over the tray row's last slot (dock.rs
        // `TRAY_WGAP`): that strip is the slot's.
        let tx = self.tray_x + self.tray_dx;
        if self.tray_w > 0.0 && x >= tx && x < tx + self.tray_w {
            return None;
        }
        // Over a bubble grown into a narrower panel, the ones that closed in on it go first.
        let of = |i: usize| {
            bubble_of(
                &self.wl,
                self.cards.iter().map(String::as_str),
                &self.rest,
                i,
            )
        };
        let gone: Vec<_> = self.grown.iter().filter_map(|g| of(g.0)).collect();
        let other = self
            .placed
            .iter()
            .enumerate()
            .any(|(j, p)| !gone.contains(&j) && x >= p.x && x < p.x + p.w);
        (0..self.wbox.len()).find(|&i| {
            let (bx, bw) = self.wx(i);
            bw > 0.0
                && x >= bx
                && x < bx + bw
                && !(other && of(i).is_some_and(|b| gone.contains(&b)))
        })
    }

    /// `make(x, y)` with (x, y) relative to widget `i`'s content box, as the widget draws it: down
    /// a vertical bar its column of cells (widgets/stack.rs), upright, `COL_PAD` in from the bar's sides.
    pub(super) fn widget_action(
        &self,
        i: Option<usize>,
        x: f32,
        y: f32,
        make: impl FnOnce(f32, f32) -> WIn,
    ) -> Action {
        let bx = i
            .filter(|&i| i < self.wbox.len())
            .map_or(0.0, |i| self.wx(i).0 + WPAD);
        let x = self.into(x);
        if self.vert {
            return Action::Widget(i, make(y - self.bar_y - crate::widgets::COL_PAD, x - bx));
        }
        Action::Widget(i, make(x - bx, y - self.bar_y))
    }

    /// `lx`: logical x in the window; `px`, `py`: physical px in the window.
    pub(super) fn tray_action(&self, what: TrayWhat, lx: f32, px: i32, py: i32) -> Action {
        let p = self.layer.pos;
        Action::Tray(TrayIn {
            what,
            x: self.into(lx) - self.tray_x - self.tray_dx,
            screen: POINT {
                x: p.x + px,
                y: p.y + py,
            },
        })
    }

    /// The app tile (Start is not one) under window px (x, y), for the wheel (app.rs): not on the
    /// tray row or a widget card, nor under a drag of the bar's pieces.
    pub fn app_at(&self, x: i32, y: i32) -> Option<usize> {
        let k = self.mon.scale;
        let (x, y) = if self.vert {
            (y as f32 / k, x as f32 / k)
        } else {
            (x as f32 / k, y as f32 / k)
        };
        if self.arr.is_some()
            || self.off_bar(x, y)
            || self.widget_at(x, y).is_some()
            || self.tray_hit(x, y)
        {
            return None;
        }
        self.tile_at(x)?.checked_sub(1)
    }

    /// Input from this dock's window. Also forwarded to Slint (TouchAreas etc. work).
    pub fn on_msg(&mut self, m: Msg) -> Option<Action> {
        self.touched = Some(std::time::Instant::now());
        // A piece of the bar is being dragged (arrange.rs).
        if self.arr.is_some() {
            return self.arrange_msg(m);
        }
        let k = self.mon.scale;
        // Window px to the bar's axes: along it, across it (a vertical bar's window turned).
        let vert = self.vert;
        let at = |x: i32, y: i32| {
            if vert {
                LogicalPosition::new(y as f32 / k, x as f32 / k)
            } else {
                LogicalPosition::new(x as f32 / k, y as f32 / k)
            }
        };
        match m {
            // Without the magnifier only the bar is the dock (dock.slint's hit area): the name
            // label drawn above it takes the pointer, but as if it weren't there.
            Msg::Move(x, y) if self.grab.is_none() && self.off_bar(at(x, y).x, at(x, y).y) => {
                return self.on_msg(Msg::Leave);
            }
            Msg::Down(_, x, y) if self.off_bar(at(x, y).x, at(x, y).y) => {}
            // On what the screen's edge cuts off: letting go brings more of it (`pan_press`).
            Msg::Down(Button::Left, x, y) if self.cut_at(at(x, y).x) != 0 => {
                self.pan_press = self.cut_at(at(x, y).x)
            }
            Msg::Move(x, y) => {
                self.layer.forward(m, k);
                let (px, py) = (at(x, y).x, at(x, y).y);
                if self.grab.is_some() {
                    return self.arr_start(px, py); // pressed, not yet a drag: what's lit stays
                }
                if self.pointer.is_none() {
                    self.layer.raise(); // the label above the bar must not end up under a window
                }
                self.pointer = Some((px, py));
                self.moving = true;
                let sd = self.on_sd(px);
                if sd != self.sd_hot {
                    self.sd_hot = sd;
                    self.ui.set_sd_hot(sd);
                }
                let a = if self.ts.drag.is_none() {
                    self.arrow_at(px, py)
                } else {
                    0
                };
                self.set_arrow_hot(a);
                // Dragging an app tile: its slot is the nearest one; no hover changes meanwhile.
                // On the middle of a tile it can go into (`can_merge`) it stays put instead: held
                // there they make a folder (`hold_on`); it passes that tile once past its middle.
                if let Some(id) = self.ts.drag_to(px) {
                    let from = self.ts.row_of(id)?;
                    let n = self.tiles.row_count();
                    let row_x = self.row_cx - self.row_w / 2.0;
                    let f = (px + self.scroll
                        - row_x
                        - self.tile_origin()
                        - self.lead()
                        - self.tile / 2.0)
                        / (self.tile + GAP);
                    let to = f.round().clamp(1.0, (n - 1) as f32) as usize;
                    if to != from && self.can_merge(from, to) {
                        let past = f - to as f32; // where on that tile, -0.5..0.5 of a slot
                        if past.abs() < 0.28 {
                            self.hold_on(Some(to));
                            return None;
                        }
                        self.hold_on(None);
                        // Before its middle, coming from the other side: not past it yet.
                        if (to > from && past < 0.0) || (to < from && past > 0.0) {
                            return None;
                        }
                    } else {
                        self.hold_on(None);
                    }
                    return (to != from).then_some(Action::Reorder(from - 1, to - 1));
                }
                // The tray row before tiles and widgets: an icon dragged from it keeps the pointer
                // over them, and leaving the row reaches it (else its last slot stays lit). Coming
                // from a widget card, the card hears its leave first.
                if self.tray_grab || self.tray_in || (self.whov.is_none() && self.tray_hit(px, py))
                {
                    self.tray_in = self.tray_hit(px, py);
                    return Some(self.tray_action(
                        if self.tray_in {
                            TrayWhat::Move
                        } else {
                            TrayWhat::Out
                        },
                        px,
                        x,
                        y,
                    ));
                }
                let t = self.tile_at(px);
                if t != self.hovered {
                    self.hovered = t;
                    self.no_label = false;
                    if t == Some(0) {
                        return Some(Action::StartHover);
                    }
                    return Some(Action::Hover(t.and_then(|t| t.checked_sub(1))));
                }
                // On a widget card, or just off one.
                let w = self.widget_at(px, py);
                if w.is_some() || self.whov.is_some() {
                    if w != self.whov {
                        self.whov = w;
                        self.ui.set_whot(w.map_or(-1, |w| w as i32));
                    }
                    return Some(self.widget_action(w, px, py, WIn::Move));
                }
            }
            Msg::Leave => {
                self.layer.forward(m, k);
                self.pointer = None;
                self.moving = true;
                if std::mem::take(&mut self.sd_hot) {
                    self.ui.set_sd_hot(false);
                }
                self.set_arrow_hot(0);
                if self.whov.take().is_some() {
                    self.ui.set_whot(-1);
                    return Some(Action::Widget(None, WIn::Leave));
                }
                self.no_label = false;
                if self.hovered.take().is_some() {
                    return Some(Action::Hover(None));
                }
                if std::mem::take(&mut self.tray_in) {
                    return Some(self.tray_action(TrayWhat::Out, 0.0, 0, 0));
                }
            }
            Msg::Down(b, x, y) => {
                self.pan_press = 0;
                self.layer.forward(m, k);
                if self.tray_hit(at(x, y).x, at(x, y).y) {
                    return Some(self.tray_action(TrayWhat::Down(b), at(x, y).x, x, y));
                }
                let (lx, ly) = (at(x, y).x, at(x, y).y);
                if b == Button::Left {
                    self.arr_press(lx, ly);
                }
                if let Some(w) = self.widget_at(lx, ly) {
                    return Some(self.widget_action(Some(w), lx, ly, |x, y| WIn::Down(b, x, y)));
                }
                if b == Button::Left
                    && let Some(t) = self.tile_at(at(x, y).x)
                {
                    self.ts.press(t, at(x, y).x);
                }
            }
            Msg::Up(Button::Left, ..) if self.pan_press != 0 => {
                let d = std::mem::take(&mut self.pan_press) as f32 * self.win_w * 0.6;
                // What was under the pointer goes: nothing is hovered until it moves.
                return if self.pan_by(d) {
                    self.on_msg(Msg::Leave)
                } else {
                    None
                };
            }
            Msg::Up(b, x, y) => {
                self.grab = None;
                self.layer.forward(m, k);
                if b == Button::Left && self.ts.drag.is_none() && self.on_sd(at(x, y).x) {
                    self.ts.release(None);
                    return Some(Action::ShowDesktop);
                }
                // The arrows: a stretch back or on (what shows, in whole slots).
                let arrow = self.arrow_at(at(x, y).x, at(x, y).y);
                if b == Button::Left && self.ts.drag.is_none() && arrow != 0 {
                    self.ts.release(None);
                    self.scroll_by(arrow as f32 * self.view.1);
                    return self.unhover();
                }
                if self.tray_hit(at(x, y).x, at(x, y).y) {
                    return Some(self.tray_action(TrayWhat::Up(b), at(x, y).x, x, y));
                }
                let (lx, ly) = (at(x, y).x, at(x, y).y);
                if self.ts.drag.is_none()
                    && let Some(w) = self.widget_at(lx, ly)
                {
                    self.ts.release(None); // a press that began on a tile ends here: no click
                    return Some(self.widget_action(Some(w), lx, ly, |x, y| WIn::Up(b, x, y)));
                }
                let t = self.tile_at(at(x, y).x);
                match b {
                    Button::Left => {
                        // Dropped on a tile it was held on: into a folder with it.
                        let dragged = self.ts.drag.and_then(|id| self.ts.row_of(id));
                        let onto = self.take_armed();
                        return match self.ts.release(t)? {
                            true => {
                                self.moving = true;
                                Some(Action::Drop(
                                    dragged
                                        .zip(onto)
                                        .filter(|&(a, b)| a > 0 && b > 0)
                                        .map(|(a, b)| (a - 1, b - 1)),
                                ))
                            }
                            false => Some(if t? == 0 {
                                Action::Start
                            } else {
                                Action::Click(t? - 1)
                            }),
                        };
                    }
                    Button::Right => {
                        // The menu opens over the tile: its name label would sit under it.
                        self.no_label = true;
                        self.moving = true;
                        return self.menu_at(lx, ly).map(Action::Menu);
                    }
                    Button::Middle => {}
                }
            }
            // A drag over the bar: the magnifier follows it, so the user sees where files would land.
            // Held on an app or on "show desktop" it brings that up (`Action::DragHover`).
            Msg::DragOver(x, y) => {
                let (px, py) = (at(x, y).x, at(x, y).y);
                self.pointer = Some((px, py));
                self.moving = true;
                self.layer.raise();
                let on = !self.off_bar(px, py);
                let sd = on && self.on_sd(px);
                if sd != self.sd_hot {
                    self.sd_hot = sd;
                    self.ui.set_sd_hot(sd);
                }
                let held = if sd {
                    Some(Held::Desktop)
                } else {
                    self.tile_at(px)
                        .filter(|_| on)
                        .and_then(|t| t.checked_sub(1))
                        .map(Held::App)
                };
                if held != self.held {
                    self.held = held;
                    return Some(Action::DragHover(held));
                }
            }
            Msg::DragLeave => {
                self.pointer = None;
                self.moving = true;
                if std::mem::take(&mut self.sd_hot) {
                    self.ui.set_sd_hot(false);
                }
                if self.held.take().is_some() {
                    return Some(Action::DragHover(None));
                }
            }
            Msg::Dropped(x, y) => {
                self.pointer = None;
                self.moving = true;
                if std::mem::take(&mut self.sd_hot) {
                    self.ui.set_sd_hot(false);
                }
                self.held = None;
                let files = crate::platform::take_dropped();
                // "Show desktop" brought the desktop up to drop there: nothing lands on the bar.
                if files.is_empty() || self.on_sd(at(x, y).x) {
                    return Some(Action::DragHover(None));
                }
                return Some(Action::Files(files, self.drop_slot(at(x, y).x)));
            }
            Msg::Wheel(d, x, y) => {
                self.layer.forward(m, k);
                let (lx, ly) = (at(x, y).x, at(x, y).y);
                // A bar longer than its screen (up / away: back), the apps first where they scroll too.
                let apps = self.on_scroller(lx, ly)
                    && if d > 0 {
                        self.scroll_to > 0.0
                    } else {
                        self.scroll_to < self.scroll_max
                    };
                if self.pans() && !apps {
                    return if self.pan_by(-(d as f32 / 120.0) * PAN_STEP) {
                        self.on_msg(Msg::Leave)
                    } else {
                        None
                    };
                }
                if let Some(w) = self.widget_at(lx, ly) {
                    return Some(self.widget_action(Some(w), lx, ly, |x, y| WIn::Wheel(d, x, y)));
                }
                if self.tray_hit(lx, ly) {
                    return Some(self.tray_action(TrayWhat::Wheel(d), lx, x, y));
                }
                // Scrolled apps: a slot per notch (up / away: back).
                if self.on_scroller(lx, ly) {
                    self.scroll_by(-(d as f32 / 120.0) * (self.tile + GAP));
                    return self.unhover();
                }
            }
            _ => {}
        }
        None
    }
}
