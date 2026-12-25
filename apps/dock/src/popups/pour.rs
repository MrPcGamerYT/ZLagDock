//! A panel pouring out of its island (the Islands design) while the bar stays: Start's
//! (start/pour.rs), the notifications' (notify.rs), Alt+Tab's (switcher.rs), the tray icons'
//! (widgets/mod.rs) and the hidden icons' (tray/panel.rs). As a widget's bubble grows into its panel
//! (widgets/grow.rs, the same springs), but the panel rises from the island and stays joined to it,
//! one shape with a neck into the bar, over the others, which keep their places. The window sits
//! under the bar's, whose island only gives up its glass (`Dock::pour`): its icons are drawn over
//! the neck. platform/cast.rs draws the shape, with what Slint drew of the panel on it.
use crate::bar::dock::Dock;
use crate::bar::layout::Seg;
use crate::platform::Cast;
use crate::popups::menu;
use crate::ui::PourShape;
use crate::widgets::grow::{Grown, Origin, RIM};
use zlagdock_core::settings::Position;
use std::time::Instant;
use windows::Win32::Foundation::{HWND, POINT, RECT, SIZE};

/// Between the panel and the bar, as between two bubbles; what's kept to the monitor's edges.
const GAP: f32 = 8.0;
const EDGE: f32 = 8.0;
/// The panel's corners, and those where it meets the neck.
const CORNER: f32 = 20.0;
const JOIN: f32 = 12.0;
/// Around it all in the window, for the springs to go past: each side (the island may grow too), and
/// away from the bar.
const SLACK: (f32, f32) = (40.0, 36.0);

/// Who pours panels out of the islands, whatever else they do: app.rs takes each one's a frame further.
pub(crate) trait Pours {
    /// The panel that's open and the one going back, once drawn: `f(its island, it, its window's corner, scale)`.
    fn each(&mut self, f: &mut dyn FnMut(Seg, &mut Pour, POINT, f32));

    /// A frame further (the docks' step comes next, with [`Pours::poured`]).
    fn pour_step(&mut self, now: Instant) {
        self.each(&mut |_, p, _, _| {
            // After a still moment, one refresh of a fast display: not the whole wait.
            p.dt = p.last.replace(now).map(|t| (now - t).as_secs_f32()).filter(|&t| t < 0.1).unwrap_or(0.005);
            p.g.step(now);
        });
    }

    /// Something is on its way out, or back.
    fn pouring(&mut self) -> bool {
        let mut on = false;
        self.each(&mut |_, p, _, _| on |= p.g.moving());
        on
    }

    /// How far out of which of dock `dock`'s islands.
    fn poured(&mut self, dock: HWND, out: &mut Vec<(Seg, f32)>) {
        self.each(&mut |s, p, _, _| {
            if p.dock == dock {
                out.push((s, p.g.t().max(0.0)));
            }
        });
    }

    /// After dock `d`'s step: where the islands are now.
    fn pour_follow(&mut self, d: &Dock) {
        self.each(&mut |s, p, pos, k| {
            if p.dock == d.hwnd()
                && let Some(i) = d.island(s)
            {
                p.follow(i.rect, pos, k);
            }
        });
    }
}

/// A rectangle in floats: left, top, right, bottom.
type Rect4 = [f32; 4];
/// A rounded corner of an outline, a Bézier curve; straight on to the next one's.
type Corner = [(f32, f32); 4];

pub(crate) struct Pour {
    pub(crate) dock: HWND,
    /// The bar is at the bottom.
    pub(crate) up: bool,
    pub(crate) g: Grown,
    bg: slint::Color,
    /// In the window (logical px): the panel at its tallest, and the island as the bar draws it now.
    pub(crate) panel: Rect4,
    pub(crate) neck: Rect4,
    round: f32,
    /// How tall the content is drawn: it glides to what it's to be.
    high: f32,
    /// The last frame, and how long after the one before (s).
    last: Option<Instant>,
    pub(crate) dt: f32,
    /// Between these along the window: the monitor's edges.
    ends: (f32, f32),
}

