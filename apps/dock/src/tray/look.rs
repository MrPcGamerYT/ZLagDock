//! The tray's measures for each taskbar style.
use super::*;

/// Sizes of the row and the hidden-icons panel (setting `trayStyle`), logical px.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct Look {
    pub(super) pin_w: f32,
    pub(super) chev_w: f32,
    pub(super) slot_gap: f32,
    /// A tray icon pinned on the bar and in the panel (each has its own resampled image).
    pub(super) pin_icon: f32,
    pub(super) panel_icon: f32,
    pub(super) cols: usize,
    pub(super) cell: f32,
    pub(super) cell_gap: f32,
    /// From the panel's edge to its grid.
    pub(super) pad: f32,
    /// Below the grid: Z LAG Dock's tip line, Windows 7's "Customize..." footer and frame.
    pub(super) foot: f32,
    pub(super) win7: bool,
    /// Windows 10's: flat cells, the panel square and sitting on the bar (tray.slint `win10`).
    pub(super) win10: bool,
    /// Windows 8.1's: flat boxes the bar's height, a filled triangle for the arrow, the panel a
    /// frame in the bar's colour a few px over the bar (tray.slint `win8`).
    pub(super) win8: bool,
    /// On a light glass: its white glyphs go dark, as the bar's text (`ink`).
    pub(super) light: bool,
}

impl Look {
    // Z LAG Dock's own sizes.
    pub(super) const MODERN: Look = Look { pin_w: 28.0, chev_w: 26.0, slot_gap: 2.0, pin_icon: 18.0, panel_icon: 20.0, cols: 4, cell: 38.0, cell_gap: 4.0, pad: 8.0, foot: 22.0, win7: false, win10: false, win8: false, light: false };
    // Windows 7's, measured on its screenshots: 16 px icons every 24 px, the chevron's button 20
    // wide; the panel: a 6 px glass frame, 3 columns of 32 px cells 8 px in, a 42 px footer.
    // ponytail: 3 columns always; Windows 7 widens the grid past some count (unmeasured).
    pub(super) const WIN7: Look = Look { pin_w: 24.0, chev_w: 20.0, slot_gap: 0.0, pin_icon: 16.0, panel_icon: 16.0, cols: 3, cell: 32.0, cell_gap: 0.0, pad: 14.0, foot: 8.0 + 42.0 + 7.0, win7: true, win10: false, win8: false, light: false };
    // Windows 10's at 100 %: 16 px icons every 24 px; the overflow panel 32 px cells side by side,
    // 4 px in from its edge, no footer (its tooltips are windows of their own, as everywhere).
    pub(super) const WIN10: Look = Look { pin_w: 24.0, chev_w: 24.0, slot_gap: 0.0, pin_icon: 16.0, panel_icon: 16.0, cols: 4, cell: 32.0, cell_gap: 0.0, pad: 4.0, foot: 4.0, win7: false, win10: true, win8: false, light: false };
    // Windows 8.1's, measured on its screenshots: 16 px icons every 24 px, the arrow 9 x 6 px with
    // 12 px before the first icon (a 24 px slot centres it). Its hidden-icons window was never
    // captured: assumed 4 columns of 24 px cells (the bar's step) inside an 8 px frame (as its other
    // flyouts have) and 4 px more of padding, no footer (`foot` = `pad`).
    pub(super) const WIN8: Look = Look { pin_w: 24.0, chev_w: 24.0, slot_gap: 0.0, pin_icon: 16.0, panel_icon: 16.0, cols: 4, cell: 24.0, cell_gap: 0.0, pad: 12.0, foot: 12.0, win7: false, win10: false, win8: true, light: false };

    pub(super) fn of(style: &str) -> Look {
        match style {
            "win7" => Look::WIN7,
            "win10" => Look::WIN10,
            "win8" => Look::WIN8,
            _ => Look::MODERN,
        }
    }

    /// The style's sizes, then the user's own icon size and columns over them.
    pub(super) fn from(s: &Settings) -> Look {
        let mut l = Look::of(&s.tray_style);
        if l == Look::MODERN {
            l.pin_icon = crate::widgets::glyph_px(crate::widgets::scale(s)); // as the widgets' beside them
        }
        if s.tray_icon_size > 0.0 {
            let z = s.tray_icon_size.clamp(12.0, 28.0);
            l.pin_icon = z;
            l.panel_icon = z;
            l.pin_w = l.pin_w.max(z + 8.0);
            l.cell = l.cell.max(z + if l.win7 { 4.0 } else if l.win10 { 16.0 } else if l.win8 { 8.0 } else { 14.0 });
        }
        l.light = crate::bar::glass::is_light(&s.glass);
        if s.tray_cols > 0 {
            l.cols = (s.tray_cols as usize).clamp(1, 8);
        }
        l
    }

    /// The panel cell under logical (x, y), among `n` icons.
    pub(super) fn cell_at(&self, x: f32, y: f32, n: usize) -> Option<usize> {
        let (x, y) = (x - self.pad, y - self.pad);
        if x < 0.0 || y < 0.0 {
            return None;
        }
        let step = self.cell + self.cell_gap;
        let (c, r) = ((x / step) as usize, (y / step) as usize);
        let i = r * self.cols + c;
        (c < self.cols && x - c as f32 * step < self.cell && y - r as f32 * step < self.cell && i < n).then_some(i)
    }

    /// The panel's size for `n` icons.
    pub(super) fn panel(&self, n: usize) -> (f32, f32) {
        let rows = n.div_ceil(self.cols);
        let grid_h = if rows == 0 { 0.0 } else { rows as f32 * self.cell + (rows - 1) as f32 * self.cell_gap };
        (2.0 * self.pad + self.cols as f32 * self.cell + (self.cols - 1) as f32 * self.cell_gap, self.pad + grid_h + self.foot)
    }

    /// An icon's slot on the bar: its button, wider for a wide icon, plus its text after it.
    pub(super) fn slot_w(&self, it: &Item) -> f32 {
        self.pin_w + (it.aspect - 1.0) * self.pin_icon + it.label_w
    }

    /// Icon `it` as a slot of the row, `w` wide (its x is the caller's).
    pub(super) fn slot(&self, it: &Item, w: f32) -> TraySlot {
        TraySlot {
            img: it.pin.clone(),
            alt: Image::default(),
            x: 0.0,
            w,
            a: w,
            size: self.pin_icon,
            aspect: it.aspect,
            mono: false,
            ghost: false,
            active: false,
            label: it.label.as_str().into(),
            inside: it.inside,
            label_w: it.label_w,
            text_l: it.text_box.0,
            text_w: it.text_box.1,
            flat: self.win8,
        }
    }
}
