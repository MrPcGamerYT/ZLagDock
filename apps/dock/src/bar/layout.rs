//! Where a dock's bubbles go: their order (`bubbleOrder`) and x / width per bar shape, and how
//! they glide between layouts.
use super::dock::EDGE_GAP;
use crate::widgets::card_key;
use zlagdock_core::settings::{Place, Settings, WidgetInstance};
use std::borrow::Cow;
use std::time::Instant;

/// Space between bubbles.
pub(super) const BUBBLE_GAP: f32 = 8.0;

/// A bubble: the main bar plus whatever the user split off.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Seg {
    Start,
    Main,
    Tray,
    /// Widget card n of the dock's `cards`.
    Card(usize),
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Shape {
    Pill,
    Full,
    Spread,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Placed {
    pub seg: Seg,
    pub x: f32,
    pub w: f32,
}

/// The bubbles gliding from where they were to `target`. A bubble that splits off comes out of
/// the main bar's end (a new widget card grows from its middle); one that goes away (`gone`, its
/// start and end) sinks back into the main bar. `tray_x`: where the tray icons were, so they glide
/// between the row and their own bubble too.
pub(super) struct Slide {
    pub(super) from: Vec<Placed>,
    pub(super) gone: Vec<(Placed, Placed)>,
    /// Set when the tray moves between the row and its own bubble.
    pub(super) tray_x: Option<f32>,
    pub(super) t0: Instant,
}

/// Where a bubble that appears or disappears starts or ends, next to main bar `m`.
pub(super) fn tucked(p: &Placed, m: &Placed) -> Placed {
    let x = match p.seg {
        Seg::Card(_) => return Placed { seg: p.seg, x: p.x + p.w / 2.0, w: 0.0 },
        _ if p.x + p.w / 2.0 > m.x + m.w / 2.0 => m.x + m.w - p.w,
        _ => m.x,
    };
    Placed { seg: p.seg, x, w: p.w }
}

/// The `present` bubble keys ("main", "start", "tray", "w:<id>" / "g:<group>") in the user's
/// `bubbleOrder`, as indices into `present`; new ones: Start on the left, each new widget card
/// right after the bar, the rest at the end (Settings' DockPreview orders them the same way).
pub fn bubble_order(saved: &[String], present: &[&str]) -> Vec<usize> {
    let mut out: Vec<usize> = Vec::new();
    for k in saved {
        if let Some(i) = present.iter().position(|p| p == k)
            && !out.contains(&i)
        {
            out.push(i);
        }
    }
    for (i, k) in present.iter().enumerate() {
        if out.contains(&i) {
            continue;
        }
        if *k == "start" {
            out.insert(0, i);
        } else if k.starts_with("w:") || k.starts_with("g:") {
            out.insert(out.iter().position(|&j| present[j] == "main").map_or(out.len(), |m| m + 1), i);
        } else {
            out.push(i);
        }
    }
    out
}

/// `s` as the bar shows it. In the Islands design (`Settings::islands`) each widget kept inside the
/// bar is a bubble of its own, next to where it is kept: before Start, after the apps, after the
/// tray. Only the picture: what's saved stays as it is, for when another design is picked.
pub fn laid_out(s: &Settings) -> Cow<'_, Settings> {
    if !s.islands() {
        return Cow::Borrowed(s);
    }
    let mut out = s.clone();
    let key = |w: &WidgetInstance| format!("w:{}", w.id);
    let inside = |p: Place| s.widgets.iter().filter(move |w| w.place == p);
    // Its bubbles as they'd go, those of widgets already moved in this design among them.
    let mut keys: Vec<String> = ["main", "start", "tray"].map(String::from).to_vec();
    for k in s.widgets.iter().filter(|w| w.place == Place::Bubble || s.bubble_order.contains(&key(w))).map(card_key) {
        if !keys.contains(&k) {
            keys.push(k);
        }
    }
    let names: Vec<&str> = keys.iter().map(String::as_str).collect();
    let mut order: Vec<String> = bubble_order(&s.bubble_order, &names).into_iter().map(|i| keys[i].clone()).collect();
    for (p, by, after) in [(Place::BeforeStart, "start", 0), (Place::Dock, "main", 1), (Place::Tray, "tray", 1)] {
        let at = order.iter().position(|k| k == by).map_or(order.len(), |i| i + after);
        let new: Vec<String> = inside(p).map(key).filter(|k| !order.contains(k)).collect();
        order.splice(at..at, new);
    }
    out.bubble_order = order;
    for w in out.widgets.iter_mut().filter(|w| w.place != Place::Bubble) {
        (w.place, w.group) = (Place::Bubble, None);
    }
    Cow::Owned(out)
}

