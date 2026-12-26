//! Folders of pinned apps on the bar (settings `folders`, `folder*`): a closed folder's face,
//! composed here into one icon from its apps' icons (so the dock draws, magnifies and resamples it
//! as any app's), and the requests to open one that come from timers (the pointer or a drag
//! resting on it), which apps/mod.rs takes on the next `Event::Windows`.
use zlagdock_core::bus::{Event, emit};
use slint::{Color, Image, Rgba8Pixel, SharedPixelBuffer};
use std::cell::RefCell;

/// The layout key of a folder: `folder:<id>` (state.json's `layout`, as an app's key).
pub const KEY: &str = "folder:";

/// How a closed folder shows its apps.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Look {
    /// 2×2 of its first apps on a plate, as Windows 11's Start folders.
    Grid,
    /// Its first apps one behind another.
    Stack,
    /// Its first apps fanned out from the bottom.
    Fan,
    /// The folder's own picture (or a folder) on a plate of its colour.
    Icon,
}

impl Look {
    pub fn parse(s: &str) -> Look {
        match s {
            "stack" => Look::Stack,
            "fan" => Look::Fan,
            "icon" => Look::Icon,
            _ => Look::Grid,
        }
    }
}

/// The folder settings the bar acts on (settings `folder*`).
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Cfg {
    pub look: Look,
    /// A closed folder shows how many apps it holds.
    pub count: bool,
    /// Opens as a grid over the bar instead of on it.
    pub panel: bool,
    /// The pointer resting on a folder opens it.
    pub hover: bool,
    /// Opening one closes the others.
    pub single: bool,
    /// Starting an app from it closes it.
    pub close_launch: bool,
    /// Its running apps get their own tile after it.
    pub out: bool,
}

impl Default for Cfg {
    fn default() -> Self {
        Cfg { look: Look::Grid, count: false, panel: false, hover: false, single: true, close_launch: true, out: false }
    }
}

impl Cfg {
    pub fn of(s: &zlagdock_core::settings::Settings) -> Cfg {
        Cfg {
            look: Look::parse(&s.folder_look),
            count: s.folder_count,
            panel: s.folder_open == "panel",
            hover: s.folder_hover,
            single: s.folder_single,
            close_launch: s.folder_close_on_launch,
            out: s.folder_running == "out",
        }
    }
}

/// A folder's colour: "" none (transparent: the bar's own), "accent", or `#rrggbb`.
pub fn tint(color: &str, accent: &str) -> Color {
    match color {
        "" => Color::from_argb_u8(0, 0, 0, 0),
        "accent" => super::hex(accent).unwrap_or(Color::from_rgb_u8(0x4f, 0x9d, 0xff)),
        c => super::hex(c).unwrap_or(Color::from_argb_u8(0, 0, 0, 0)),
    }
}

/// What a folder's menu (or an app's, about folders) asks: popups/menu `Cmd::Folder`, run by
/// `Apps::folder_cmd`. Folders by id, apps by key.
#[derive(Clone, Debug, PartialEq)]
pub enum Cmd {
    /// Open or close it on the bar.
    Toggle(String),
    /// Its colour ("" | "accent" | "#rrggbb") / its own look ("" | "grid" | "stack" | "fan" | "icon").
    Color(String, String),
    Look(String, String),
    /// The folder goes, its apps stay on the bar where it was.
    Ungroup(String),
    /// The folder goes with its apps (unpinned; running ones keep their tile while they run).
    Remove(String),
    /// This app out of its folder, onto the bar after it.
    TakeOut(String),
    /// This app into that folder (None: a new one, where the app is).
    AddTo(String, Option<String>),
}

/* ---------------- requests from timers ---------------- */

/// What a timer asks of the folders (it can't reach `Apps`): taken by `Apps::refresh`.
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    /// Open folder `.1` on dock `.0` (the pointer rested on it).
    Open(String, String),
    /// Open the folder on app tile `.1` of dock `.0`, if it is one (a dragged tile held on it).
    OpenAt(String, usize),
    /// The pointer left the open folders of dock `.0` (hover mode): close them.
    Close(String),
    /// Open folder `.1` of dock `.0` as a panel (the pointer rested on it): app.rs's, through
    /// `Apps::take_panel`.
    Panel(String, String),
}

thread_local! {
    static ASKED: RefCell<Vec<Ask>> = const { RefCell::new(Vec::new()) };
}

/// Queue `a` and wake the loop (UI thread).
pub fn ask(a: Ask) {
    ASKED.with(|q| q.borrow_mut().push(a));
    emit(Event::Windows);
}

