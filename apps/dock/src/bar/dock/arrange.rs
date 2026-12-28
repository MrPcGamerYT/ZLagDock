//! Moving the bar's pieces on the bar itself: a dock's side of it (what a drop saves, and Esc, are
//! bar/arrange.rs'). While the bar isn't locked (`lockBar`), a press on one that travels a few px
//! picks it up; a press that doesn't is a click as ever.
//!
//! Drag a widget by its content, a bubble by its edge or its Start button: a bubble to reorder the
//! bubbles; a widget to reorder it within its card / the bar / the tray, onto another card or part
//! of the bar (they share it), or into a gap between bubbles (a bubble of its own). A widget alone
//! in its card moves with its card, and can join others the same way. Windows' tray icons taken out
//! onto the bar (volume, network, battery) are widgets here; dropped onto the tray they go back in
//! it (bar/arrange.rs `Dest::Tray`). Apps and the tray's icons have drags of their own (tiles.rs,
//! tray/input.rs), locked or not, as on Windows' taskbar. On a spread-out bar the main bar goes to
//! whichever of its three places (left edge, centre, right edge: `align`) is nearest to where it's
//! held; the other bubbles stay put.
//!
//! The drop is decided on a snapshot of the layout taken when the drag starts, so nothing under
//! the pointer moves while it decides. It shows live: the bar is laid out as if dropped (`wl` /
//! `saved_order` / `main_at` stand in for the saved ones, kept in `Arr::real`), the neighbours
//! make room and what's held shows dimmed in the place it would take, the card it joins lit. What's
//! held itself follows the pointer off the bar, beside it, so it covers nothing of what's under it.
//! (Only one of Windows' tray icons headed back to the tray isn't laid out: the tray lights up and
//! a line shows where.) A drop saves one `Change`
//! (`settings::update`, like the widget menu's group edits); the preview it showed is exactly what
//! the saved settings lay out, so nothing jumps when they come back as `Event::Settings`. Esc, or
//! letting go far from the bar, leaves it as it was.
//!
//! Down a vertical bar everything here is in the bar's axes (along it, across it, like the rest of the
//! layout), arrange.slint turning each piece.
use super::*;
use crate::bar::arrange::{Change, Dest, Pos};
use crate::platform::{Msg, set_cursor};
use crate::ui::{AItem, ArrState};
use crate::widgets::card_key;
use windows::Win32::UI::WindowsAndMessaging::IDC_SIZEALL;
use zlagdock_core::settings as cfg;

/// Px the pointer travels before a press becomes a drag (tiles.rs: the same).
const DRAG_AFTER: f32 = 6.0;
/// What's around a widget lifted out of its card.
const LIFT: f32 = 6.0;

#[test]
fn start_accepts_drops_before_the_button_and_keeps_app_drops_separate() {
    let widget = |place, rank: usize| WLay {
        id: rank.to_string(),
        place,
        rank,
        card: format!("w:{rank}"),
        w: 40.0,
        edge: false,
    };
    let snap = Snap {
        bubbles: vec![("main".into(), 100.0, 400.0)],
        zones: vec![
            (Target::BeforeStart, 100.0, 60.0, 0.0),
            (Target::Row, 100.0, 400.0, 16.0),
        ],
        wl: vec![widget(Place::Dock, 0)],
        wbox: vec![(400.0, 40.0)],
        full: false,
        spread: false,
        side: 0,
    };
    let mut d = Drag {
        grab: Grab::Widget(0),
        carry: Some(0),
        x0: 420.0,
        bx: 400.0,
        bw: 40.0,
        x: 420.0,
        away: false,
        to: None,
        snap,
    };
    assert_eq!(
        Dock::land_at(&d, 120.0, 600.0),
        Some(Land::Into(Target::BeforeStart, 0))
    );
    assert_eq!(Dock::land_at(&d, 220.0, 600.0), None);
    assert_eq!(Dock::land_at(&d, 90.0, 600.0), Some(Land::Gap(0)));
    d.snap.full = true;
    d.snap.bubbles.clear();
    d.snap.wl.push(widget(Place::BeforeStart, 1));
    d.snap.wbox.push((110.0, 40.0));
    assert_eq!(
        Dock::land_at(&d, 115.0, 600.0),
        Some(Land::Into(Target::BeforeStart, 0))
    );
    assert_eq!(
        Dock::land_at(&d, 148.0, 600.0),
        Some(Land::Into(Target::BeforeStart, 1))
    );
    d.snap.wl[0].place = Place::BeforeStart;
    assert_eq!(
        Dock::land_at(&d, 220.0, 600.0),
        Some(Land::Into(Target::Row, 0))
    );
}
/// Dragged this far off the bar, the drop changes nothing (a way to let go).
const AWAY: f32 = 70.0;