/// Where a panel `w` wide that would start at `x` does, joined to the island (from `bl` to `br`) and
/// from `lo` on, up to `hi`, with corners of `c` (all in the same unit).
fn joined(x: f32, w: f32, (bl, br): (f32, f32), (lo, hi): (f32, f32), c: f32) -> f32 {
    let hi = hi - w;
    // The island's whole top (or the panel's whole bottom) between their corners.
    let (one, other) = (br + c - w, bl - c);
    let (one, other) = if one <= other { (one, other) } else { (bl + c, br - c - w) };
    let x = if one <= other { x.clamp(one, other) } else { (bl + br - w) / 2.0 }.clamp(lo.min(hi), hi);
    // Almost at one of its ends (both near the screen's edge): right there, not a step beside it.
    if (x + w - br).abs() < c { br - w } else if (x - bl).abs() < c { bl } else { x }
}

/// The widest and the tallest content (logical px) that can come out of island `o`. None: nothing
/// pours out of it (a vertical bar, the flat look, Windows' animations off).
pub(crate) fn room(o: &Origin, at: &menu::At) -> Option<(f32, f32)> {
    if at.edge.vertical() || !(cfg!(test) || crate::bar::arrange::animations()) {
        return None;
    }
    let (k, m, b) = (at.scale, at.mon, o.rect);
    let high = if at.edge == Position::Bottom { b.top - m.top } else { m.bottom - b.bottom } as f32 / k - GAP - EDGE - 2.0 * RIM;
    Some(((m.right - m.left) as f32 / k - 2.0 * (EDGE + RIM), high))
}

impl Pour {
    /// Out of island `o`, with content `w` x `h` at its tallest (within [`room`]): its window (screen
    /// px) too. Where along the bar, as far as it stays joined: `place` ("left" | "center" | "right" of
    /// the screen), else centred on `over` (screen x).
    pub(crate) fn new(o: &Origin, at: &menu::At, (w, h): (f32, f32), place: &str, over: i32) -> (POINT, SIZE, Pour) {
        let (k, m, b, up) = (at.scale, at.mon, o.rect, at.edge == Position::Bottom);
        let px = |v: f32| (v * k).round() as i32;
        let (w, tall) = (px(w + 2.0 * RIM), px(h + 2.0 * RIM));
        let (lo, hi) = (m.left + px(EDGE), m.right - px(EDGE) - w);
        let x = match place {
            "left" => lo,
            "center" => (m.left + m.right - w) / 2,
            "right" => hi,
            _ => over - w / 2,
        };
        let x = joined(x as f32, w as f32, (b.left as f32, b.right as f32), (lo as f32, (hi + w) as f32), px(CORNER) as f32).round() as i32;
        let (top, bottom) = if up { (b.top - px(GAP) - tall, b.top - px(GAP)) } else { (b.bottom + px(GAP), b.bottom + px(GAP) + tall) };
        let pos = POINT { x: x.min(b.left) - px(SLACK.0), y: if up { top - px(SLACK.1) } else { b.top } };
        let size = SIZE { cx: (x + w).max(b.right) + px(SLACK.0) - pos.x, cy: if up { b.bottom } else { bottom + px(SLACK.1) } - pos.y };
        let r = |r: RECT| [r.left - pos.x, r.top - pos.y, r.right - pos.x, r.bottom - pos.y].map(|v| v as f32 / k);
        let p = Pour { dock: o.dock, up, g: Grown::new(0, o, at.hz).heavy(), bg: o.bg, panel: r(RECT { left: x, top, right: x + w, bottom }), neck: r(b), round: o.radius, high: h, last: None, dt: 0.0, ends: ((lo - pos.x) as f32 / k, (hi + w - pos.x) as f32 / k) };
        (pos, size, p)
    }

