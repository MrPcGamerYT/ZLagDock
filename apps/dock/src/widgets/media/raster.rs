//! The media widget's pixels: sprite specs, the software rasteriser that draws them into the
//! atlas, and cover decoding (worker thread).
use super::*;

/* ---------------- sprites ---------------- */

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Tint {
    None,
    Fg,
    Accent,
    White,
    Rgb([u8; 3]),
}

impl Tint {
    pub(super) fn code(self) -> ([u8; 3], f32) {
        match self {
            Tint::None => ([0; 3], 0.0),
            Tint::Fg => ([0; 3], 1.0),
            Tint::Accent => ([0; 3], 2.0),
            Tint::White => ([0; 3], 3.0),
            Tint::Rgb(c) => (c, 4.0),
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum Kind {
    /// Corner radius in logical px, which picture: 0 the card's, 1 the hover card's, 2 the hover
    /// card's small one over the lyrics.
    Cover(f32, u8),
    Backdrop,
    /// The source app's icon on a tinted rounded square: corner radius (logical px), tint opacity.
    Source(f32, f32),
    Note,
    Track,
    Arc,
    /// Surface: 0 the card's visualizer, 1 the hover card's. Not in the atlas: a picture of its own
    /// (`Media::waves`), so a new one redraws the waves and nothing else.
    Viz(usize),
    /// Icon size, playing, which buttons.
    Btns(f32, bool, [bool; 3]),
}

impl Kind {
    /// Redrawn on every call (the rest is cached while nothing changes).
    pub(super) fn dynamic(self) -> bool {
        matches!(self, Kind::Arc)
    }
}

#[derive(Clone, Copy)]
pub(super) struct Spec {
    pub(super) kind: Kind,
    pub(super) r: R,
    pub(super) tint: Tint,
    pub(super) op: f32,
}

/* ---------------- rasteriser ---------------- */

pub(super) const WHITE: [u8; 3] = [255, 255, 255];

/// A region of the atlas (straight RGBA); drawing is clipped to it.
pub(super) struct Cv<'a> {
    pub(super) b: &'a mut [u8],
    pub(super) stride: usize,
    pub(super) ox: usize,
    pub(super) oy: usize,
    pub(super) w: usize,
    pub(super) h: usize,
}

impl Cv<'_> {
    /// Source-over of colour `c` at alpha `a` onto the straight-alpha pixel.
    pub(super) fn over(&mut self, x: i32, y: i32, c: [u8; 3], a: f32) {
        if a <= 0.0 || x < 0 || y < 0 || x as usize >= self.w || y as usize >= self.h {
            return;
        }
        let i = ((self.oy + y as usize) * self.stride + self.ox + x as usize) * 4;
        let d = &mut self.b[i..i + 4];
        let da = d[3] as f32 / 255.0;
        let oa = a + da * (1.0 - a);
        for j in 0..3 {
            d[j] = ((c[j] as f32 * a + d[j] as f32 * da * (1.0 - a)) / oa).round() as u8;
        }
        d[3] = (oa * 255.0).round() as u8;
    }

    /// Fills where the signed distance `sd` (px, negative inside) is < 0.5, anti-aliased.
    pub(super) fn fill(&mut self, col: &dyn Fn(i32) -> [u8; 3], a: f32, sd: &dyn Fn(f32, f32) -> f32) {
        for y in 0..self.h as i32 {
            for x in 0..self.w as i32 {
                let cov = (0.5 - sd(x as f32 + 0.5, y as f32 + 0.5)).clamp(0.0, 1.0);
                if cov > 0.0 {
                    self.over(x, y, col(x), a * cov);
                }
            }
        }
    }

    /// Column `x` filled from `y0` to `y1` (px, fractional ends anti-aliased).
    pub(super) fn vspan(&mut self, x: i32, y0: f32, y1: f32, c: [u8; 3], a: f32) {
        for y in y0.floor().max(0.0) as i32..(y1.ceil() as i32).min(self.h as i32) {
            let cov = ((y + 1) as f32).min(y1) - (y as f32).max(y0);
            self.over(x, y, c, a * cov.clamp(0.0, 1.0));
        }
    }
}

/// Rounded rectangle (centre, half sizes, top / bottom corner radius) distance.
#[allow(clippy::too_many_arguments)]
pub(super) fn sd_rrect(px: f32, py: f32, cx: f32, cy: f32, hw: f32, hh: f32, rt: f32, rb: f32) -> f32 {
    let r = if py < cy { rt } else { rb }.min(hw).min(hh);
    let (qx, qy) = ((px - cx).abs() - (hw - r), (py - cy).abs() - (hh - r));
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r
}

pub(super) fn sd_seg(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let (pax, pay, bax, bay) = (px - ax, py - ay, bx - ax, by - ay);
    let t = ((pax * bax + pay * bay) / (bax * bax + bay * bay).max(1e-9)).clamp(0.0, 1.0);
    (pax - bax * t).hypot(pay - bay * t)
}

/// Distance to a triangle (negative inside).
pub(super) fn sd_tri(p: (f32, f32), a: (f32, f32), b: (f32, f32), c: (f32, f32)) -> f32 {
    let d = sd_seg(p.0, p.1, a.0, a.1, b.0, b.1).min(sd_seg(p.0, p.1, b.0, b.1, c.0, c.1)).min(sd_seg(p.0, p.1, c.0, c.1, a.0, a.1));
    let s = |u: (f32, f32), v: (f32, f32)| (v.0 - u.0) * (p.1 - u.1) - (v.1 - u.1) * (p.0 - u.0);
    let (s1, s2, s3) = (s(a, b), s(b, c), s(c, a));
    if (s1 >= 0.0 && s2 >= 0.0 && s3 >= 0.0) || (s1 <= 0.0 && s2 <= 0.0 && s3 <= 0.0) { -d } else { d }
}

/// Transport icon `b` (0 previous, 1 play / pause, 2 next) on a 24-unit grid, drawn
/// at (x0, y0) with `sc` px per unit.
pub(super) fn icon(cv: &mut Cv, b: usize, x0: f32, y0: f32, sc: f32, playing: bool) {
    let t = |x: f32, y: f32| (x0 + x * sc, y0 + y * sc);
    let (s16, s32) = (1.6 * sc / 2.0, 3.2 * sc / 2.0);
    // Fill + stroke 1.6 with round joins = the triangle grown by half the stroke.
    let tri = |a: (f32, f32), b: (f32, f32), c: (f32, f32)| {
        let (a, b, c) = (t(a.0, a.1), t(b.0, b.1), t(c.0, c.1));
        move |x: f32, y: f32| sd_tri((x, y), a, b, c) - s16
    };
    let line = |a: (f32, f32), b: (f32, f32), hw: f32| {
        let (a, b) = (t(a.0, a.1), t(b.0, b.1));
        move |x: f32, y: f32| sd_seg(x, y, a.0, a.1, b.0, b.1) - hw
    };
    match b {
        0 => {
            let (tr, l) = (tri((18.0, 6.5), (18.0, 17.5), (9.5, 12.0)), line((7.0, 6.0), (7.0, 18.0), s16));
            cv.fill(&|_| WHITE, 1.0, &|x, y| tr(x, y).min(l(x, y)));
        }
        2 => {
            let (tr, l) = (tri((6.0, 6.5), (6.0, 17.5), (14.5, 12.0)), line((17.0, 6.0), (17.0, 18.0), s16));
            cv.fill(&|_| WHITE, 1.0, &|x, y| tr(x, y).min(l(x, y)));
        }
        _ if playing => {
            let (a, c) = (line((8.0, 5.5), (8.0, 18.5), s32), line((16.0, 5.5), (16.0, 18.5), s32));
            cv.fill(&|_| WHITE, 1.0, &|x, y| a(x, y).min(c(x, y)));
        }
        _ => {
            let tr = tri((8.0, 5.5), (8.0, 18.5), (19.0, 12.0));
            cv.fill(&|_| WHITE, 1.0, &|x, y| tr(x, y));
        }
    }
}

pub(super) fn hsl(h: f32, s: f32, l: f32) -> [u8; 3] {
    let a = s * l.min(1.0 - l);
    let f = |n: f32| {
        let k = (n + h / 30.0).rem_euclid(12.0);
        l - a * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0)
    };
    [(f(0.0) * 255.0).round() as u8, (f(8.0) * 255.0).round() as u8, (f(4.0) * 255.0).round() as u8]
}