/// A drag of the bar's pieces, for app.rs.
pub enum Arranged {
    /// One started: what was open closes.
    Start,
    /// A drop: save it.
    Save(Change),
}

#[derive(Clone, PartialEq, Debug)]
pub(super) enum Grab {
    /// A bubble by its `bubbleOrder` key ("main", "start", "tray", "w:<id>", "g:<group>").
    Bubble(String),
    /// A widget (registry slot) sharing its card, or in the bar, or by the tray.
    Widget(usize),
}

impl Grab {
    fn is_main(&self) -> bool {
        matches!(self, Grab::Bubble(k) if k == "main")
    }
}

/// Where a widget can go.
#[derive(Clone, PartialEq, Debug)]
enum Target {
    /// A widget card (its key).
    Card(String),
    /// Just before the Start button, including in its own bubble.
    BeforeStart,
    /// Inside the bar after the apps (attached / full width: includes bubble widgets).
    Row,
    /// Next to the tray.
    Tray,
}

/// Where a drop lands.
#[derive(Clone, PartialEq, Debug)]
enum Land {
    /// Between bubbles, before the j-th (of the others, for a dragged bubble).
    Gap(usize),
    /// Into a target, before its j-th widget (the dragged one left out).
    Into(Target, usize),
    /// A spread-out bar's main bar: at the left edge, the centre or the right edge (-1, 0, 1).
    Side(i32),
}

/// The layout when the drag started.
struct Snap {
    /// The bubbles in the order drawn: key, x, width.
    bubbles: Vec<(String, f32, f32)>,
    /// Where widgets go: target, x, width, and the band at each end that is the gap beside it.
    /// The tray first: in the bar's row it lies inside the main bubble.
    zones: Vec<(Target, f32, f32, f32)>,
    wl: Vec<WLay>,
    /// Each widget's box (x, width; 0: not shown).
    wbox: Vec<(f32, f32)>,
    /// Attached / full width: one bar, no bubbles to make or reorder.
    full: bool,
    /// Spread out, and where its main bar is (`Dock::main_at`).
    spread: bool,
    side: i32,
}

struct Drag {
    grab: Grab,
    /// The widget it carries: a widget, or a card holding just one (it can join others).
    carry: Option<usize>,
    x0: f32,
    /// The grabbed thing's box at the start.
    bx: f32,
    bw: f32,
    /// The pointer now, and too far off the bar for a drop.
    x: f32,
    away: bool,
    to: Option<Land>,
    snap: Snap,
}

/// The layout as saved while a live preview stands in for it.
#[derive(Clone)]
struct Real {
    wl: Vec<WLay>,
    order: Vec<String>,
    side: i32,
}

/// A drag on its way.
pub(super) struct Arr {
    anim: bool,
    drag: Drag,
    real: Option<Real>,
    bubs: Rc<VecModel<AItem>>,
    wids: Rc<VecModel<AItem>>,
}

/// Which target widget `l` is in.
fn home(l: &WLay, full: bool) -> Target {
    match l.place {
        Place::BeforeStart => Target::BeforeStart,
        Place::Tray => Target::Tray,
        Place::Bubble if !full => Target::Card(l.card.clone()),
        _ => Target::Row,
    }
}

