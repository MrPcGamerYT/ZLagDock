//! Hover panels that grow wide instead of tall, shared by every type's `pop` (ui/widgets/cols.slint
//! draws with it: keep the two in step).
//! - A long list continues in a new column after `per` rows ([`Grid`]; the per-panel option "Filas
//!   por columna"), its columns as wide as one row and [`COL_GAP`] apart.
//! - A panel whose sections, stacked, would be taller than [`MAX_H`] flows them into two columns
//!   ([`flow`]): the first ones on the left, the rest on the right, in their order. A section
//!   narrower than its column stretches to it.
//! - While a popover is open its [`Room`] remembers the columns it reached, so a list that grows and
//!   shrinks (an app starts and stops playing) never makes the open panel jump narrower and back.
//! - In a block of Start (guest.rs) a panel fills the size it's given ([`within`]): as wide as it
//!   ([`wide`]), its lists in two columns once two fit ([`split`]), its footer at the bottom ([`foot`]),
//!   and what has nothing to stretch, bigger ([`zoom`]).
use std::cell::{Cell, RefCell};

/// Space between a panel's columns, and between a list's, logical px: a bit more than the frame's
/// 12-13 px of padding, so the columns read as apart.
pub const COL_GAP: f32 = 20.0;

/// The tallest a panel's content may be before its sections flow into two columns, logical px:
/// about Windows 11's Quick settings with a page open. It fits with room to spare in the smallest
/// work areas Z LAG Dock expects (1366 × 768 at 100 %, 1920 × 1080 at 150 %: some 660 px), and being a
/// fixed number Settings' previews lay out exactly as the dock does on any screen. A panel still
/// taller than the room it gets is kept on screen by the registry (`Pop::set`).
pub const MAX_H: f32 = 440.0;

thread_local! {
    /// The content size a panel is being laid out to fill ([`within`]).
    static BLOCK: Cell<Option<(f32, f32)>> = const { Cell::new(None) };
}

/// Runs `f` (a widget's `pop` or its input) with its panel filling `size`.
pub fn within<T>(size: (f32, f32), f: impl FnOnce() -> T) -> T {
    let was = BLOCK.replace(Some(size));
    let out = f();
    BLOCK.set(was);
    out
}

/// The size to fill, if there is one.
pub fn block() -> Option<(f32, f32)> {
    BLOCK.get()
}

/// How much of its own width a panel can do with in a narrower block.
pub const TIGHT: f32 = 0.86;

/// The width of content `base` wide by itself.
pub fn wide(base: f32) -> f32 {
    block().map_or(base, |b| b.0.max(base * TIGHT))
}

/// The width of a section `base` wide by itself, and whether they go in two columns: the block has
/// room for them beside each other and there are `many`.
pub fn split(base: f32, many: bool) -> (f32, bool) {
    match block() {
        Some((w, _)) if many && w >= 2.0 * base + COL_GAP => ((w - COL_GAP) / 2.0, true),
        _ => (wide(base), false),
    }
}

/// The height the content may take before its sections flow into two columns, `max` by itself.
pub fn tallest(max: f32) -> f32 {
    if block().is_some() { f32::INFINITY } else { max }
}

/// The height of content `h` tall by itself.
pub fn high(h: f32) -> f32 {
    block().map_or(h, |b| b.1.max(h))
}

/// Where the footer goes (−1: there's none), `y` by itself.
pub fn foot(y: f32) -> f32 {
    if y < 0.0 { y } else { high(y + super::FOOT_H) - super::FOOT_H }
}

/// How much bigger content of `w` × `h` is drawn to fill the block.
pub fn zoom(w: f32, h: f32) -> f32 {
    block().map_or(1.0, |b| (b.0 / w.max(1.0)).min(b.1 / h.max(1.0)).clamp(0.85, 1.6))
}

/// What an open popover keeps between refreshes: the most columns each of its lists, and its
/// sections, reached since it opened (by a key of the panel's own). The registry makes a new one when
/// a popover opens and drops it when it closes.
#[derive(Default)]
pub struct Room {
    held: RefCell<Vec<usize>>,
}

impl Room {
    /// `n`, or more if `key` was more since the popover opened (remembered).
    pub fn keep(&self, key: usize, n: usize) -> usize {
        let mut h = self.held.borrow_mut();
        if h.len() <= key {
            h.resize(key + 1, 0);
        }
        h[key] = h[key].max(n);
        h[key]
    }

    /// `n` items in columns of at most `per` rows ([`Grid::new`]), never in fewer columns than
    /// before while the popover stays open.
    pub fn grid(&self, key: usize, n: usize, per: usize) -> Grid {
        let g = Grid::new(n, per);
        if n == 0 {
            return g;
        }
        Grid { cols: self.keep(key, g.cols), ..g }
    }

}

/// A list in columns: `rows` to a column (the last one may have fewer), filled top to bottom, then
/// left to right. An empty list has no columns.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Grid {
    pub cols: usize,
    pub rows: usize,
}

impl Grid {
    /// `n` items, at most `per` rows to a column (0: all in one).
    pub fn new(n: usize, per: usize) -> Grid {
        if n == 0 {
            return Grid::default();
        }
        let rows = if per == 0 { n } else { per.min(n) };
        Grid { cols: n.div_ceil(rows), rows }
    }

