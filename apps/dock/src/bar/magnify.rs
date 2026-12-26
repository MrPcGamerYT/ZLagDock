//! The magnifier. Pure math, no UI: dock.rs feeds it the pointer and the tiles' rest centres
//! every animation frame and lays out what it returns.
//!
//! As docks with a magnifier do it (macOS, Plank): it is on only while the pointer is over the
//! icons themselves (`over_row`), not anywhere on the bar; each icon's size follows the pointer
//! directly, frame by frame; and turning it on or off is an animation in time (`ZOOM_IN`,
//! `ZOOM_OUT`), fastest in its first frame so it answers the pointer at once, never a function of where the pointer happens to be, so it always ends fully in
//! or fully out however fast the pointer moved.

/// Zooming in once the pointer is over the icons, and back out once it leaves them: seconds in
/// which 63 % of what's left is done (it's all there after some six of them).
const ZOOM_IN: f32 = 0.035;
const ZOOM_OUT: f32 = 0.05;

/// The pointer (along, across the bar) is over the icon row: `row` its ends along the bar, `bar`
/// the bar's near and far edge across it (y down; `top`: the bar hugs the low end, so the screen
/// edge is beyond `bar.0`). Everything between the bar and the screen edge counts (the pointer
/// thrown against the edge stays on the icons), nothing on the open side of the bar. While
/// magnified (`on`), the icons as drawn count too: `rise` px past the bar where they grow out of
/// it, `spread` (left, right) past the row's ends where they push out.
pub fn over_row(p: (f32, f32), row: (f32, f32), bar: (f32, f32), top: bool, on: Option<(f32, (f32, f32))>) -> bool {
    let (rise, spread) = on.unwrap_or((0.0, (0.0, 0.0)));
    let along = p.0 >= row.0 - spread.0 && p.0 < row.1 + spread.1;
    along && if top { p.1 < bar.1 + rise } else { p.1 >= bar.0 - rise }
}

/// How far a tile `d` px from the pointer grows, 0..1 of the full magnification (cosine falloff
/// over 2.6 tiles).
fn falloff(d: f32, tile: f32) -> f32 {
    ((std::f32::consts::PI * (d.abs() / (tile * 2.6)).min(1.0)).cos() + 1.0) / 2.0
}

/// How far the row reaches past its rest ends (left, right), at most, wherever the pointer is
/// along it, per unit of magnification (`max_scale` - 1; the growth is proportional to it): the
/// bubble takes that room as soon as the pointer is over it, so it doesn't resize while the
/// pointer moves along the icons. `centers`: rest centres; `tile`: icon + 10.
pub fn reach(centers: &[f32], tile: f32) -> (f32, f32) {
    let (Some(&lo), Some(&hi)) = (centers.first(), centers.last()) else { return (0.0, 0.0) };
    // The pointer every 1/32 of a tile, a tile and a half past either end (the approach zone).
    let (lo, hi) = (lo - tile * 1.5, hi + tile * 1.5);
    let steps = ((hi - lo) / (tile / 32.0)).ceil().max(1.0) as usize;
    let mut best = (0f32, 0f32);
    for k in 0..=steps {
        let x = lo + (hi - lo) * k as f32 / steps as f32;
        // As `step` lays them out: the first tile moves left by what grows before the pointer,
        // the last one right by the rest.
        let (mut before, mut total) = (0f32, 0f32);
        for &c in centers {
            let g = tile * falloff(x - c, tile);
            total += g;
            before += g * ((x - (c - tile / 2.0)) / tile).clamp(0.0, 1.0);
        }
        best = (best.0.max(before), best.1.max(total - before));
    }
    best
}

/// Tile pitch the falloff is measured in (logical px): `tile` = icon + 10.
pub struct Magnifier {
    pub scales: Vec<f32>,
    /// Px each tile slides so the point under the pointer stays put.
    pub offsets: Vec<f32>,
    /// Pointer x while magnifying, kept so the icons zoom out around where it left.
    last_x: Option<f32>,
    /// How far zoomed in, 0..1.
    t: f32,
}

impl Magnifier {
    pub fn new() -> Self {
        Magnifier { scales: Vec::new(), offsets: Vec::new(), last_x: None, t: 0.0 }
    }

    /// Nothing to animate: pointer gone and every tile back at rest.
    #[cfg(test)]
    pub fn idle(&self) -> bool {
        self.last_x.is_none()
    }

    /// How far zoomed in now, 0..1.
    pub fn amount(&self) -> f32 {
        self.t
    }