/// The waves, in physical px (`k` px per logical px). Alpha-only white unless `rainbow`.
pub(super) fn draw_viz(cv: &mut Cv, v: &Viz, lv: &[f32], k: f32, rainbow: bool) {
    let n = lv.len();
    if n == 0 {
        return;
    }
    let (w, h) = (cv.w as f32, cv.h as f32);
    let mid = h / 2.0;
    let col = move |x: i32| if rainbow { hsl((x as f32 + 0.5) / w * 300.0, 0.9, 0.62) } else { WHITE };
    let slot = w / n as f32;
    let bw = (1.5 * k).max(slot * 0.58);
    let x0 = |i: usize| i as f32 * slot + (slot - bw) / 2.0;
    match v.style {
        Style::Bars | Style::Classic => {
            for (i, &l) in lv.iter().enumerate() {
                let bh = bw.max(l * h);
                let (cx, cy, rb) = (x0(i) + bw / 2.0, if v.style == Style::Bars { mid } else { h - bh / 2.0 }, if v.style == Style::Bars { bw / 2.0 } else { k });
                // Only the columns the bar covers.
                let (a, b) = ((cx - bw / 2.0 - 1.0).floor() as i32, (cx + bw / 2.0 + 1.0).ceil() as i32);
                for x in a.max(0)..b.min(cv.w as i32) {
                    for y in (cy - bh / 2.0 - 1.0).floor().max(0.0) as i32..((cy + bh / 2.0 + 1.0).ceil() as i32).min(cv.h as i32) {
                        let cov = (0.5 - sd_rrect(x as f32 + 0.5, y as f32 + 0.5, cx, cy, bw / 2.0, bh / 2.0, bw / 2.0, rb)).clamp(0.0, 1.0);
                        cv.over(x, y, col(x), cov);
                    }
                }
            }
        }
        Style::Dots => {
            let d = (2.0 * k).max(bw.min(h / 6.0));
            let rows = ((h / (d * 1.5)).floor() as usize).max(1);
            for (i, &l) in lv.iter().enumerate() {
                let lit = (l * rows as f32).round() as usize;
                let cx = i as f32 * slot + slot / 2.0;
                for r in 0..rows {
                    let cy = h - d / 2.0 - r as f32 * d * 1.5;
                    let a = if r < lit { 1.0 } else { 0.14 };
                    for x in (cx - d / 2.0 - 1.0).floor().max(0.0) as i32..((cx + d / 2.0 + 1.0).ceil() as i32).min(cv.w as i32) {
                        for y in (cy - d / 2.0 - 1.0).floor().max(0.0) as i32..((cy + d / 2.0 + 1.0).ceil() as i32).min(cv.h as i32) {
                            let cov = (0.5 - ((x as f32 + 0.5 - cx).hypot(y as f32 + 0.5 - cy) - d / 2.0)).clamp(0.0, 1.0);
                            cv.over(x, y, col(x), a * cov);
                        }
                    }
                }
            }
        }
        Style::Wave | Style::Line => {
            // Tapered at both ends so the shape closes nicely.
            let mut pts = vec![0.0f32; n + 2];
            for (i, &l) in lv.iter().enumerate() {
                pts[i + 1] = l * (((i + 1) as f32 / (n + 1) as f32) * std::f32::consts::PI).sin().powf(0.4);
            }
            let at = |u: f32| {
                let u = u.clamp(0.0, (pts.len() - 1) as f32 - 1e-4);
                let i = u.floor() as usize;
                let t = u - i as f32;
                let t = t * t * (3.0 - 2.0 * t);
                pts[i] * (1.0 - t) + pts[i + 1] * t
            };
            let un = (pts.len() - 1) as f32 / w;
            for x in 0..cv.w as i32 {
                let u = (x as f32 + 0.5) * un;
                let v0 = at(u);
                if v.style == Style::Line {
                    let y = |u: f32| h - 1.5 * k - at(u) * (h - 3.0 * k);
                    let yc = y(u);
                    let slope = (y(u + un) - y(u - un)) / 2.0;
                    let ht = (1.5 * k).max(h / 18.0) / 2.0 * slope.hypot(1.0);
                    cv.vspan(x, yc, h, col(x), 0.18);
                    cv.vspan(x, yc - ht, yc + ht, col(x), 1.0);
                } else {
                    for (a, kk) in [(0.35, 1.0), (0.9, 0.62)] {
                        let half = (0.75 * k).max(v0 * kk * h / 2.0);
                        cv.vspan(x, mid - half, mid + half, col(x), a);
                    }
                }
            }
        }
    }
}