    /// The list's width with columns `col_w` wide.
    pub fn width(&self, col_w: f32) -> f32 {
        let c = self.cols.max(1) as f32;
        c * col_w + (c - 1.0) * COL_GAP
    }

    /// One column's width when the list is `w` wide (the inverse of [`Grid::width`]).
    pub fn col_w(&self, w: f32) -> f32 {
        let c = self.cols.max(1) as f32;
        (w - (c - 1.0) * COL_GAP) / c
    }
}

/// A panel's section: its natural width and height, and the space above it when another section is
/// above it in its column. Height 0: not shown.
#[derive(Clone, Copy, Debug)]
pub struct Sec {
    pub w: f32,
    pub h: f32,
    pub sep: f32,
}

impl Sec {
    pub fn new(on: bool, w: f32, h: f32, sep: f32) -> Sec {
        Sec { w, h: if on { h.max(0.0) } else { 0.0 }, sep }
    }
}

/// Where a section goes, content-box px: `y` is −1 when it isn't shown; `w` its column's width;
/// `top`: nothing above it in its column (no separator to draw over it).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct At {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub top: bool,
}

impl At {
    pub const NONE: At = At { x: 0.0, y: -1.0, w: 0.0, top: true };
}

/// A panel laid out: each section's place (in `secs`' order), the content's size, and whether it
/// took two columns.
#[derive(Clone, Debug, PartialEq)]
pub struct Flow {
    pub at: Vec<At>,
    pub w: f32,
    pub h: f32,
    pub split: bool,
}

/// Lay `secs` out top to bottom; if that's taller than `max_h` (or `two`: it was split before, see
/// [`Room::flow`]), in two columns: the first sections on the left, the rest on the right, split
/// where the taller column is the shortest. A column is as wide as its widest section.
pub fn flow(secs: &[Sec], max_h: f32, two: bool) -> Flow {
    let vis: Vec<usize> = (0..secs.len()).filter(|&i| secs[i].h > 0.0).collect();
    let n = vis.len();
    // The visible sections a..b stacked.
    let stack = |a: usize, b: usize| -> f32 { vis[a..b].iter().enumerate().map(|(k, &i)| secs[i].h + if k > 0 { secs[i].sep } else { 0.0 }).sum() };
    let mut left = n;
    if n >= 2 && (two || stack(0, n) > max_h) {
        let taller = |k: usize| stack(0, k).max(stack(k, n));
        left = (1..n).min_by(|&a, &b| taller(a).total_cmp(&taller(b))).unwrap_or(n);
    }
    let mut at = vec![At::NONE; secs.len()];
    let (mut x, mut h) = (0.0f32, 0.0f32);
    for col in [&vis[..left], &vis[left..]] {
        if col.is_empty() {
            continue;
        }
        let w = col.iter().map(|&i| secs[i].w).fold(0.0, f32::max);
        let mut y = 0.0;
        for (j, &i) in col.iter().enumerate() {
            if j > 0 {
                y += secs[i].sep;
            }
            at[i] = At { x, y, w, top: j == 0 };
            y += secs[i].h;
        }
        h = h.max(y);
        x += w + COL_GAP;
    }
    Flow { at, w: (x - COL_GAP).max(0.0), h, split: left < n }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grids() {
        // After `per` rows the list goes on in a new column; a short one keeps its own height.
        assert_eq!(Grid::new(0, 4), Grid { cols: 0, rows: 0 });
        assert_eq!(Grid::new(3, 4), Grid { cols: 1, rows: 3 });
        assert_eq!(Grid::new(5, 4), Grid { cols: 2, rows: 4 });
        assert_eq!(Grid::new(9, 4), Grid { cols: 3, rows: 4 });
        assert_eq!(Grid::new(9, 0), Grid { cols: 1, rows: 9 });
        let g = Grid::new(5, 4);
        assert_eq!(g.width(260.0), 540.0);
        assert_eq!(g.col_w(540.0), 260.0);
        // While open, the columns stay when the list shrinks.
        let r = Room::default();
        assert_eq!(r.grid(0, 5, 4).cols, 2);
        assert_eq!(r.grid(0, 3, 4), Grid { cols: 2, rows: 3 });
        assert_eq!(Room::default().grid(0, 3, 4).cols, 1);
    }

    #[test]
    fn flows() {
        let s = |h: f32| Sec::new(true, 252.0, h, 10.0);
        // Short enough: one column, as wide as its widest section; hidden ones get no place.
        let f = flow(&[s(46.0), Sec::new(false, 252.0, 30.0, 10.0), Sec::new(true, 300.0, 100.0, 10.0)], MAX_H, false);
        assert_eq!((f.w, f.h, f.split), (300.0, 156.0, false));
        assert_eq!(f.at[1], At::NONE);
        assert_eq!(f.at[2], At { x: 0.0, y: 56.0, w: 300.0, top: false });
        // Too tall: two columns, split where the taller one is the shortest, in order.
        let f = flow(&[s(46.0), s(6.0), s(88.0), s(52.0), s(196.0), s(24.0)], MAX_H, false);
        assert!(f.split);
        assert_eq!((f.at[3].x, f.at[4].x, f.at[4].y, f.at[4].top), (0.0, 272.0, 0.0, true));
        assert_eq!((f.w, f.h), (524.0, 230.0));
        // A single section never splits.
        assert!(!flow(&[s(900.0)], MAX_H, true).split);
    }
}
