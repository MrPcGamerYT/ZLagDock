//! Start pouring out of its island (popups/pour.rs). The search box, the grid, the board, Windows
//! 10's and the classic one do; the ones as tall as the screen or as big as it, and all of them
//! where nothing can grow (another design, a vertical bar, the flat look, Windows' animations off,
//! no room), come as always.
use super::*;
use crate::popups::pour::{Pour, room};
use crate::widgets::grow::{Origin, RIM};

/// What kind of menu pours: not the ones as big or as tall as the screen.
fn pours(kind: Kind) -> bool {
    !matches!(kind, Kind::Full | Kind::Win8 | Kind::Side)
}

/// Room over the box for what sticks out of it (the classic picture).
fn over(kind: Kind) -> f32 {
    if kind == Kind::Classic { -FRAME[1] } else { 0.0 }
}

/// The menu poured out of island `o`: its layout, its window (screen px) and the rest. None: it doesn't
/// fit, or it isn't one that does. `place`: where along the bar (`start_position`), as far as it
/// stays joined; by itself, over the island.
pub(super) fn fit(kind: Kind, place: &str, o: &Origin, at: &menu::At, name_w: f32) -> Option<(Geo, POINT, SIZE, Pour)> {
    let (wide, high) = room(o, at).filter(|_| pours(kind))?;
    let high = high - over(kind);
    let mut g = Geo::of(kind, wide, high, name_w);
    if g.w > wide || g.tall > high {
        return None;
    }
    let (pos, size, p) = Pour::new(o, at, (g.w, g.tall + over(kind)), place, (o.rect.left + o.rect.right) / 2);
    (g.pad, g.pad_y) = (p.panel[0] + RIM, top(&p, &g));
    Some((g, pos, size, p))
}

/// Where the box starts, down the window: by the bar's side of the panel.
pub(super) fn top(p: &Pour, g: &Geo) -> f32 {
    if p.up { p.panel[3] - RIM - g.h } else { p.panel[1] + RIM + over(g.kind) }
}

/// How tall its content is now.
fn tall(g: &Geo) -> f32 {
    g.h + over(g.kind)
}

impl Open {
    /// Under the bar again, whose icons go over the neck (taking the focus raised it).
    pub(super) fn tuck(&self) {
        if let Some(p) = &self.pour {
            self.layer.show_under(p.dock);
        }
    }

    /// The poured shape as it is `dt` s after the last.
    pub(super) fn pour_on(&mut self, dt: f32) {
        if let Some(p) = &mut self.pour {
            self.layer.cast = Some(p.cast(tall(&self.g), dt, self.scale));
        }
    }

    /// The tiles just added show from now on (`keep`).
    pub(super) fn fade_in(&mut self) {
        let revealed = std::mem::take(&mut self.reveal);
        for k in &revealed {
            for (m, keys) in [(&self.tile_model, &self.tile_keys), (&self.head_model, &self.head_keys)] {
                if let Some(i) = keys.iter().position(|x| x == k) {
                    m.set_row_data(i, StartTile { gone: false, ..m.row_data(i).unwrap() });
                }
            }
        }
        // And they take clicks: the hit-test tiles had them as gone (0 wide), and nothing else may
        // redraw the rows to fix that (the data came before this first frame, the icons were
        // cached): every tile stayed dead to the pointer.
        if !revealed.is_empty() {
            self.retile();
        }
    }

    /// The poured one is still on its way.
    pub(super) fn pouring(&self) -> bool {
        self.pour.as_ref().is_some_and(|p| p.moving(tall(&self.g)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_fits_and_stays_joined() {
        let mon = RECT { left: 0, top: 0, right: 1920, bottom: 1080 };
        for (edge, y) in [(Position::Bottom, 1032), (Position::Top, 8)] {
            let at = menu::At { dock: "main".into(), mon, scale: 1.0, hz: 60, up: edge == Position::Bottom, edge };
            for (left, right) in [(20, 70), (700, 1200), (1850, 1900), (100, 1800)] {
                let o = Origin { dock: HWND::default(), rect: RECT { left, top: y, right, bottom: y + 40 }, radius: 18.0, bg: Default::default() };
                for kind in [Kind::Classic, Kind::Grid, Kind::Tiles, Kind::Search, Kind::Board, Kind::Bento] {
                    for place in ["", "left", "center", "right"] {
                        let (g, pos, size, p) = fit(kind, place, &o, &at, 80.0).unwrap();
                        let (l, r) = (pos.x + p.panel[0] as i32, pos.x + p.panel[2] as i32);
                        assert!(l >= 8 && r <= 1912 && r > left && l < right, "{kind:?} {place} {l} {r}");
                        // The box is inside the panel, the panel inside the window.
                        assert!(g.pad >= p.panel[0] && g.pad + g.w <= p.panel[2] && g.pad_y - over(kind) >= p.panel[1] && g.pad_y + g.h <= p.panel[3]);
                        assert!(p.panel[1] >= 0.0 && p.panel[3] <= size.cy as f32 && p.neck[3] <= size.cy as f32);
                    }
                }
                for kind in [Kind::Full, Kind::Win8, Kind::Side] {
                    assert!(fit(kind, "", &o, &at, 80.0).is_none());
                }
            }
        }
        // A screen too low for the grid: it comes as always.
        let low = RECT { bottom: 600, ..mon };
        let at = menu::At { dock: "main".into(), mon: low, scale: 1.0, hz: 60, up: true, edge: Position::Bottom };
        let o = Origin { dock: HWND::default(), rect: RECT { left: 700, top: 552, right: 1200, bottom: 592 }, radius: 18.0, bg: Default::default() };
        assert!(fit(Kind::Grid, "", &o, &at, 80.0).is_none() && fit(Kind::Board, "", &o, &at, 80.0).is_some());
    }
}