pub fn take() -> Vec<Ask> {
    ASKED.with(|q| std::mem::take(&mut *q.borrow_mut()))
}

/* ---------------- the face ---------------- */

/// What a closed folder's face is made of.
pub struct Face<'a> {
    pub look: Look,
    /// Its apps' icons, in order (the first ones show).
    pub minis: &'a [Image],
    /// The folder's own picture (Look::Icon).
    pub icon: Option<&'a Image>,
    /// Its colour (alpha 0: none).
    pub tint: Color,
}

/// The face, `n` px square (straight alpha, as the app icons). Measures as fractions of the tile,
/// so it looks the same at any size (Settings' folder previews call this too).
pub fn compose(f: &Face, n: u32) -> Image {
    let n = n.clamp(16, 512) as usize;
    let s = n as f32;
    let mut c = Canvas::new(n);
    let minis: Vec<Src> = f.minis.iter().filter_map(Src::of).collect();
    let tinted = f.tint.alpha() > 0;
    let tint = |a: f32| [f.tint.red() as f32 / 255.0, f.tint.green() as f32 / 255.0, f.tint.blue() as f32 / 255.0, a];
    let white = |a: f32| [1.0, 1.0, 1.0, a];
    // The plate (grid, icon): the folder's colour, else the bar's glass a little lighter; a 1 px rim.
    let plate = |c: &mut Canvas| {
        let r = s * 0.28;
        c.rrect(0.0, 0.0, s, s, r, if tinted { tint(0.45) } else { white(0.16) });
        c.ring(0.0, 0.0, s, s, r, (s / 40.0).max(1.0), if tinted { tint(0.6) } else { white(0.2) });
    };
    // A folder (Look::Icon without a picture, or no apps): the folder glyph, 18 % in.
    let glyph = |c: &mut Canvas| {
        let (o, u) = (s * 0.18, s * 0.64 / 24.0); // its 24-unit box
        c.rrect(o + 3.0 * u, o + 5.0 * u, 9.5 * u, 4.0 * u, 1.5 * u, white(0.85));
        c.rrect(o + 3.0 * u, o + 7.0 * u, 18.0 * u, 12.0 * u, 2.5 * u, white(0.85));
    };
    match f.look {
        Look::Icon => {
            plate(&mut c);
            match f.icon.and_then(Src::of).map(Src::trimmed) {
                Some(i) => c.draw(&i, s / 2.0, s / 2.0, s * 0.7, 0.0, 1.0, 1.0, false),
                None => glyph(&mut c),
            }
        }
        _ if minis.is_empty() => {
            plate(&mut c);
            glyph(&mut c);
        }
        Look::Grid => {
            plate(&mut c);
            let w = s * 0.32;
            for (i, m) in minis.iter().take(4).enumerate() {
                let (x, y) = ([0.14, 0.54][i % 2], [0.14, 0.54][i / 2]);
                c.draw(m, s * x + w / 2.0, s * y + w / 2.0, w, 0.0, 1.0, 1.0, false);
            }
        }
        Look::Stack => {
            // A deck as big as an app's icon: the first in front at the lower left, 0.84 of the
            // tile, each next 0.08 further up and right and darker; the deck centred. Back to front.
            let (k, w, step) = (minis.len().min(3), 0.84f32, 0.08f32);
            let start = (1.0 - w - step * (k - 1) as f32) / 2.0;
            for j in (0..k).rev() {
                let off = start + step * j as f32;
                let (cx, cy) = (s * (off + w / 2.0), s * (1.0 - off - w / 2.0));
                c.draw(&minis[j], cx, cy + s * 0.02, s * w, 0.0, 0.28, 1.0, true);
                c.draw(&minis[j], cx, cy, s * w, 0.0, 1.0, [1.0, 0.78, 0.6][j], false);
            }
        }
        Look::Fan => {
            // The middle one 0.78 of the tile, in front; the sides 0.64, turned −12° and +12° (in
            // the apps' order) about a point under the tile, 0.6 from each centre, and darker.
            let (px, py, d) = (s * 0.5, s * 1.07, s * 0.6);
            let shown = minis.len().min(3);
            for j in [0usize, 2, 1].into_iter().filter(|&j| j < shown) {
                let deg = [-12.0f32, 0.0, 12.0][j];
                let w = s * [0.64, 0.78, 0.64][j];
                let (sn, cs) = deg.to_radians().sin_cos();
                let (cx, cy) = (px + sn * d, py - cs * d);
                c.draw(&minis[j], cx, cy + s * 0.02, w, deg, 0.28, 1.0, true);
                c.draw(&minis[j], cx, cy, w, deg, 1.0, if j == 1 { 1.0 } else { 0.85 }, false);
            }
        }
    }
    c.image()
}