/// The widgets in target `t` in their order, `skip` left out.
fn peers(s: &Snap, t: &Target, skip: Option<usize>) -> Vec<usize> {
    let mut v: Vec<usize> = (0..s.wl.len())
        .filter(|&i| Some(i) != skip && s.wbox[i].1 > 0.0 && home(&s.wl[i], s.full) == *t)
        .collect();
    v.sort_by_key(|&i| s.wl[i].rank);
    v
}

/// The bar laid out from settings `s` (a drop applied to them): each widget's place, card and rank
/// as the registry will report them once `s` is saved; widths as they are.
fn preview(real: &[WLay], s: &Settings) -> Vec<WLay> {
    real.iter()
        .map(|l| match s.widgets.iter().position(|w| w.id == l.id) {
            Some(r) => WLay {
                id: l.id.clone(),
                place: s.widgets[r].place,
                card: card_key(&s.widgets[r]),
                w: l.w,
                rank: r,
                edge: l.edge,
            },
            None => l.clone(),
        })
        .collect()
}

impl Dock {
    /// A piece of the bar is being dragged.
    pub fn arranging(&self) -> bool {
        self.arr.is_some()
    }

    /// The left button went down at logical (x, y): what it may drag.
    pub(super) fn arr_press(&mut self, px: f32, py: f32) {
        self.grab = if self.locked || !self.grown.is_empty() {
            None
        } else {
            self.arr_grab_at(px, py).map(|g| (g, px, py))
        };
    }

    /// The pointer moved with something pressed: past `DRAG_AFTER` it's a drag.
    pub(super) fn arr_start(&mut self, px: f32, py: f32) -> Option<Action> {
        let (_, x0, y0) = self.grab.as_ref()?;
        if (px - x0).abs().max((py - y0).abs()) < DRAG_AFTER {
            return None;
        }
        let (g, x0, _) = self.grab.take()?;
        let drag = self.arr_begin(&g, x0)?;
        // Whatever else the pointer was doing ends here.
        self.layer.forward(Msg::Leave, self.mon.scale);
        self.ts.release(None);
        (
            self.pointer,
            self.hovered,
            self.whov,
            self.tray_in,
            self.no_label,
            self.sd_hot,
        ) = (None, None, None, false, false, false);
        self.ui.set_whot(-1);
        self.ui.set_sd_hot(false);
        let (bubs, wids) = (Rc::new(VecModel::default()), Rc::new(VecModel::default()));
        self.ui.set_arr_bubbles(bubs.clone().into());
        self.ui.set_arr_widgets(wids.clone().into());
        self.arr = Some(Arr {
            anim: crate::bar::arrange::animations(),
            drag,
            real: None,
            bubs,
            wids,
        });
        self.moving = true;
        set_cursor(Some(IDC_SIZEALL));
        self.arr_sync();
        Some(Action::Arrange(Arranged::Start))
    }

    /// The drag ends; what its preview showed goes back, unless it's `saved`.
    fn arr_end(&mut self, mut a: Arr, saved: bool) {
        if !saved {
            self.arr_show(&mut a, None);
        }
        set_cursor(None);
        self.ui.set_arr(ArrState {
            on: false,
            held: -1,
            ghost_on: false,
            caret_on: false,
            target_on: false,
            ..self.ui.get_arr()
        });
        self.moving = true;
    }

    /// The saved layout back in place of a preview.
    fn put_back(&mut self, r: Real) {
        (self.wl, self.saved_order, self.main_at) = (r.wl, r.order, r.side);
    }

    /// Esc, or the settings changed under a drag: it ends, nothing dropped, and the button that
    /// still has to come up does nothing.
    pub fn arr_cancel(&mut self) {
        self.grab = None;
        if let Some(a) = self.arr.take() {
            self.arr_end(a, false);
            self.deaf = true;
        }
    }

    /// The registry's layout changed (a widget's width) while a preview stands in for it: keep the
    /// new one as the saved one, preview on top of it. True: handled.
    pub(super) fn arr_widgets(&mut self, wl: &[WLay]) -> bool {
        let Some(mut a) = self.arr.take() else {
            return false;
        };
        let stood_in = a.real.is_some();
        if let Some(r) = &mut a.real {
            r.wl = wl.to_vec();
        }
        if stood_in {
            let c = self.arr_change(&a.drag);
            self.arr_show(&mut a, c.as_ref());
        }
        self.arr = Some(a);
        stood_in
    }