    /// Content `w` x `h` centred on `over` (screen x) as far as it stays joined; from `old`, whose content
    /// or place changed, it carries on. None: it doesn't fit ([`room`]).
    pub(crate) fn fit(old: Option<Pour>, o: &Origin, at: &menu::At, (w, h): (f32, f32), over: i32) -> Option<(POINT, SIZE, Pour)> {
        let room = room(o, at).filter(|r| w <= r.0 && h <= r.1)?;
        // Its window as tall as it has been: shorter content is glided to.
        let tall = old.as_ref().map_or(h, |p| h.max(p.panel[3] - p.panel[1] - 2.0 * RIM)).min(room.1);
        let (pos, size, mut p) = Pour::new(o, at, (w, tall), "", over);
        p.high = h;
        if let Some(b) = old {
            (p.g, p.high, p.last) = (b.g, b.high, b.last);
        }
        Some((pos, size, p))
    }

    /// Where content `h` tall starts in the window (logical px).
    pub(crate) fn top(&self, h: f32) -> f32 {
        if self.up { self.panel[3] - RIM - h } else { self.panel[1] + RIM }
    }

    /// The panel on screen, its window at `pos`, with content `h` tall.
    pub(crate) fn rect(&self, pos: POINT, h: f32, k: f32) -> RECT {
        let px = |v: f32| (v * k).round() as i32;
        let t = self.top(h);
        RECT { left: pos.x + px(self.panel[0]), top: pos.y + px(t - RIM), right: pos.x + px(self.panel[2]), bottom: pos.y + px(t + h + RIM) }
    }

    /// The island as the bar draws it now (screen px): the neck goes with it.
    pub(crate) fn follow(&mut self, r: RECT, pos: POINT, k: f32) {
        (self.neck[0], self.neck[2]) = ((r.left - pos.x) as f32 / k, (r.right - pos.x) as f32 / k);
    }

    /// Where content `w` wide (up to what it was made for) starts, centred on `mid` as far as it stays
    /// joined (logical px in the window).
    pub(crate) fn along(&self, w: f32, mid: f32) -> f32 {
        let w = w + 2.0 * RIM;
        joined(mid - w / 2.0, w, (self.neck[0], self.neck[2]), self.ends, CORNER) + RIM
    }

    /// It's still moving for content `h` tall.
    pub(crate) fn moving(&self, h: f32) -> bool {
        self.g.moving() || self.high != h
    }

    /// Nothing of it yet, before its first [`Pour::cast`].
    pub(crate) fn closed(&self) -> Cast {
        Cast { line: Vec::new(), bg: self.bg, cut: RECT::default(), reveal: 0.0, rise: 0.0, blur: 0.0 }
    }

    /// The panel as far as it is, for content `h` tall, `dt` s after the last.
    pub(crate) fn cast(&mut self, h: f32, dt: f32, k: f32) -> Cast {
        let (s, line, blur) = self.now(h, dt, k);
        let px = |v: f32| (v * k).round() as i32;
        Cast {
            line: line.iter().flat_map(|c| (0..=10).map(|i| bend(c, i as f32 / 10.0))).map(|(x, y)| (x * k, y * k)).collect(),
            bg: s.bg,
            cut: RECT { left: px(s.x), top: px(s.y), right: px(s.x + s.w), bottom: px(s.y + s.h) },
            reveal: s.reveal,
            rise: s.rise * k,
            blur,
        }
    }

    /// The same for Settings' picture, which Slint draws.
    pub(crate) fn shape(&mut self, h: f32, dt: f32, k: f32) -> PourShape {
        let (s, line, _) = self.now(h, dt, k);
        PourShape { path: svg(&line).into(), ..s }
    }