/// Before a widget joins or leaves a group: the order the bar shows is the one saved, so every
/// bubble keeps its spot ([`laid_out`] may have put some there).
pub fn keep_order(s: &mut Settings) {
    if s.islands() {
        s.bubble_order = laid_out(s).into_owned().bubble_order;
    }
}

/// x and width of each bubble (`items`: segment and its pill width, `Main` among them).
/// Pill: all together, centred. Full: edge to edge, the main bar takes what the others leave.
/// Spread: side bubbles at the screen edges (those before the main bar at the left one), the main
/// bar at the exact centre unless a neighbour is in the way (then right next to it); `side` -1 / 1
/// (`align` "left" / "right"): right after the bubbles at the left edge / before those at the
/// right one, the free space on its other side.
pub fn place(win_w: f32, shape: Shape, side: i32, items: &[(Seg, f32)]) -> Vec<Placed> {
    let mut w: Vec<f32> = items.iter().map(|i| i.1).collect();
    let mi = items.iter().position(|i| i.0 == Seg::Main).unwrap_or(0);
    let gaps = BUBBLE_GAP * items.len().saturating_sub(1) as f32;
    let mut x = vec![0.0; items.len()];
    match shape {
        Shape::Pill | Shape::Full => {
            if shape == Shape::Full {
                w[mi] = (win_w - 2.0 * EDGE_GAP - gaps - (w.iter().sum::<f32>() - w[mi])).max(w[mi]);
            }
            let mut at = if shape == Shape::Full { EDGE_GAP } else { (win_w - w.iter().sum::<f32>() - gaps) / 2.0 };
            for (x, w) in x.iter_mut().zip(&w) {
                *x = at;
                at += w + BUBBLE_GAP;
            }
        }
        Shape::Spread => {
            let mut at = EDGE_GAP;
            for i in 0..mi {
                x[i] = at;
                at += w[i] + BUBBLE_GAP;
            }
            let lo = at;
            let mut at = win_w - EDGE_GAP;
            for i in (mi + 1..w.len()).rev() {
                at -= w[i];
                x[i] = at;
                at -= BUBBLE_GAP;
            }
            let hi = (at - w[mi]).max(lo);
            x[mi] = match side {
                s if s < 0 => lo,
                s if s > 0 => hi,
                _ => ((win_w - w[mi]) / 2.0).max(lo).min(hi),
            };
        }
    }
    items.iter().zip(x).zip(w).map(|((i, x), w)| Placed { seg: i.0, x, w }).collect()
}

/// The bubbles of a bar longer than its screen: together, the main one as near the middle as leaves
/// no gap at either end. And how far they can go each way from there, for what's cut off to be seen.
pub(super) fn long(win_w: f32, items: &[(Seg, f32)]) -> (Vec<Placed>, (f32, f32)) {
    let mut v = place(win_w, Shape::Pill, 0, items);
    let ends = |v: &[Placed]| (v[0].x - EDGE_GAP, v[v.len() - 1].x + v[v.len() - 1].w - win_w + EDGE_GAP);
    let (l, r) = ends(&v);
    let m = v.iter().find(|p| p.seg == Seg::Main).map_or(0.0, |p| p.x + p.w / 2.0 - win_w / 2.0);
    let by = m.clamp(l.min(0.0), r.max(0.0));
    v.iter_mut().for_each(|p| p.x -= by);
    let (l, r) = ends(&v);
    (v, (l.min(0.0), r.max(0.0)))
}

/// Bubbles nearer than this are together: whole pixels leave them up to one more than [`BUBBLE_GAP`].
const TOGETHER: f32 = BUBBLE_GAP + 2.0;