    /// Pointer input under a drag (instead of `on_msg`'s). With the button down the window keeps the
    /// pointer (platform: SetCapture).
    pub(super) fn arrange_msg(&mut self, m: Msg) -> Option<Action> {
        let k = self.mon.scale;
        // Window px to the bar's axes (along it, across it), as `on_msg`.
        let vert = self.vert;
        let at = |x: i32, y: i32| {
            if vert {
                (y as f32 / k, x as f32 / k)
            } else {
                (x as f32 / k, y as f32 / k)
            }
        };
        match m {
            Msg::Move(x, y) | Msg::Up(Button::Left, x, y) => {
                let mut a = self.arr.take()?;
                let (px, py) = at(x, y);
                a.drag.x = px;
                a.drag.away = self.arr_away(py);
                let to = self.arr_land(&a.drag, px, py);
                if to != a.drag.to {
                    a.drag.to = to;
                    let c = self.arr_change(&a.drag);
                    self.arr_show(&mut a, c.as_ref());
                }
                self.moving = true;
                if let Msg::Move(..) = m {
                    self.arr = Some(a);
                    self.arr_sync();
                    return None;
                }
                // What the preview shows (if any) is what the saved settings lay out.
                let c = self.arr_change(&a.drag);
                self.arr_end(a, c.is_some());
                c.map(|c| Action::Arrange(Arranged::Save(c)))
            }
            // Another button, or a press whose release went elsewhere.
            Msg::Down(..) => {
                self.arr_cancel();
                None
            }
            _ => None,
        }
    }

    /// The bubble order key of segment `s`.
    fn seg_key(&self, s: Seg) -> Option<String> {
        match s {
            Seg::Main => Some("main".into()),
            Seg::Start => Some("start".into()),
            Seg::Tray => Some("tray".into()),
            Seg::Card(n) => self.cards.get(n).cloned(),
        }
    }

    /// Widget `i` is alone in its bubble card: that card's key (its card's grip moves it).
    fn lone(&self, i: usize) -> Option<String> {
        let l = self.wl.get(i)?;
        let alone = self.shape != Shape::Full
            && l.place == Place::Bubble
            && self
                .wl
                .iter()
                .filter(|x| x.w > 0.0 && x.place == Place::Bubble && x.card == l.card)
                .count()
                == 1;
        alone.then(|| l.card.clone())
    }

    /// What a press at logical (x, y) would pick up: a widget; a bubble by anything of it but its
    /// apps, which have a drag of their own (Start is a handle, it goes nowhere by itself).
    fn arr_grab_at(&self, px: f32, py: f32) -> Option<Grab> {
        if py < self.bar_y || py >= self.bar_y + self.bar_h || self.on_sd(px) {
            return None;
        }
        if let Some(i) = self.widget_at(px, py) {
            return Some(match self.lone(i) {
                Some(key) => Grab::Bubble(key),
                None => Grab::Widget(i),
            });
        }
        if self.shape == Shape::Full
            || self.arrow_at(px, py) != 0
            || matches!(self.menu_at(px, py), Some(MenuAt::App(_)))
        {
            return None;
        }
        self.target
            .iter()
            .find(|p| px >= p.x && px < p.x + p.w)
            .and_then(|p| self.seg_key(p.seg))
            .map(Grab::Bubble)
    }

