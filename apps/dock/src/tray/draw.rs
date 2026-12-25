//! What the tray draws by hand: its arrow, a dragged icon, an icon centred in its slot.
use super::*;

pub(super) fn ghost(img: Image, k: f32, at: POINT) -> Ghost {
    let (ui, win) = platform::create(|| TrayGhost::new().unwrap());
    ui.set_img(img);
    ui.show().unwrap();
    let mut layer = Layered::new(win);
    let s = (GHOST * k).round() as i32;
    layer.place(POINT { x: at.x - s / 2, y: at.y - s / 2 }, SIZE { cx: s, cy: s }, k);
    layer.show(true);
    Ghost { _ui: ui, layer }
}

/// The arrow's pictures for `look`: Windows 8.1's filled triangle, else the thin chevron.
pub(super) fn chevs(look: &Look, k: f32) -> [Image; 2] {
    if look.win8 { [triangle(false, k), triangle(true, k)] } else { [chevron(false, k), chevron(true, k)] }
}

/// Windows 8.1's "Show hidden icons" arrow: a filled triangle 9 x 6 px (measured), pointing up or
/// down, as a white mask centred in the chevron's square (4 x 4 samples a pixel).
pub(super) fn triangle(down: bool, k: f32) -> Image {
    let n = (CHEV_ICON * k).round() as u32;
    let s = n as f32 / CHEV_ICON;
    let (half_w, h) = (4.5 * s, 6.0 * s);
    let (cx, top) = (n as f32 / 2.0, (n as f32 - h) / 2.0);
    let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(n, n);
    for (i, px) in buf.make_mut_slice().iter_mut().enumerate() {
        let (x, y) = ((i as u32 % n) as f32, (i as u32 / n) as f32);
        let mut hit = 0u32;
        for sy in 0..4 {
            for sx in 0..4 {
                let (fx, fy) = (x + (sx as f32 + 0.5) / 4.0, y + (sy as f32 + 0.5) / 4.0);
                let raw = (fy - top) / h; // 0 at the top, 1 at the bottom
                let t = if down { 1.0 - raw } else { raw }; // 0 at the apex
                if (0.0..=1.0).contains(&t) && (fx - cx).abs() <= half_w * t {
                    hit += 1;
                }
            }
        }
        *px = Rgba8Pixel { r: 255, g: 255, b: 255, a: (hit * 255 / 16) as u8 };
    }
    Image::from_rgba8(buf)
}

/// A dark halo `r` px wide round a glyph (black at 0.35 of the glyph's coverage nearby, under it):
/// Windows 8.1's white system icons have one so they read on a light bar (measured: a 1 px
/// #5d523c ring on #bda678).
pub(super) fn halo(buf: &mut SharedPixelBuffer<Rgba8Pixel>, r: usize) {
    let (w, h) = (buf.width() as usize, buf.height() as usize);
    let alpha: Vec<u8> = buf.as_slice().iter().map(|p| p.a).collect();
    for (i, p) in buf.make_mut_slice().iter_mut().enumerate() {
        let (x, y) = (i % w, i / w);
        let mut near = 0u8;
        for yy in y.saturating_sub(r)..=(y + r).min(h - 1) {
            for xx in x.saturating_sub(r)..=(x + r).min(w - 1) {
                near = near.max(alpha[yy * w + xx]);
            }
        }
        let a = p.a as f32 / 255.0;
        let out = a + near as f32 / 255.0 * 0.35 * (1.0 - a);
        if out > 0.0 {
            let share = a / out; // the glyph's part of the result; the halo is black
            p.r = (p.r as f32 * share).round() as u8;
            p.g = (p.g as f32 * share).round() as u8;
            p.b = (p.b as f32 * share).round() as u8;
            p.a = (out * 255.0).round() as u8;
        }
    }
}

/// A white glyph in the dark of a light glass's text (dock.rs `set_fg`), its coloured parts as they
/// are. An app's icon (not `own`) only if it's all white: in one with colours, white is part of it.
pub(super) fn ink(buf: &mut SharedPixelBuffer<Rgba8Pixel>, own: bool) {
    fn white(p: &Rgba8Pixel) -> bool {
        p.r.min(p.g).min(p.b) >= 200
    }
    if !own && buf.as_slice().iter().any(|p| p.a > 40 && !white(p)) {
        return;
    }
    for p in buf.make_mut_slice() {
        if white(p) {
            (p.r, p.g, p.b) = (0x15, 0x17, 0x1c);
        }
    }
}

/// The chevron (pointing up, or down) as a white mask, drawn once at the exact size it is shown
/// at (the renderer scales images nearest-neighbour; no SVG support in this build).
pub(super) fn chevron(down: bool, k: f32) -> Image {
    let n = (CHEV_ICON * k).round() as u32;
    let s = n as f32 / 16.0; // the 16-unit viewBox of the CSS icon: M4 10 l4 -4 l4 4
    let y = |v: f32| if down { 16.0 - v } else { v };
    let pts = [(4.0 * s, y(10.0) * s), (8.0 * s, y(6.0) * s), (12.0 * s, y(10.0) * s)];
    let seg = |p: (f32, f32), a: (f32, f32), b: (f32, f32)| {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let t = (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
        (p.0 - (a.0 + t * dx)).hypot(p.1 - (a.1 + t * dy))
    };
    let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(n, n);
    for (i, px) in buf.make_mut_slice().iter_mut().enumerate() {
        let p = ((i as u32 % n) as f32 + 0.5, (i as u32 / n) as f32 + 0.5);
        let d = seg(p, pts[0], pts[1]).min(seg(p, pts[1], pts[2]));
        let cover = (0.5 + 0.9 * s - d).clamp(0.0, 1.0); // 1.8 units wide, round caps
        *px = Rgba8Pixel { r: 255, g: 255, b: 255, a: (cover * 255.0) as u8 };
    }
    Image::from_rgba8(buf)
}

/// The icon with its transparent columns trimmed off both sides and the content centred (width
/// kept at least its height): an icon with a margin on one side leaves a gap beside its slot.
pub(super) fn centred(i: &core::Rgba) -> (Vec<u8>, u32, u32) {
    let (w, h) = (i.w as usize, i.h as usize);
    let lit = |x: usize| (0..h).any(|y| i.px[(y * w + x) * 4 + 3] > 12);
    let (Some(l), Some(r)) = ((0..w).find(|&x| lit(x)), (0..w).rev().find(|&x| lit(x))) else { return (i.px.to_vec(), i.w, i.h) };
    let cw = (r - l + 1).max(h);
    let off = (cw - (r - l + 1)) / 2;
    let mut out = vec![0u8; cw * h * 4];
    for y in 0..h {
        out[(y * cw + off) * 4..][..(r - l + 1) * 4].copy_from_slice(&i.px[(y * w + l) * 4..][..(r - l + 1) * 4]);
    }
    (out, cw as u32, i.h)
}
