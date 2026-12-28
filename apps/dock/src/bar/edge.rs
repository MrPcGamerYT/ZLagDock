//! The bar out of the way until the pointer gets to its edge of the screen (`autoHide`), as
//! Windows' own taskbar can be. In "auto" mode the bar only comes back when the pointer enters the
//! bar's edge band ("the end"), never from inside the bar area — the same as Windows' own taskbar.
use std::time::{Duration, Instant};

/// How wide a bar edge is "the end": the pointer has to be in this band for the bar to start
/// coming back. 8 px matches the taskbar's own sweet spot.
const EDGE: f32 = 8.0;

/// Off the bar this long, it goes.
const LINGER: Duration = Duration::from_millis(400);
/// On the edge this long, it comes: passing over it isn't asking for it.
const DWELL: Duration = Duration::from_millis(80);
/// The way out or back, seconds.
const GLIDE: f32 = 0.18;

#[derive(Default)]
pub struct Tuck {
    /// Out of the way, or going.
    pub gone: bool,
    /// How far: 0 in its place, 1 out of sight.
    out: f32,
    /// Since when it has a reason to turn.
    since: Option<Instant>,
}

impl Tuck {
    pub const GONE: Tuck = Tuck {
        gone: true,
        out: 1.0,
        since: None,
    };

    /// True if the pointer is on the bar's edge band on this side (the "end" of the screen), like
    /// Windows' own taskbar: only entering that band brings the bar back in "auto" mode. Pointing
    /// inside the bar wider than the band (or on any other edge) never shows it.
    pub fn is_edge_autohide_near(
        &self,
        bar: (f32, f32, f32, f32),
        edge: DockEdge,
        at: (f32, f32),
    ) -> bool {
        let (l, t, w, h) = bar;
        if edge == DockEdge::Top && l <= at.0 && at.0 <= l + w && t <= at.1 && at.1 <= t + EDGE {
            true
        } else if edge == DockEdge::Bottom
            && l <= at.0
            && at.0 <= l + w
            && t + h - EDGE <= at.1
            && at.1 <= t + h
        {
            true
        } else if edge == DockEdge::Left
            && l <= at.0
            && at.0 <= l + EDGE
            && t <= at.1
            && at.1 <= t + h
        {
            true
        } else if edge == DockEdge::Right
            && l + w - EDGE <= at.0
            && at.0 <= l + w
            && t <= at.1
            && at.1 <= t + h
        {
            true
        } else {
            false
        }
    }

    /// One frame. `near`: the pointer is on the bar (at the edge, once it's gone); `busy`: something
    /// of the bar's is open. When to look again (None: with the next event).
    pub fn step(&mut self, near: bool, busy: bool, now: Instant, dt: f32) -> Option<Duration> {
        let mut wait = None;
        if if self.gone { near } else { !near && !busy } {
            let left = (if self.gone { DWELL } else { LINGER })
                .saturating_sub(now - *self.since.get_or_insert(now));
            if left.is_zero() {
                (self.gone, self.since) = (!self.gone, None);
            } else {
                wait = Some(left);
            }
        } else {
            self.since = None;
        }
        self.out = (self.out + (if self.gone { dt } else { -dt }) / GLIDE).clamp(0.0, 1.0);
        wait
    }

    /// How far out it's drawn: it leaves gathering speed and comes back landing softly, the same
    /// curve both ways (so it turns round halfway without a jump).
    pub fn at(&self) -> f32 {
        self.out * self.out
    }

    pub fn moving(&self) -> bool {
        self.out > 0.0 && self.out < 1.0
    }

    /// Something of it is on screen.
    pub fn seen(&self) -> bool {
        self.out < 1.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turns_round_halfway_without_a_jump_and_lands_softly() {
        let mut t = Tuck {
            gone: true,
            out: 0.5,
            since: None,
        };
        let was = t.at();
        t.gone = false;
        assert_eq!(t.at(), was);
        // Coming back, each step is shorter than the one before.
        let mut at = vec![1.0];
        t = Tuck {
            gone: false,
            out: 1.0,
            since: None,
        };
        while t.moving() || t.out == 1.0 {
            t.step(true, false, Instant::now(), GLIDE / 10.0);
            at.push(t.at());
        }
        assert!(
            at.windows(3).all(|w| w[0] - w[1] > w[1] - w[2] - 1e-6),
            "{at:?}"
        );
    }

    #[test]
    fn goes_when_left_and_comes_back_at_the_edge() {
        let (mut t, t0) = (Tuck::default(), Instant::now());
        let at = |ms| t0 + Duration::from_millis(ms);
        // The pointer on it, or something of its open: it stays.
        assert_eq!(t.step(true, false, at(0), 0.1), None);
        assert_eq!(t.step(false, true, at(5000), 0.1), None);
        // Left: after a moment it goes, and coming back in time keeps it.
        assert_eq!(t.step(false, false, at(6000), 0.1), Some(LINGER));
        assert_eq!(t.step(true, false, at(6300), 0.1), None);
        assert_eq!(t.step(false, false, at(6500), 0.1), Some(LINGER));
        assert_eq!(t.step(false, false, at(6900), 0.1), None);
        assert!(t.gone && t.moving());
        t.step(false, false, at(7000), 0.1);
        assert!(!t.seen());
        // Something opened elsewhere doesn't bring it; the edge does, not in passing.
        assert_eq!(t.step(false, true, at(8000), 0.1), None);
        assert_eq!(t.step(true, false, at(9000), 0.1), Some(DWELL));
        assert_eq!(t.step(false, false, at(9050), 0.1), None);
        t.step(true, false, at(9100), 0.1);
        t.step(true, false, at(9180), 0.1);
        t.step(true, false, at(9280), 0.1);
        assert!(!t.gone && t.at() == 0.0);
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DockEdge {
    Top,
    Bottom,
    Left,
    Right,
}