    /// The layout as it is now, for a drag.
    fn arr_snap(&self) -> Snap {
        let full = self.shape == Shape::Full;
        let bubbles: Vec<(String, f32, f32)> = if full {
            Vec::new()
        } else {
            self.target
                .iter()
                .filter_map(|p| Some((self.seg_key(p.seg)?, p.x, p.w)))
                .collect()
        };
        let edge = |w: f32| (w / 4.0).min(16.0);
        let mut zones = Vec::new();
        // Start itself accepts the first drop, even with no widgets on its left. Give this
        // zone priority over the enclosing row, keeping gaps outside the bubble available.
        if self.tiles.row_count() > 0 {
            let start = self.ui.get_start_x();
            let left = if full {
                self.bar_x
            } else if self.start_split() {
                start - (self.seg_w[0] - self.tile) - self.pad
            } else {
                start - self.before_w - self.pad
            };
            zones.push((Target::BeforeStart, left, start + self.tile - left, 0.0));
        }
        let tray_end = self
            .wl
            .iter()
            .zip(&self.wbox)
            .filter(|(l, b)| l.place == Place::Tray && b.1 > 0.0)
            .map(|(_, b)| b.0 + b.1)
            .fold(self.tray_x + self.tray_w, f32::max);
        if self.tray_split {
            if let Some(b) = bubbles.iter().find(|b| b.0 == "tray") {
                zones.push((Target::Tray, b.1, b.2, edge(b.2)));
            }
        } else if tray_end > self.tray_x {
            let x0 = self.tray_x - TRAY_GAP / 2.0;
            zones.push((Target::Tray, x0, tray_end + TRAY_WPAD - x0, 0.0));
        }
        for (key, x, w) in &bubbles {
            let t = match key.as_str() {
                "main" => Target::Row,
                "start" | "tray" => continue,
                _ => Target::Card(key.clone()),
            };
            zones.push((t, *x, *w, edge(*w)));
        }
        if full {
            zones.push((Target::Row, self.bar_x, self.bar_w, 0.0));
        }
        if self.apart {
            zones.retain(|z| matches!(z.0, Target::Card(_) | Target::Tray)); // in Islands only tray icons go back (arr_begin)
        }
        Snap {
            bubbles,
            zones,
            wl: self.wl.clone(),
            wbox: self.wbox.iter().map(|b| (b.0, b.1)).collect(),
            full,
            spread: self.shape == Shape::Spread,
            side: self.main_at,
        }
    }

    /// A press on `g` at `x0` became a drag.
    fn arr_begin(&self, g: &Grab, x0: f32) -> Option<Drag> {
        let mut snap = self.arr_snap();
        let (carry, bx, bw) = match g {
            Grab::Widget(i) => {
                let b = *snap.wbox.get(*i)?;
                (Some(*i), b.0, b.1)
            }
            Grab::Bubble(key) => {
                let &(_, x, w) = snap.bubbles.iter().find(|b| b.0 == *key)?;
                let mut inside = (0..snap.wl.len()).filter(|&i| {
                    snap.wbox[i].1 > 0.0
                        && snap.wl[i].place == Place::Bubble
                        && snap.wl[i].card == *key
                });
                let carry = match (inside.next(), inside.next()) {
                    (Some(i), None) => Some(i),
                    _ => None,
                };
                (carry, x, w)
            }
        };
        // One of Windows' icons taken out: the tray must always be there to drop it back on, in any
        // design, even emptied, and over its whole width.
        let icon = carry.and_then(|i| snap.wl.get(i)).is_some_and(|l| {
            self.saved()
                .widgets
                .iter()
                .any(|w| w.id == l.id && cfg::icon_of(&w.kind).is_some())
        });
        if icon {
            match snap.zones.iter_mut().find(|z| z.0 == Target::Tray) {
                Some(z) => z.3 = 0.0,
                None => snap
                    .zones
                    .insert(0, (Target::Tray, self.tray_x - 16.0, 32.0, 0.0)),
            }
        } else if self.apart {
            snap.zones.retain(|z| z.0 != Target::Tray);
        }
        Some(Drag {
            grab: g.clone(),
            carry,
            x0,
            bx,
            bw,
            x: x0,
            away: false,
            to: None,
            snap,
        })
    }

    /// Too far off the bar for a drop.
    fn arr_away(&self, py: f32) -> bool {
        py < self.bar_y - AWAY || py > self.bar_y + self.bar_h + AWAY
    }