    /// Its box and what shows in it, its outline (logical px), how blurred that is (px).
    fn now(&mut self, h: f32, dt: f32, k: f32) -> (PourShape, Vec<Corner>, f32) {
        self.high += (h - self.high) * (1.0 - (-dt / 0.045).exp());
        if (self.high - h).abs() < 0.5 {
            self.high = h;
        }
        let tall = self.g.tall();
        let less = h - self.high; // the content is drawn this much lower than it's laid out
        let ([l, t, r, b], line) = drawn(self.neck, self.panel, self.up, self.round, self.high + 2.0 * RIM, (self.g.t(), tall));
        let [nl, nt, nr, nb] = self.neck;
        // Down to the island where the panel is the narrower one.
        let inside = l >= nl && r <= nr;
        let (ct, cb) = if self.up { (t, if inside { nt } else { b }) } else { (if inside { nb } else { t }, b) };
        let (reveal, rise, blur) = crate::widgets::grow::look(tall, k);
        let s = PourShape {
            on: true,
            bg: self.bg,
            path: Default::default(),
            x: l,
            y: ct,
            w: r - l,
            h: cb - ct,
            r: CORNER.min((r - l).min(cb - ct) / 2.0).max(0.0),
            reveal,
            rise: if self.up { rise + less } else { -rise },
        };
        (s, line, blur)
    }
}

/// The outline of a panel all the way out of island `neck` (boxes in logical px): Settings' preview.
pub(crate) fn still(neck: Rect4, panel: Rect4, up: bool, round: f32) -> String {
    svg(&drawn(neck, panel, up, round, panel[3] - panel[1], (1.0, 1.0)).1)
}

/// The outline as SVG path commands.
fn svg(line: &[Corner]) -> String {
    let one = |(i, [a, b, c, d]): (usize, &Corner)| format!("{}{:.2} {:.2}C{:.2} {:.2} {:.2} {:.2} {:.2} {:.2}", if i == 0 { 'M' } else { 'L' }, a.0, a.1, b.0, b.1, c.0, c.1, d.0, d.1);
    line.iter().enumerate().map(one).collect::<String>() + "Z"
}

/// The point `t` of the way round corner `c`.
fn bend(c: &Corner, t: f32) -> (f32, f32) {
    let u = 1.0 - t;
    let m = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
    c.iter().zip(m).fold((0.0, 0.0), |s, (p, m)| (s.0 + p.0 * m, s.1 + p.1 * m))
}

/// The panel's box and the whole shape's outline, for a panel `high` tall that's (`wide`, `tall`) of its
/// way out (0 the island, 1 there). At 0 the outline is the island's own, corners too.
fn drawn(neck: Rect4, panel: Rect4, up: bool, round: f32, high: f32, (wide, tall): (f32, f32)) -> (Rect4, Vec<Corner>) {
    // As if the bar were below; else upside down.
    let flip = |r: Rect4| if up { r } else { [r[0], -r[3], r[2], -r[1]] };
    let ([nl, nt, nr, nb], [pl, _, pr, pb]) = (flip(neck), flip(panel));
    let mix = |a: f32, b: f32, t: f32| a + (b - a) * t.max(0.0);
    let round = round.min((nb - nt) / 2.0).max(0.0);
    // No wider than its height goes with: gone down first, a thin line was left across the others.
    let wide = wide.min(3.0 * tall.max(0.0));
    // A narrower panel rises between the island's corners.
    let l = mix(if pl > nl { (nl + round).min(pl) } else { nl }, pl, wide);
    let r = mix(if pr < nr { (nr - round).max(pr) } else { nr }, pr, wide);
    // Its bottom comes out of the island's side as it goes over the others, where the gap opens.
    let out = ((nl - l).max(r - nr).max(0.0) / GAP).min(1.0);
    let b = mix(nt, pb, wide.min(1.0)) + (nb - round - nt) * (1.0 - out);
    let t = mix(nt, pb - high, tall).min(b);
    let corner = round + (CORNER - round) * tall.clamp(0.0, 1.0);
    (flip([l, t, r, b]), outline([l, t, r, b], [nl, nt, nr, nb], round, corner, if up { 1.0 } else { -1.0 }))
}

