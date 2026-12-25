//! The bar: one dock window per monitor (geometry, appbar strip, pointer), the magnifier and
//! the glass behind the bubbles.
pub mod arrange; // moving the bar's pieces: what a drop saves; Esc / outside clicks
pub mod dock;
mod edge; // out of the way until the pointer gets to its edge
pub mod glass;
pub mod layout;
pub mod magnify;
mod monitors;

use zlagdock_core::settings::Position;
use windows::Win32::Foundation::{POINT, RECT, SIZE};

/// Where a popup `size` big goes next to `anchor` (screen px: a tile, a card, the bar) on a bar
/// at `edge`: centred on it along the bar, `gap` px off it on the side away from the screen's
/// edge (above a bottom bar, right of a left one). Along the bar it stays inside `area`, `margin`
/// px in; across it, only its far side is kept inside (a popup taller than the room above a
/// bottom bar stops at the top of `area`, over the bar, rather than off screen).
pub fn beside(anchor: RECT, size: SIZE, edge: Position, gap: i32, area: RECT, margin: i32) -> POINT {
    let along = |c: i32, len: i32, lo: i32, hi: i32| (c - len / 2).clamp(lo + margin, (hi - margin - len).max(lo + margin));
    let cx = along((anchor.left + anchor.right) / 2, size.cx, area.left, area.right);
    let cy = along((anchor.top + anchor.bottom) / 2, size.cy, area.top, area.bottom);
    match edge {
        Position::Bottom => POINT { x: cx, y: (anchor.top - gap - size.cy).max(area.top + margin) },
        Position::Top => POINT { x: cx, y: (anchor.bottom + gap).min(area.bottom - margin - size.cy) },
        Position::Left => POINT { x: (anchor.right + gap).min(area.right - margin - size.cx), y: cy },
        Position::Right => POINT { x: (anchor.left - gap - size.cx).max(area.left + margin), y: cy },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn popups_go_beside_the_bar() {
        let area = RECT { left: 0, top: 0, right: 1000, bottom: 800 };
        let size = SIZE { cx: 100, cy: 50 };
        let card = RECT { left: 450, top: 750, right: 550, bottom: 790 };
        assert_eq!(beside(card, size, Position::Bottom, 10, area, 0), POINT { x: 450, y: 690 });
        let card = RECT { left: 450, top: 10, right: 550, bottom: 50 };
        assert_eq!(beside(card, size, Position::Top, 10, area, 0), POINT { x: 450, y: 60 });
        let card = RECT { left: 10, top: 375, right: 60, bottom: 425 };
        assert_eq!(beside(card, size, Position::Left, 10, area, 0), POINT { x: 70, y: 375 });
        let card = RECT { left: 940, top: 375, right: 990, bottom: 425 };
        assert_eq!(beside(card, size, Position::Right, 10, area, 0), POINT { x: 830, y: 375 });
        // Along the bar it stays inside the area.
        let card = RECT { left: 10, top: 0, right: 60, bottom: 20 };
        assert_eq!(beside(card, size, Position::Left, 10, area, 8).y, 8);
    }
}