    /// Where the drag would land with the pointer at (x, y) (None: nowhere / where it was).
    fn arr_land(&self, d: &Drag, px: f32, py: f32) -> Option<Land> {
        if self.arr_away(py) {
            return None;
        }
        Self::land_at(d, px, self.win_w)
    }

    fn land_at(d: &Drag, px: f32, win_w: f32) -> Option<Land> {
        let s = &d.snap;
        // A spread-out bar's main bar: the place (`place` with each `side`) nearest to where its
        // middle is held. The order stays, so the other bubbles keep their edges.
        if s.spread && d.grab.is_main() {
            let items: Vec<(Seg, f32)> = s
                .bubbles
                .iter()
                .enumerate()
                .map(|(n, b)| {
                    (
                        if b.0 == "main" {
                            Seg::Main
                        } else {
                            Seg::Card(n)
                        },
                        b.2,
                    )
                })
                .collect();
            let held = d.bx + d.bw / 2.0 + px - d.x0;
            let off = |side: i32| {
                place(win_w, Shape::Spread, side, &items)
                    .into_iter()
                    .find(|p| p.seg == Seg::Main)
                    .map_or(f32::MAX, |m| (m.x + m.w / 2.0 - held).abs())
            };
            let side = [0, -1, 1]
                .into_iter()
                .map(|v| (v, off(v)))
                .min_by(|p, q| p.1.total_cmp(&q.1))
                .map_or(s.side, |v| v.0);
            return (side != s.side).then_some(Land::Side(side));
        }
        let own = d.carry.map(|i| home(&s.wl[i], s.full));
        let index = |t: &Target| {
            peers(s, t, d.carry)
                .iter()
                .filter(|&&i| s.wbox[i].0 + s.wbox[i].1 / 2.0 < px)
                .count()
        };
        // The first zone under the pointer (the in-row tray before the bar around it).
        let hit = s.zones.iter().find(|z| px >= z.1 && px < z.1 + z.2);
        if let (Grab::Widget(i), Some(z)) = (&d.grab, hit)
            && Some(&z.0) == own.as_ref()
        {
            // Among its neighbours; where it is: nothing.
            let j = index(&z.0);
            let was = peers(s, &z.0, Some(*i))
                .iter()
                .filter(|&&p| s.wl[p].rank < s.wl[*i].rank)
                .count();
            return (j != was).then(|| Land::Into(z.0.clone(), j));
        }
        // Onto another card, the bar or the tray (away from their ends, which are the gaps beside them).
        if d.carry.is_some()
            && let Some(z) = hit
            && Some(&z.0) != own.as_ref()
            && px >= z.1 + z.3
            && px < z.1 + z.2 - z.3
        {
            return Some(Land::Into(z.0.clone(), index(&z.0)));
        }
        if s.bubbles.is_empty() {
            return None; // one bar: no bubble to make
        }
        let skip = match &d.grab {
            Grab::Bubble(k) => Some(k.as_str()),
            Grab::Widget(_) => None,
        };
        let j = s
            .bubbles
            .iter()
            .filter(|b| Some(b.0.as_str()) != skip && b.1 + b.2 / 2.0 < px)
            .count();
        // A bubble back in its own place: nothing.
        let was = skip.and_then(|k| s.bubbles.iter().position(|b| b.0 == k));
        (was != Some(j)).then_some(Land::Gap(j))
    }