/// The panel and the island under it as one shape (logical px; `way` -1: upside down), rounded where they meet: around the panel, then down into the island.
fn outline([l, t, r, b]: Rect4, [nl, nt, nr, nb]: Rect4, round: f32, corner: f32, way: f32) -> Vec<Corner> {
    type Point = (f32, f32, f32);
    // The panel wider than the island on that side: its own corner, then into the neck. Narrower: onto
    // the island, then its corner. As wide: straight down.
    let side = |edge: f32, neck: f32, past: bool| -> Vec<Point> {
        if (edge - neck).abs() < 0.05 {
            vec![]
        } else if past {
            vec![(edge, b, CORNER), (neck, b, JOIN)]
        } else {
            vec![(edge, nt, JOIN), (neck, nt, round)]
        }
    };
    let mut v = vec![(l, t, corner), (r, t, corner)];
    v.extend(side(r, nr, r > nr));
    v.extend([(nr, nb, round), (nl, nb, round)]);
    v.extend(side(l, nl, l < nl).into_iter().rev());
    let n = v.len();
    let len = |i: usize| {
        let (a, b) = (v[i % n], v[(i + 1) % n]);
        (a.0 - b.0).abs() + (a.1 - b.1).abs()
    };
    // Each corner as round as it's to be; two that don't fit on the side between them share it.
    let want: Vec<f32> = (0..n).map(|i| v[i].2.min(len(i)).min(len(i + n - 1))).collect();
    let share = |i: usize, j: usize, side: f32| if want[i] + want[j] > side { side / (want[i] + want[j]) } else { 1.0 };
    let corner = |i: usize| {
        let (before, after) = ((i + n - 1) % n, (i + 1) % n);
        let (p, c, q) = (v[before], v[i], v[after]);
        let rad = want[i] * share(before, i, len(before)).min(share(i, after, len(i)));
        // `by` from the corner towards `a`.
        let on = |a: Point, by: f32| (c.0 + (a.0 - c.0).signum() * by.min((a.0 - c.0).abs()), way * (c.1 + (a.1 - c.1).signum() * by.min((a.1 - c.1).abs())));
        [on(p, rad), on(p, rad * 0.448), on(q, rad * 0.448), on(q, rad)]
    };
    (0..n).map(corner).collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// `layer` as `<name>.png` in the folder `ZLAGDOCK_SHOTS`: on an invented wallpaper of `w` x `h`, with
    /// the bar where it would be, or island `island` with one at each side.
    pub(crate) fn picture(name: &str, (w, h): (i32, i32), bar: RECT, island: Option<RECT>, layer: &crate::platform::Layered) {
        let out = std::path::PathBuf::from(std::env::var_os("ZLAGDOCK_SHOTS").expect("ZLAGDOCK_SHOTS: where the pictures go"));
        let mut px = Vec::with_capacity((w * h * 3) as usize);
        let (drawn, at, size) = (layer.pixels(), layer.pos, layer.size);
        for y in 0..h {
            for x in 0..w {
                let (u, v) = (x as f32 / w as f32, y as f32 / h as f32);
                let mut c = [40.0 + 70.0 * u, 70.0 + 60.0 * v, 130.0 + 50.0 * (1.0 - u)];
                let on = |r: &RECT| x >= r.left && x < r.right && y >= r.top && y < r.bottom;
                let beside = |i: RECT| on(&RECT { left: i.left - 308, right: i.left - 8, ..i }) || on(&RECT { left: i.right + 8, right: i.right + 308, ..i });
                if island.map_or(on(&bar), beside) {
                    c = [24.0, 25.0, 30.0];
                }
                if x >= at.x && x < at.x + size.cx && y >= at.y && y < at.y + size.cy {
                    let p = drawn[((y - at.y) * size.cx + x - at.x) as usize];
                    let a = p[3] as f32 / 255.0;
                    c = std::array::from_fn(|i| p[i] as f32 + c[i] * (1.0 - a));
                }
                // Its icons, over the neck.
                if island.is_some_and(|i| on(&RECT { left: i.left + 14, right: i.right - 14, top: i.top + 9, bottom: i.bottom - 9 }) && (x - i.left - 14) % 34 < 18) {
                    c = [90.0, 190.0, 200.0];
                }
                px.extend(c.map(|c| c.round() as u8));
            }
        }
        let f = std::fs::File::create(out.join(format!("{name}.png"))).unwrap();
        let mut e = png::Encoder::new(std::io::BufWriter::new(f), w as u32, h as u32);
        e.set_color(png::ColorType::Rgb);
        e.write_header().unwrap().write_image_data(&px).unwrap();
    }

    /// The outline as Slint takes it.
    fn drawn(neck: Rect4, panel: Rect4, up: bool, round: f32, high: f32, out: (f32, f32)) -> (Rect4, String) {
        let (r, line) = super::drawn(neck, panel, up, round, high, out);
        (r, svg(&line))
    }

    /// Every corner's place and every end of the path, as numbers.
    fn nums(s: &str) -> Vec<f32> {
        s.split(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-')).filter(|t| !t.is_empty()).map(|t| t.parse().unwrap()).collect()
    }

    #[test]
    fn one_shape_from_the_island_to_the_panel() {
        let ends = |s: &str| {
            let (x, y): (Vec<f32>, Vec<f32>) = nums(s).chunks(2).map(|c| (c[0], c[1])).unzip();
            let f = |v: &[f32]| (v.iter().copied().fold(f32::MAX, f32::min), v.iter().copied().fold(f32::MIN, f32::max));
            (f(&x), f(&y))
        };
        // Is (x, y) in the shape? Its curves as their end points: enough to tell a corner cut round.
        let has = |s: &str, x: f32, y: f32| {
            let p: Vec<(f32, f32)> = nums(s).chunks(2).map(|c| (c[0], c[1])).collect();
            (0..p.len()).filter(|&i| {
                let ((ax, ay), (bx, by)) = (p[i], p[(i + 1) % p.len()]);
                (ay > y) != (by > y) && x < ax + (y - ay) * (bx - ax) / (by - ay)
            }).count() % 2 == 1
        };
        let neck = [100.0, 500.0, 200.0, 540.0];
        // Wider than the island, at its right end, and inside a wide one.
        for (neck, panel) in [(neck, [10.0, 40.0, 400.0, 492.0]), (neck, [-160.0, 40.0, 200.0, 492.0]), ([0.0, 500.0, 800.0, 540.0], [200.0, 40.0, 560.0, 492.0])] {
            let [l, t, r, b] = neck;
            let closed = drawn(neck, panel, true, 20.0, 452.0, (0.0, 0.0)).1;
            assert_eq!(ends(&closed), ((l, r), (t, b)), "{closed}");
            // On its way in, the last of it: no square corner past the island's round ones.
            for step in 0..=20 {
                let at = step as f32 * 0.002;
                let s = drawn(neck, panel, true, 20.0, 452.0, (at, at)).1;
                let ((x0, x1), (y0, _)) = ends(&s);
                for x in [x0 + 1.5, x1 - 1.5] {
                    assert!(!has(&s, x, y0 + 1.5) && !has(&s, x, b - 1.5), "{at}: {s}");
                }
                assert!(has(&s, (l + r) / 2.0, t + 5.0));
            }
            // Down before it's in: no line left across the others.
            assert_eq!(ends(&drawn(neck, panel, true, 20.0, 452.0, (0.3, 0.0)).1), ((l, r), (t, b)));
        }
        // Open: from the panel's corners to the island's bottom; upside down the same.
        let s = drawn(neck, [10.0, 40.0, 400.0, 492.0], true, 20.0, 452.0, (1.0, 1.0)).1;
        assert_eq!(ends(&s), ((10.0, 400.0), (40.0, 540.0)));
        let s = drawn([100.0, 0.0, 200.0, 40.0], [10.0, 48.0, 400.0, 500.0], false, 20.0, 452.0, (1.0, 1.0)).1;
        assert_eq!(ends(&s), ((10.0, 400.0), (0.0, 500.0)));
    }
}