    /// One frame. `centers`: rest centre of each tile relative to the row's centre; `x`: pointer
    /// in the same coords (None: not over the icons); `tile`: icon + 10; `max_scale` 1 disables it.
    /// Fills `scales`/`offsets`; true while still zooming in or out.
    pub fn step(&mut self, centers: &[f32], x: Option<f32>, tile: f32, max_scale: f32, dt: f32) -> bool {
        let n = centers.len();
        if self.scales.len() != n {
            self.scales = vec![1.0; n];
            self.offsets = vec![0.0; n];
        }
        if x.is_some() {
            self.last_x = x
        }
        let (to, tau) = if x.is_some() { (1.0, ZOOM_IN) } else { (0.0, ZOOM_OUT) };
        let mut t = to + (self.t - to) * (-dt / tau).exp();
        if (to - t).abs() < 0.002 {
            t = to;
        }
        self.t = t;
        let a = self.amount();
        let Some(lx) = self.last_x.filter(|_| t > 0.0) else {
            self.last_x = None;
            self.scales.fill(1.0);
            self.offsets.fill(0.0);
            return false;
        };
        // Straight from the pointer: no lag behind it, however fast it moves.
        for (s, c) in self.scales.iter_mut().zip(centers) {
            *s = 1.0 + (max_scale - 1.0) * a * falloff(lx - c, tile);
        }
        let before: f32 = centers.iter().zip(&self.scales).map(|(c, s)| tile * (s - 1.0) * ((lx - (c - tile / 2.0)) / tile).clamp(0.0, 1.0)).sum();
        let mut left = 0.0;
        for (o, s) in self.offsets.iter_mut().zip(&self.scales) {
            let g = tile * (s - 1.0);
            *o = left + g / 2.0 - before;
            left += g;
        }
        t != to
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_bubble_holds_the_row_wherever_the_pointer_is() {
        let centers: Vec<f32> = (0..7).map(|i| (i as f32 - 3.0) * 54.0).collect();
        let r = reach(&centers, 50.0);
        assert!((r.0 - r.1).abs() < 1e-3 && r.0 > 0.0, "a symmetric row reaches as far both ways: {r:?}");
        // Wherever the pointer settles, the magnified row stays inside rest ± reach.
        for x in [-200.0, -81.0, -3.0, 0.0, 40.0, 150.0, 190.0] {
            let mut m = Magnifier::new();
            for _ in 0..300 {
                m.step(&centers, Some(x), 50.0, 1.6, 1.0 / 60.0);
            }
            let left = centers[0] + m.offsets[0] - 25.0 * m.scales[0];
            let right = centers[6] + m.offsets[6] + 25.0 * m.scales[6];
            assert!(left >= centers[0] - 25.0 - r.0 * 0.6 - 0.5 && right <= centers[6] + 25.0 + r.1 * 0.6 + 0.5, "{x}: {left} {right} {r:?}");
        }
        assert_eq!(reach(&[], 50.0), (0.0, 0.0));
    }

    #[test]
    fn grows_under_pointer_and_settles() {
        let centers = [-54.0, 0.0, 54.0];
        let mut m = Magnifier::new();
        for _ in 0..200 {
            m.step(&centers, Some(0.0), 50.0, 1.6, 1.0 / 60.0);
        }
        assert!((m.scales[1] - 1.6).abs() < 1e-3 && m.scales[0] > 1.0 && m.scales[0] < m.scales[1]);
        assert!(m.offsets[1].abs() < 1e-3, "the icon under the pointer stays put: {:?}", m.offsets);
        let mut frames = 0;
        while m.step(&centers, None, 50.0, 1.6, 1.0 / 60.0) {
            frames += 1;
        }
        assert!(frames < 60 && m.idle() && m.scales.iter().all(|&s| s == 1.0));
    }

    #[test]
    fn a_single_jump_onto_the_icons_still_zooms_all_the_way() {
        // The pointer thrown straight to the screen edge: one sample, never anywhere in between.
        let centers = [-54.0, 0.0, 54.0];
        let mut m = Magnifier::new();
        let mut frames = 0;
        while m.step(&centers, Some(0.0), 50.0, 1.6, 1.0 / 60.0) {
            frames += 1;
        }
        assert!(frames < 20 && (m.scales[1] - 1.6).abs() < 1e-6, "{frames} {:?}", m.scales);
        // Followed without lag: one frame after the pointer moves, the icon under it is the largest.
        m.step(&centers, Some(54.0), 50.0, 1.6, 1.0 / 60.0);
        assert!((m.scales[2] - 1.6).abs() < 1e-6 && m.scales[1] < 1.6);
    }

    #[test]
    fn only_the_icons_turn_it_on() {
        // Bottom bar from y 100 to 150, screen edge at 160; icons from x 200 to 400.
        let (row, bar) = ((200.0, 400.0), (100.0, 150.0));
        let at = |x, y, on| over_row((x, y), row, bar, false, on);
        assert!(at(300.0, 120.0, None) && at(300.0, 159.0, None), "on the bar or past it, against the screen edge");
        assert!(!at(150.0, 120.0, None) && !at(450.0, 120.0, None), "the bar's empty stretch beside the icons");
        assert!(!at(300.0, 95.0, None), "above the bar");
        let on = Some((30.0, (40.0, 40.0)));
        assert!(at(300.0, 75.0, on) && at(430.0, 120.0, on), "magnified: over the icons as they are drawn");
        assert!(!at(300.0, 65.0, on) && !at(450.0, 120.0, on));
        // A top bar mirrors it.
        assert!(over_row((300.0, 0.0), row, (10.0, 60.0), true, None) && !over_row((300.0, 65.0), row, (10.0, 60.0), true, None));
    }
}