    /// What dropping `d` now saves (None: nothing changes).
    fn arr_change(&self, d: &Drag) -> Option<Change> {
        let s = &d.snap;
        let id = |i: usize| s.wl.get(i).map(|l| l.id.clone());
        let keys = |skip: &str| -> Vec<String> {
            s.bubbles
                .iter()
                .map(|b| b.0.clone())
                .filter(|b| b != skip)
                .collect()
        };
        match (d.to.as_ref()?, &d.grab) {
            (Land::Side(v), _) => Some(Change::Align(
                match *v {
                    -1 => "left",
                    1 => "right",
                    _ => "center",
                }
                .into(),
            )),
            (Land::Gap(j), Grab::Bubble(key)) => {
                let mut o = keys(key.as_str());
                o.insert((*j).min(o.len()), key.clone());
                Some(Change::Order(o))
            }
            (Land::Gap(j), Grab::Widget(i)) => {
                let id = id(*i)?;
                let key = format!("w:{id}");
                let mut o = keys(key.as_str());
                o.insert((*j).min(o.len()), key);
                Some(Change::Widget {
                    id,
                    to: Dest::Own(o),
                    at: Pos::End,
                })
            }
            (Land::Into(t, j), _) => {
                let i = d.carry?;
                let p = peers(s, t, Some(i));
                let at = match (p.get(*j), p.last()) {
                    (Some(&n), _) => Pos::Before(id(n)?),
                    (None, Some(&n)) => Pos::After(id(n)?),
                    (None, None) => Pos::End,
                };
                let to = if home(&s.wl[i], s.full) == *t {
                    Dest::Here
                } else {
                    match t {
                        Target::Card(k) => Dest::Card(k.clone()),
                        Target::BeforeStart => Dest::BeforeStart,
                        Target::Row => Dest::Dock,
                        Target::Tray => Dest::Tray,
                    }
                };
                Some(Change::Widget { id: id(i)?, to, at })
            }
        }
    }

    /// The settings a drop changes.
    fn saved(&self) -> Settings {
        #[cfg(test)]
        if let Some(s) = &self.saved {
            return s.clone();
        }
        (*cfg::get()).clone()
    }

    /// Lay the bar out as if `c` were dropped, else as saved.
    fn arr_show(&mut self, a: &mut Arr, c: Option<&Change>) {
        let after = c.map(|c| {
            let mut s = self.saved();
            c.apply(&mut s);
            laid_out(&s).into_owned()
        });
        // (One of Windows' tray icons back in the tray is no widget any more.)
        let stays = |s: &Settings| !matches!(c, Some(Change::Widget { id, .. }) if !s.widgets.iter().any(|w| w.id == *id));
        match after.filter(stays) {
            Some(s) => {
                let real = a
                    .real
                    .get_or_insert_with(|| Real {
                        wl: self.wl.clone(),
                        order: self.saved_order.clone(),
                        side: self.main_at,
                    })
                    .clone();
                self.wl = preview(&real.wl, &s);
                self.main_at = main_side(&s.align);
                self.saved_order = s.bubble_order;
            }
            None => {
                let Some(r) = a.real.take() else { return };
                self.put_back(r);
            }
        }
        self.relayout();
    }