/// How far each of `bubbles` (at rest, left to right) moves for bubble `i` to be `l`..`r` wide:
/// outwards, and only what keeps [`BUBBLE_GAP`] between them, so the free room goes first. The
/// ones the screen has no room for run off it. Inwards (its panel is narrower), the ones together
/// with it.
pub(super) fn part(bubbles: &[Placed], i: usize, l: f32, r: f32) -> Vec<f32> {
    let mut out = vec![0.0; bubbles.len()];
    let me = bubbles[i];
    let (mut end, mut near) = (l, l > me.x);
    for j in (0..i).rev() {
        let p = bubbles[j];
        near &= bubbles[j + 1].x - p.x - p.w < TOGETHER;
        out[j] = if near { l - me.x } else { (end - BUBBLE_GAP - p.w - p.x).min(0.0) };
        end = p.x + out[j];
    }
    let (mut end, mut near) = (r, r < me.x + me.w);
    for j in i + 1..bubbles.len() {
        let p = bubbles[j];
        near &= p.x - bubbles[j - 1].x - bubbles[j - 1].w < TOGETHER;
        out[j] = if near { r - me.x - me.w } else { (end + BUBBLE_GAP - p.x).max(0.0) };
        end = p.x + out[j] + p.w;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_others_make_room() {
        let b = |x: f32, w: f32| Placed { seg: Seg::Main, x, w };
        // Centred, together: each side moves as a whole, the grown one stays.
        let row = [b(300.0, 60.0), b(368.0, 200.0), b(576.0, 100.0), b(684.0, 100.0)];
        assert_eq!(part(&row, 2, 476.0, 776.0), [-100.0, -100.0, 0.0, 100.0]);
        // A panel narrower than it: they close in.
        assert_eq!(part(&row, 1, 400.0, 500.0), [32.0, 0.0, -68.0, -68.0]);
        // Rounding left a pixel more between two: they still go together.
        let odd = [b(299.0, 60.0), b(368.0, 200.0), b(576.0, 100.0)];
        assert_eq!(part(&odd, 2, 600.0, 676.0), [24.0, 24.0, 0.0]);
        // At rest (its own width): nothing moves.
        assert_eq!(part(&row, 2, 576.0, 676.0), [0.0; 4]);
        // Spread out: the free room goes first, the far ones stay.
        let row = [b(10.0, 60.0), b(400.0, 200.0), b(700.0, 100.0), b(890.0, 100.0)];
        assert_eq!(part(&row, 1, 350.0, 720.0), [0.0, 0.0, 28.0, 0.0]);
        assert_eq!(part(&row, 1, 420.0, 580.0), [0.0; 4]);
        // Against an edge: the panel is moved in, the push goes to the other side, as far as it reaches.
        assert_eq!(part(&row, 3, 692.0, 992.0), [0.0, -24.0, -116.0, 0.0]);
        // Wider than what's free: the ones at the ends run off the screen.
        let far = part(&row, 1, 50.0, 950.0);
        assert!(10.0 + far[0] + 60.0 <= 50.0 - 8.0 && 700.0 + far[2] == 958.0 && 890.0 + far[3] == 1066.0);
    }

    #[test]
    fn a_bar_longer_than_its_screen_goes_from_end_to_end() {
        let items = [(Seg::Card(0), 300.0), (Seg::Main, 400.0), (Seg::Card(1), 500.0), (Seg::Card(2), 200.0)];
        let (v, (l, r)) = long(1000.0, &items);
        // The apps in the middle; all the way left the first starts at its gap, right the last ends at it.
        assert_eq!(v[1].x, 300.0);
        assert_eq!((v[0].x - l, v[3].x + v[3].w - r), (EDGE_GAP, 1000.0 - EDGE_GAP));
        assert!(l < 0.0 && r > 0.0 && v.windows(2).all(|p| p[1].x - p[0].x - p[0].w == BUBBLE_GAP));
        // The apps first: they can't be in the middle without a gap before them.
        let (v, (l, r)) = long(1000.0, &[(Seg::Main, 400.0), (Seg::Card(0), 900.0)]);
        assert_eq!((v[0].x, l), (EDGE_GAP, 0.0));
        assert!(r > 0.0);
    }

    #[test]
    fn the_islands_design_takes_every_widget_out() {
        let s = |places: &[(&str, Place, Option<&str>)], order: &[&str], on: bool| Settings {
            widgets: places
                .iter()
                .map(|(id, place, g)| WidgetInstance { id: id.to_string(), kind: "clock".into(), place: *place, group: g.map(String::from), opts: Default::default() })
                .collect(),
            bubble_order: order.iter().map(|k| k.to_string()).collect(),
            expand_widgets: on,
            ..Default::default()
        };
        let all = [
            ("a", Place::BeforeStart, None),
            ("b", Place::Dock, None),
            ("c", Place::Dock, Some("old")),
            ("d", Place::Bubble, Some("g")),
            ("e", Place::Bubble, Some("g")),
            ("f", Place::Tray, None),
        ];
        let off = s(&all, &["main", "g:g"], false);
        assert_eq!(*laid_out(&off), off);
        let on = s(&all, &["main", "g:g"], true);
        let l = laid_out(&on);
        assert_eq!(l.bubble_order.join(" "), "w:a start main w:b w:c g:g tray w:f");
        assert!(l.widgets.iter().all(|w| w.place == Place::Bubble));
        assert_eq!(l.widgets.iter().map(card_key).collect::<Vec<_>>().join(" "), "w:a w:b w:c g:g g:g w:f");
        // One moved in this design stays where it was left; the rest go where they would.
        let l = s(&all, &["w:f", "start", "main", "g:g", "tray"], true);
        assert_eq!(laid_out(&l).bubble_order.join(" "), "w:f w:a start main w:b w:c g:g tray");
    }

    #[test]
    fn bubbles_place_and_order() {
        let at = |p: &[Placed], s| p.iter().find(|p| p.seg == s).map(|p| (p.x, p.w)).unwrap();
        let items = [(Seg::Start, 60.0), (Seg::Main, 300.0), (Seg::Tray, 100.0)];
        // Pill: together, centred.
        let p = place(1000.0, Shape::Pill, 0, &items);
        assert_eq!(at(&p, Seg::Start).0, (1000.0 - 460.0 - 16.0) / 2.0);
        assert_eq!(at(&p, Seg::Tray).0 + 100.0, 1000.0 - at(&p, Seg::Start).0);
        // The pill ignores `side`.
        assert_eq!(place(1000.0, Shape::Pill, -1, &items), p);
        // Full: edge to edge, the main bar takes the rest.
        let p = place(1000.0, Shape::Full, 0, &items);
        assert_eq!((at(&p, Seg::Main).1, at(&p, Seg::Tray).0 + 100.0), (980.0 - 160.0 - 16.0, 990.0));
        // Spread: sides at the edges, main at the exact centre while it fits...
        let p = place(1000.0, Shape::Spread, 0, &items);
        assert_eq!((at(&p, Seg::Start).0, at(&p, Seg::Main).0, at(&p, Seg::Tray).0), (10.0, 350.0, 890.0));
        // ...and next to the neighbour when it doesn't.
        let p = place(1000.0, Shape::Spread, 0, &[(Seg::Start, 400.0), (Seg::Main, 300.0)]);
        assert_eq!(at(&p, Seg::Main).0, 10.0 + 400.0 + BUBBLE_GAP);
        // Main at an edge (`align`): next to the bubbles there, the others stay where they were.
        let p = place(1000.0, Shape::Spread, -1, &items);
        assert_eq!((at(&p, Seg::Start).0, at(&p, Seg::Main).0, at(&p, Seg::Tray).0), (10.0, 10.0 + 60.0 + BUBBLE_GAP, 890.0));
        let p = place(1000.0, Shape::Spread, 1, &items);
        assert_eq!((at(&p, Seg::Start).0, at(&p, Seg::Main).0, at(&p, Seg::Tray).0), (10.0, 890.0 - BUBBLE_GAP - 300.0, 890.0));
        // Alone at its edge.
        let p = place(1000.0, Shape::Spread, -1, &[(Seg::Main, 300.0), (Seg::Tray, 100.0)]);
        assert_eq!(at(&p, Seg::Main).0, 10.0);
        // Order: saved first, new Start on the left, each new widget card right after the bar.
        let saved: Vec<String> = ["tray", "main", "w:clock", "gone", "g:a"].map(String::from).into();
        let order = |saved: &[String], present: &[&'static str]| bubble_order(saved, present).into_iter().map(|i| present[i]).collect::<Vec<_>>();
        assert_eq!(order(&saved, &["main", "start", "tray", "w:clock", "g:a"]), ["start", "tray", "main", "w:clock", "g:a"]);
        assert_eq!(order(&[], &["main", "tray", "w:x"]), ["main", "w:x", "tray"]);
        // Two new cards: each one goes right after main (so the later one comes first).
        assert_eq!(order(&saved, &["main", "tray", "w:clock", "w:new1", "g:new2"]), ["tray", "main", "g:new2", "w:new1", "w:clock"]);
    }
}