/// RGBA, straight alpha, 0..1.
type Px = [f32; 4];

struct Canvas {
    n: usize,
    px: Vec<Px>,
}

impl Canvas {
    fn new(n: usize) -> Self {
        Canvas { n, px: vec![[0.0; 4]; n * n] }
    }

    /// Colour `c` over pixel (x, y), `a` of it (coverage × opacity).
    fn over(&mut self, x: usize, y: usize, c: Px, a: f32) {
        let sa = (c[3] * a).clamp(0.0, 1.0);
        if sa <= 0.0 {
            return;
        }
        let d = &mut self.px[y * self.n + x];
        let da = d[3];
        let oa = sa + da * (1.0 - sa);
        for k in 0..3 {
            d[k] = (c[k] * sa + d[k] * da * (1.0 - sa)) / oa;
        }
        d[3] = oa;
    }

    fn image(&self) -> Image {
        let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(self.n as u32, self.n as u32);
        let q = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
        for (o, p) in buf.make_mut_slice().iter_mut().zip(&self.px) {
            *o = Rgba8Pixel { r: q(p[0]), g: q(p[1]), b: q(p[2]), a: q(p[3]) };
        }
        Image::from_rgba8(buf)
    }

    /// How much of pixel (px, py) the rounded box (x, y, w, h, radius r) covers, grown by `grow`.
    fn cover(px: usize, py: usize, x: f32, y: f32, w: f32, h: f32, r: f32, grow: f32) -> f32 {
        let (hw, hh) = (w / 2.0 + grow, h / 2.0 + grow);
        let r = (r + grow).clamp(0.0, hw.min(hh));
        let (cx, cy) = (px as f32 + 0.5 - (x + w / 2.0), py as f32 + 0.5 - (y + h / 2.0));
        let (qx, qy) = (cx.abs() - (hw - r), cy.abs() - (hh - r));
        let d = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r;
        (0.5 - d).clamp(0.0, 1.0)
    }

    fn span(&self, a: f32, b: f32) -> std::ops::Range<usize> {
        (a.floor().max(0.0) as usize)..((b.ceil().max(0.0) as usize).min(self.n))
    }

    /// A rounded rectangle, antialiased.
    fn rrect(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, c: Px) {
        for py in self.span(y, y + h) {
            for px in self.span(x, x + w) {
                let a = Self::cover(px, py, x, y, w, h, r, 0.0);
                if a > 0.0 {
                    self.over(px, py, c, a);
                }
            }
        }
    }

    /// The rim of a rounded rectangle, `t` px wide, inside it.
    fn ring(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, t: f32, c: Px) {
        for py in self.span(y, y + h) {
            for px in self.span(x, x + w) {
                let a = Self::cover(px, py, x, y, w, h, r, 0.0) - Self::cover(px, py, x, y, w, h, r, -t);
                if a > 0.0 {
                    self.over(px, py, c, a);
                }
            }
        }
    }

    /// `src` drawn `size` px square (its aspect kept), centred on (cx, cy), turned `deg` degrees
    /// clockwise, `alpha` of it, its colours times `bright`; `shadow`: its shape in black. Four
    /// samples a pixel: the icons shrink a lot here.
    #[allow(clippy::too_many_arguments)]
    fn draw(&mut self, src: &Src, cx: f32, cy: f32, size: f32, deg: f32, alpha: f32, bright: f32, shadow: bool) {
        if size <= 0.0 {
            return;
        }
        let (sn, cs) = deg.to_radians().sin_cos();
        let half = size / 2.0 * (sn.abs() + cs.abs()) + 1.0;
        let k = src.w.max(src.h) as f32 / size; // source px per canvas px
        let (ox, oy) = (src.w as f32 / 2.0, src.h as f32 / 2.0);
        for py in self.span(cy - half, cy + half) {
            for px in self.span(cx - half, cx + half) {
                let mut acc = [0.0f32; 4];
                for (sx, sy) in [(0.25, 0.25), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)] {
                    let (dx, dy) = (px as f32 + sx - cx, py as f32 + sy - cy);
                    // Back through the turn into the icon's own axes.
                    let (u, v) = (dx * cs + dy * sn, -dx * sn + dy * cs);
                    let p = src.sample(u * k + ox, v * k + oy);
                    for j in 0..4 {
                        acc[j] += p[j] * 0.25;
                    }
                }
                if acc[3] <= 0.0 {
                    continue;
                }
                let c = if shadow { [0.0, 0.0, 0.0, acc[3]] } else { [acc[0] / acc[3] * bright, acc[1] / acc[3] * bright, acc[2] / acc[3] * bright, acc[3]] };
                self.over(px, py, c, alpha);
            }
        }
    }
}