    /// The overlay's models and state from where things are now (each move and each frame).
    pub(super) fn arr_sync(&mut self) {
        let Some(a) = &self.arr else { return };
        let full = self.shape == Shape::Full;
        let d = &a.drag;
        // Bubbles as drawn (dock.slint's glass: the bubbles model).
        let bubs: Vec<AItem> = if full {
            Vec::new()
        } else {
            self.placed
                .iter()
                .enumerate()
                .map(|(i, p)| {
                    let held = matches!((&d.grab, self.seg_key(p.seg)), (Grab::Bubble(g), Some(key)) if *g == key);
                    let (x, w) = self.bubbles.row_data(i).map_or((p.x, p.w), |b| (b.x - b.gl, b.w + b.gl + b.gr));
                    AItem { x, w, held, in_ghost: false }
                })
                .collect()
        };
        // A lone one's bubble is gone while it's in another's card: its own place there shows.
        let lone = d.carry.filter(|_| !bubs.iter().any(|b| b.held));
        let wids: Vec<AItem> = (0..self.wl.len())
            .map(|i| {
                let (x, w) = if i < self.wbox.len() {
                    self.wx(i)
                } else {
                    (0.0, 0.0)
                };
                let mate =
                    w > 0.0 && !full && self.wl[i].place == Place::Bubble && self.lone(i).is_none();
                AItem {
                    x,
                    w,
                    held: w > 0.0 && lone == Some(i),
                    in_ghost: mate
                        && matches!(&d.grab, Grab::Bubble(key) if *key == self.wl[i].card),
                }
            })
            .collect();
        for (model, rows) in [(&a.bubs, bubs), (&a.wids, wids)] {
            if model.row_count() == rows.len() {
                for (i, r) in rows.into_iter().enumerate() {
                    if model.row_data(i).as_ref() != Some(&r) {
                        model.set_row_data(i, r);
                    }
                }
            } else {
                model.set_vec(rows);
            }
        }
        // A solid surface matching the glass (its text colour tells dark from light): the veil over a
        // dragged bubble's place.
        let surface = if self.ui.get_fg().red() > 128 {
            Color::from_rgb_u8(0x2b, 0x2d, 0x33)
        } else {
            Color::from_rgb_u8(0xf7, 0xf8, 0xfa)
        };
        let mut st = ArrState {
            on: true,
            anim: a.anim,
            away: d.away,
            held: -1,
            ghost_slot: -1,
            surface,
            ..Default::default()
        };
        {
            let s = &d.snap;
            st.held = d.carry.map_or(-1, |i| i as i32);
            (st.ghost_on, st.ghost_x, st.ghost_w) = (true, d.bx + d.x - d.x0, d.bw);
            st.ghost_kind = matches!(d.grab, Grab::Widget(_)) as i32;
            // The main bar's ghost carries its app icons (their x relative to where it is now).
            (st.ghost_main, st.ghost_ox) = (d.grab.is_main(), self.bar_x);
            if let Some(b) = a.bubs.iter().find(|b| b.held) {
                st.ghost_ox = b.x;
            }
            if let Some(i) = d.carry {
                st.ghost_slot = i as i32;
                if st.ghost_kind == 1 {
                    st.ghost_x -= LIFT;
                    st.ghost_w += 2.0 * LIFT;
                }
                st.ghost_cx = if st.ghost_kind == 1 {
                    LIFT + WPAD
                } else {
                    self.pad + WPAD
                };
                st.ghost_cw = s.wl[i].w;
            }
            match &d.to {
                // Another card: lit, with its place in it.
                Some(Land::Into(t, _))
                    if a.real.is_some()
                        && d.carry.is_some_and(|i| home(&s.wl[i], s.full) != *t) =>
                {
                    if let Some(b) = d
                        .carry
                        .and_then(|i| {
                            bubble_of(
                                &self.wl,
                                self.cards.iter().map(String::as_str),
                                &self.placed,
                                i,
                            )
                        })
                        .and_then(|n| a.bubs.row_data(n))
                    {
                        (st.target_on, st.target_x, st.target_w) = (true, b.x, b.w);
                    }
                }
                // Back in the tray: it lights up, and a line where among its widgets.
                Some(Land::Into(t, j)) if d.carry.is_some_and(|i| home(&s.wl[i], s.full) != *t) => {
                    if let Some(z) = s.zones.iter().find(|z| z.0 == *t) {
                        (st.target_on, st.target_x, st.target_w) = (true, z.1, z.2);
                        let p = peers(s, t, d.carry);
                        let end = |i: usize| s.wbox[i].0 + s.wbox[i].1;
                        let left = j.checked_sub(1).and_then(|n| p.get(n)).map(|&i| end(i));
                        let right = p.get(*j).map(|&i| s.wbox[i].0);
                        let x = match (left, right) {
                            (Some(l), Some(r)) => (l + r) / 2.0,
                            (Some(l), None) => l + 3.0,
                            (None, Some(r)) => r - 3.0,
                            // No widgets there yet: after the apps / after the tray's icons.
                            (None, None) => match t {
                                Target::BeforeStart => (z.1 + z.2 - self.tile - 3.0).max(z.1 + 2.0),
                                Target::Row => (0..self.tiles.row_count())
                                    .last()
                                    .and_then(|n| self.tiles.row_data(n))
                                    .map_or(z.1 + self.pad, |r| r.x + r.size + 12.0),
                                _ => z.1 + z.2 - TRAY_WPAD - 3.0,
                            },
                        };
                        (st.caret_on, st.caret_x) = (true, x);
                    }
                }
                _ => {}
            }
        }
        if self.ui.get_arr() != st {
            self.ui.set_arr(st);
        }
    }
}