/* ---------------- cover decoding (worker) ---------------- */

/// The data URL's image decoded by WIC, cropped square (object-fit: cover) and resampled.
pub(super) fn decode_cover(url: &str, card_px: u32, pop_px: u32, lyr_px: u32) -> Option<Cover> {
    use base64::{Engine, engine::general_purpose::STANDARD};
    let bytes = STANDARD.decode(url.split_once(";base64,")?.1).ok()?;
    let (rgba, w, h) = unsafe {
        _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let f: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let stream = SHCreateMemStream(Some(&bytes))?;
        let dec = f.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand).ok()?;
        let conv = f.CreateFormatConverter().ok()?;
        conv.Initialize(&dec.GetFrame(0).ok()?, &GUID_WICPixelFormat32bppRGBA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom).ok()?;
        let (mut w, mut h) = (0u32, 0u32);
        conv.GetSize(&mut w, &mut h).ok()?;
        let mut buf = vec![0u8; (w * h * 4) as usize];
        conv.CopyPixels(std::ptr::null(), w * 4, &mut buf).ok()?;
        (buf, w, h)
    };
    if w == 0 || h == 0 {
        return None;
    }
    let side = w.min(h);
    let (cx, cy) = ((w - side) / 2, (h - side) / 2);
    let sq: Vec<u8> = (0..side).flat_map(|y| rgba[(((cy + y) * w + cx) * 4) as usize..][..(side * 4) as usize].iter().copied()).collect();
    let to = |n: u32| resample::resize(&sq, side, side, n, n);
    let mut tiny = to(16);
    // The blurred backdrop is `saturate(1.6)`.
    for p in tiny.make_mut_bytes().chunks_exact_mut(4) {
        let l = 0.299 * p[0] as f32 + 0.587 * p[1] as f32 + 0.114 * p[2] as f32;
        for c in &mut p[..3] {
            *c = (l + (*c as f32 - l) * 1.6).clamp(0.0, 255.0) as u8;
        }
    }
    let tint = vivid(to(24).as_bytes());
    Some(Cover { card: to(card_px), pop: to(pop_px), lyr: to(lyr_px), tiny, tint })
}