/// An icon to sample from: premultiplied, 0..1.
struct Src {
    w: usize,
    h: usize,
    px: Vec<Px>,
}

impl Src {
    fn of(img: &Image) -> Option<Src> {
        let b = img.to_rgba8()?;
        let (w, h) = (b.width() as usize, b.height() as usize);
        if w == 0 || h == 0 {
            return None;
        }
        let px = b
            .as_slice()
            .iter()
            .map(|p| {
                let a = p.a as f32 / 255.0;
                [p.r as f32 / 255.0 * a, p.g as f32 / 255.0 * a, p.b as f32 / 255.0 * a, a]
            })
            .collect();
        Some(Src { w, h, px })
    }

    fn at(&self, x: i32, y: i32) -> Px {
        if x < 0 || y < 0 || x >= self.w as i32 || y >= self.h as i32 {
            return [0.0; 4];
        }
        self.px[y as usize * self.w + x as usize]
    }

    /// Bilinear, premultiplied, at source point (x, y) (pixel centres at .5).
    fn sample(&self, x: f32, y: f32) -> Px {
        let (x, y) = (x - 0.5, y - 0.5);
        let (fx0, fy0) = (x.floor(), y.floor());
        let (fx, fy) = (x - fx0, y - fy0);
        let (x0, y0) = (fx0 as i32, fy0 as i32);
        let mut o = [0.0f32; 4];
        for (dx, dy, w) in [(0, 0, (1.0 - fx) * (1.0 - fy)), (1, 0, fx * (1.0 - fy)), (0, 1, (1.0 - fx) * fy), (1, 1, fx * fy)] {
            let p = self.at(x0 + dx, y0 + dy);
            for k in 0..4 {
                o[k] += p[k] * w;
            }
        }
        o
    }

    /// Without its see-through edges: a picture with room around it (an emoji, drawn low in its
    /// square by the font) fills and centres like one without.
    fn trimmed(self) -> Src {
        let ink = |i: usize| self.px[i][3] > 0.01;
        let rows: Vec<usize> = (0..self.h).filter(|&y| (0..self.w).any(|x| ink(y * self.w + x))).collect();
        let cols: Vec<usize> = (0..self.w).filter(|&x| (0..self.h).any(|y| ink(y * self.w + x))).collect();
        let (Some(&y0), Some(&y1), Some(&x0), Some(&x1)) = (rows.first(), rows.last(), cols.first(), cols.last()) else { return self };
        let (w, h) = (x1 - x0 + 1, y1 - y0 + 1);
        let px = (y0..=y1).flat_map(|y| self.px[y * self.w + x0..y * self.w + x1 + 1].to_vec()).collect();
        Src { w, h, px }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(n: u32, r: u8) -> Image {
        let mut b = SharedPixelBuffer::<Rgba8Pixel>::new(n, n);
        for p in b.make_mut_slice() {
            *p = Rgba8Pixel { r, g: 0, b: 0, a: 255 };
        }
        Image::from_rgba8(b)
    }

    #[test]
    fn faces_have_the_size_asked_and_something_in_them() {
        let minis = [solid(32, 255), solid(48, 128), solid(16, 64), solid(64, 32), solid(8, 1)];
        for look in [Look::Grid, Look::Stack, Look::Fan, Look::Icon] {
            for k in [0, 1, 2, 3, 5] {
                let img = compose(&Face { look, minis: &minis[..k], icon: None, tint: Color::from_rgb_u8(10, 200, 30) }, 40);
                let b = img.to_rgba8().unwrap();
                assert_eq!((b.width(), b.height()), (40, 40));
                assert!(b.as_slice().iter().any(|p| p.a > 0), "{look:?} with {k} apps is empty");
            }
        }
    }

    #[test]
    fn grid_puts_the_first_app_top_left() {
        let minis = [solid(32, 255), solid(32, 10)];
        let b = compose(&Face { look: Look::Grid, minis: &minis, icon: None, tint: Color::from_argb_u8(0, 0, 0, 0) }, 64).to_rgba8().unwrap();
        let p = b.as_slice()[20 * 64 + 20]; // inside the first cell
        assert!(p.r > 200 && p.a > 200);
    }

    #[test]
    fn look_names() {
        assert_eq!(Look::parse("fan"), Look::Fan);
        assert_eq!(Look::parse("whatever"), Look::Grid);
    }
}