/// Settings' preview's cover (media `demo`): a diagonal gradient, violet to amber, at
/// `decode_cover`'s sizes.
pub(super) fn sample_cover((card_px, pop_px, lyr_px): (u32, u32, u32)) -> Cover {
    let to = |n: u32| {
        let mut b = SharedPixelBuffer::<Rgba8Pixel>::new(n, n);
        let (n, d) = (n as usize, (2 * n.max(2) - 2) as f32);
        for (j, p) in b.make_mut_bytes().chunks_exact_mut(4).enumerate() {
            let t = (j % n + j / n) as f32 / d;
            let mix = |from: f32, to: f32| (from + (to - from) * t).round() as u8;
            p.copy_from_slice(&[mix(106.0, 255.0), mix(61.0, 168.0), mix(232.0, 76.0), 255]);
        }
        b
    };
    let tint = vivid(to(24).as_bytes());
    Cover { card: to(card_px), pop: to(pop_px), lyr: to(lyr_px), tiny: to(16), tint }
}

/// The artwork's most vivid colour (saturation-weighted mean), then
/// `hsl(h max(s, 55) clamp(58, l, 72))` so it reads on glass.
pub(super) fn vivid(px: &[u8]) -> [u8; 3] {
    let (mut r, mut g, mut b, mut wt) = (0.0f32, 0.0, 0.0, 0.0);
    for p in px.chunks_exact(4) {
        let (mx, mn) = (p[0].max(p[1]).max(p[2]) as f32, p[0].min(p[1]).min(p[2]) as f32);
        let k = (mx - mn).powi(2) + 1.0;
        (r, g, b, wt) = (r + p[0] as f32 * k, g + p[1] as f32 * k, b + p[2] as f32 * k, wt + k);
    }
    let (r, g, b) = (r / wt / 255.0, g / wt / 255.0, b / wt / 255.0);
    let (mx, mn) = (r.max(g).max(b), r.min(g).min(b));
    let l = (mx + mn) / 2.0;
    let d = mx - mn;
    let s = if d == 0.0 { 0.0 } else { d / (1.0 - (2.0 * l - 1.0).abs()) };
    let h = if d == 0.0 {
        0.0
    } else if mx == r {
        60.0 * ((g - b) / d).rem_euclid(6.0)
    } else if mx == g {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    hsl(h, s.max(0.55), l.clamp(0.58, 0.72))
}
