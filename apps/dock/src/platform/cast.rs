//! A panel pouring out of its island (popups/pour.rs), frame by frame without Slint: it draws what's
//! in the panel once, where it ends up, and again only what changes in it; each frame lays that over
//! the shape as it is then. Drawing all of it again every frame (icons, text, the blur) took longer
//! than a 240 Hz display's frame.
use super::Bgra;
use windows::Win32::Foundation::RECT;

/// The panel in one frame (window px).
#[derive(Clone, PartialEq)]
pub struct Cast {
    /// Its outline, all round. Every row of it is one stretch.
    pub line: Vec<(f32, f32)>,
    pub bg: slint::Color,
    /// What's in it shows inside this...
    pub cut: RECT,
    /// ...this much (0 to 1), this far below its place, this blurred (px).
    pub reveal: f32,
    pub rise: f32,
    pub blur: f32,
}

/// The edge's white, of 255: the panels' (fluent.slint `Fl.edge`).
const EDGE: f32 = 23.0;
/// Lines a row is measured in: the outline's smoothness up and down.
const SUB: usize = 8;
/// The blurred copy is this many times smaller.
const S: usize = 4;
/// From this many px on, a frame is drawn on several cores.
const SHARED: usize = 200_000;

type Span = (f32, f32);
const NONE: Span = (f32::MAX, f32::MIN);

/// What Slint draws of a panel, and what it takes to lay it on the window.
#[derive(Default)]
pub(super) struct Caster {
    /// What's in the panel, in place: as big as the window.
    pub(super) under: Vec<Bgra>,
    /// The same, `S` times smaller (made when something blurs), and whether it's still that.
    small: Vec<[f32; 4]>,
    small_ok: bool,
    soft: Vec<[u16; 4]>,
    tmp: Vec<[f32; 4]>,
    /// The outline and a pixel inside it, `SUB` lines a row.
    out: Vec<Span>,
    inn: Vec<Span>,
    last: Option<(Cast, RECT)>,
}

fn union(a: RECT, b: RECT) -> RECT {
    RECT { left: a.left.min(b.left), top: a.top.min(b.top), right: a.right.max(b.right), bottom: a.bottom.max(b.bottom) }
}

/// `a / 255`, rounded.
fn d255(a: u16) -> u16 {
    let a = a + 128;
    (a + (a >> 8)) >> 8
}

fn px(p: Bgra) -> [u16; 4] {
    [p.b as u16, p.g as u16, p.r as u16, p.a as u16]
}

impl Caster {
    /// For a window of `n` px.
    pub(super) fn new(n: usize) -> Self {
        Caster { under: vec![Bgra { b: 0, g: 0, r: 0, a: 0 }; n], ..Default::default() }
    }

    /// `c` onto `buf` (`w` x `h`), `fresh`: which has nothing of it yet; `drawn`: Slint changed this of
    /// `under`. What changed of `buf` (None: nothing).
    pub(super) fn cast(&mut self, buf: &mut [Bgra], (w, h): (usize, usize), c: &Cast, fresh: bool, drawn: Option<RECT>) -> Option<RECT> {
        self.small_ok &= drawn.is_none();
        let still = !fresh && self.last.as_ref().is_some_and(|l| l.0 == *c);
        let rise = c.rise.round() as i32;
        let area = if still {
            // Only what's in it changed: those rows.
            let r = drawn?;
            RECT { top: r.top + rise, bottom: r.bottom + rise, ..r }
        } else {
            self.spans(c, h);
            let bounds = c.line.iter().fold(RECT { left: i32::MAX, top: i32::MAX, right: 0, bottom: 0 }, |r, p| union(r, RECT { left: p.0.floor() as i32, top: p.1.floor() as i32, right: p.0.ceil() as i32, bottom: p.1.ceil() as i32 }));
            let was = self.last.replace((c.clone(), bounds)).filter(|_| !fresh);
            was.map_or(bounds, |l| union(l.1, bounds))
        };
        let area = RECT { left: area.left.max(0), top: area.top.max(0), right: area.right.min(w as i32), bottom: area.bottom.min(h as i32) };
        if area.left >= area.right || area.top >= area.bottom {
            return None;
        }
        let bg = [c.bg.blue(), c.bg.green(), c.bg.red(), 255].map(|v| d255(v as u16 * c.bg.alpha() as u16));
        let glass = Bgra { b: bg[0] as u8, g: bg[1] as u8, r: bg[2] as u8, a: bg[3] as u8 };
        let reveal = (c.reveal.clamp(0.0, 1.0) * 255.0).round() as u16;
        // Blurred less than the small copy is, it's between that and the sharp one.
        let soft = if c.blur < 1.0 { 0.0 } else { (c.blur / S as f32).min(1.0) };
        if soft > 0.0 && reveal > 0 {
            self.blur((w, h), c.blur, bg, reveal);
        } else if soft == 0.0 {
            (self.small, self.soft, self.tmp, self.small_ok) = (Vec::new(), Vec::new(), Vec::new(), false);
        }
        let soft = (soft * 256.0) as u16;
        let sw = w.div_ceil(S);
        let sh = h.div_ceil(S);
        let (al, ar) = (area.left as usize, area.right as usize);
        let (under, small, out, inn) = (&self.under[..], &self.soft[..], &self.out[..], &self.inn[..]);
        // The rows from `from` on. Each is on its own: a big panel's are shared out, a quarter to each
        // core, or a frame of it took longer than a 240 Hz display's.
        let rows = |from: usize, band: &mut [Bgra]| {
            let mut line = vec![[0u16; 4]; if soft > 0 { sw + 1 } else { 0 }];
            let mut wide = vec![[0u8; 4 * S]; line.len()];
            for (y, row) in (from..).zip(band.chunks_mut(w)) {
                let (out, inn) = (&out[y * SUB..][..SUB], &inn[y * SUB..][..SUB]);
                let (lo, hi) = out.iter().fold(NONE, |a, s| (a.0.min(s.0), a.1.max(s.1)));
                if lo >= hi {
                    row[al..ar].fill(Bgra { b: 0, g: 0, r: 0, a: 0 });
                    continue;
                }
                let (lo, hi) = (lo.floor().max(0.0) as usize, (hi.ceil().max(0.0) as usize).min(w));
                // All of the pixel is inside from `a` to `b`.
                let (a, b) = inn.iter().fold((0.0f32, f32::MAX), |a, s| (a.0.max(s.0), a.1.min(s.1)));
                let (a, b) = if a < b { ((a.ceil() as usize).clamp(lo, hi), (b.floor().max(0.0) as usize).clamp(lo, hi)) } else { (hi, hi) };
                let (a, b) = if a < b { (a, b) } else { (hi, hi) };
                // (Where nothing changed stays as it is.)
                let (x0, x1) = (lo.max(al), hi.min(ar));
                row[al..x0.clamp(al, ar)].fill(Bgra { b: 0, g: 0, r: 0, a: 0 });
                row[x1.clamp(al, ar)..ar].fill(Bgra { b: 0, g: 0, r: 0, a: 0 });
                if x0 >= x1 {
                    continue;
                }
                row[x0..x1].fill(glass);
                let sy = y as i32 - rise;
                if reveal > 0 && (y as i32) >= c.cut.top && (y as i32) < c.cut.bottom && sy >= 0 && sy < h as i32 {
                    let sy = sy as usize;
                    let dst = &mut row[x0..x1];
                    if soft < 256 {
                        lay(dst, &under[sy * w + x0..][..x1 - x0], reveal);
                    }
                    if soft > 0 {
                        // Between the small copy's rows, then along them.
                        let at = ((2 * sy + 1) as i32 - S as i32).max(0) as usize;
                        let (r, f) = ((at / (2 * S)).min(sh - 1), (at % (2 * S)) as u16);
                        let (up, down) = (&small[r * sw..][..sw], &small[(r + 1).min(sh - 1) * sw..][..sw]);
                        let of = 2 * S as u16;
                        for ((l, u), d) in line.iter_mut().zip(up).zip(down) {
                            *l = std::array::from_fn(|i| (u[i] * (of - f) + d[i] * f) >> 3);
                        }
                        line[sw] = line[sw - 1];
                        spread(&line, &mut wide);
                        // The first of them is `S / 2` px in (nothing reaches the window's very edge).
                        if let Some(dst) = dst.get_mut((S / 2).saturating_sub(x0)..) {
                            mix(dst, &wide.as_flattened()[4 * x0.saturating_sub(S / 2)..], soft);
                        }
                    }
                }
                // The edge: how much of the pixel is in it, and how much of that is the line round it.
                for x in (x0..x1.min(a)).chain(b.max(x0)..x1) {
                    let within = |s: &[Span]| s.iter().map(|s| (s.1.min(x as f32 + 1.0) - s.0.max(x as f32)).clamp(0.0, 1.0)).sum::<f32>() / SUB as f32;
                    let (o, i) = (within(out), within(inn));
                    let p = row[x];
                    let e = (o - i).max(0.0) * EDGE;
                    let f = |v: u8, s: f32| (v as f32 * o * (1.0 - e / 255.0) + s).round().min(255.0) as u8;
                    row[x] = Bgra { b: f(p.b, e), g: f(p.g, e), r: f(p.r, e), a: f(p.a, e) };
                }
            }
        };
        let (from, high) = (area.top as usize, (area.bottom - area.top) as usize);
        let each = if high * (ar - al) < SHARED { high } else { high.div_ceil(4) };
        let mut bands = buf[from * w..][..high * w].chunks_mut(each * w).enumerate().map(|(i, b)| (from + i * each, b));
        let first = bands.next();
        std::thread::scope(|s| {
            bands.for_each(|(y, b)| _ = s.spawn(move || rows(y, b)));
            first.into_iter().for_each(|(y, b)| rows(y, b));
        });
        Some(area)
    }

    /// `out` and `inn` for `c`, in a window `h` tall.
    fn spans(&mut self, c: &Cast, h: usize) {
        let n = h * SUB;
        self.out.clear();
        self.out.resize(n, NONE);
        for (i, &p) in c.line.iter().enumerate() {
            let q = c.line[(i + 1) % c.line.len()];
            let (p, q) = if p.1 <= q.1 { (p, q) } else { (q, p) };
            // The lines that cross it, each at the middle of its part of the row.
            let at = |y: f32| (y * SUB as f32 - 0.5).ceil().max(0.0) as usize;
            for j in at(p.1)..at(q.1).min(n) {
                let x = p.0 + (q.0 - p.0) * ((j as f32 + 0.5) / SUB as f32 - p.1) / (q.1 - p.1);
                let s = &mut self.out[j];
                *s = (s.0.min(x), s.1.max(x));
            }
        }
        // A pixel in: the furthest in of a round pen's reach, up and down.
        self.inn.clear();
        self.inn.resize(n, NONE);
        let pen: Vec<(isize, f32)> = (-(SUB as isize)..=SUB as isize).step_by(SUB / 4).map(|d| (d, (1.0 - (d as f32 / SUB as f32).powi(2)).sqrt())).collect();
        for j in 0..n {
            if self.out[j].0 >= self.out[j].1 {
                continue;
            }
            let s = pen.iter().fold((f32::MIN, f32::MAX), |s, &(d, by)| {
                let o = usize::try_from(j as isize + d).ok().and_then(|k| self.out.get(k)).copied().unwrap_or(NONE);
                (s.0.max(o.0 + by), s.1.min(o.1 - by))
            });
            if s.0 < s.1 {
                self.inn[j] = s;
            }
        }
    }

    /// `soft`: what's in the panel over its glass, `reveal` of it, blurred by `r` px, `S` times smaller.
    fn blur(&mut self, (w, h): (usize, usize), r: f32, bg: [u16; 4], reveal: u16) {
        let (sw, sh) = (w.div_ceil(S), h.div_ceil(S));
        if !std::mem::replace(&mut self.small_ok, true) {
            self.small.clear();
            self.small.resize(sw * sh, [0.0; 4]);
            for sy in 0..sh {
                let mut sums = vec![[0u16; 4]; sw];
                for y in sy * S..(sy * S + S).min(h) {
                    for (s, four) in sums.iter_mut().zip(self.under[y * w..][..w].chunks(S)) {
                        for p in four.iter().filter(|p| p.a > 0) {
                            let p = px(*p);
                            *s = std::array::from_fn(|i| s[i] + p[i]);
                        }
                    }
                }
                for (o, s) in self.small[sy * sw..][..sw].iter_mut().zip(sums) {
                    *o = s.map(|v| v as f32 / (S * S) as f32);
                }
            }
        }
        // A box as wide as it's blurred, its ends in part.
        let r = r / S as f32;
        let (n, f) = (r as usize, r.fract());
        let k = 1.0 / (2.0 * r + 1.0);
        let add = |a: &mut [f32; 4], b: [f32; 4], m: f32| (0..4).for_each(|i| a[i] += b[i] * m);
        self.tmp.clear();
        self.tmp.resize(sw * sh, [0.0; 4]);
        for (o, s) in self.tmp.chunks_mut(sw).zip(self.small.chunks(sw)) {
            let at = |x: isize| if x < 0 || x >= sw as isize { [0.0; 4] } else { s[x as usize] };
            let n = n as isize;
            let mut sum = [0.0; 4];
            (0..=n).for_each(|x| add(&mut sum, at(x), 1.0));
            for (x, o) in o.iter_mut().enumerate() {
                let x = x as isize;
                *o = sum;
                add(o, at(x - n - 1), f);
                add(o, at(x + n + 1), f);
                add(&mut sum, at(x + n + 1), 1.0);
                add(&mut sum, at(x - n), -1.0);
            }
        }
        self.soft.clear();
        self.soft.resize(sw * sh, [0; 4]);
        let none = vec![[0.0f32; 4]; sw];
        let at = |y: isize| if y < 0 || y >= sh as isize { &none[..] } else { &self.tmp[y as usize * sw..][..sw] };
        let mut sums = none.clone();
        let n = n as isize;
        for y in 0..=n {
            sums.iter_mut().zip(at(y)).for_each(|(s, p)| add(s, *p, 1.0));
        }
        let show = reveal as f32 / 255.0;
        let bg = bg.map(|v| v as f32);
        for (y, o) in self.soft.chunks_mut(sw).enumerate() {
            let y = y as isize;
            let (past, next, old) = (at(y - n - 1), at(y + n + 1), at(y - n));
            for x in 0..sw {
                let mut v = sums[x];
                add(&mut v, past[x], f);
                add(&mut v, next[x], f);
                let v = v.map(|v| v * k * k * show);
                let left = 1.0 - v[3] / 255.0;
                // 16 times as much, for what's between two of them.
                o[x] = std::array::from_fn(|i| ((v[i] + bg[i] * left) * 16.0 + 0.5) as u16);
                add(&mut sums[x], next[x], 1.0);
                add(&mut sums[x], old[x], -1.0);
            }
        }
    }
}

/// `src` over `dst`, `reveal` (of 255) of it. (Four at a time: most are all there or nothing.)
fn lay(dst: &mut [Bgra], src: &[Bgra], reveal: u16) {
    for (d, s) in dst.chunks_mut(4).zip(src.chunks(4)) {
        if s.iter().all(|s| s.a == 0) {
            continue;
        }
        if reveal == 255 && s.iter().all(|s| s.a == 255) {
            d.copy_from_slice(s);
            continue;
        }
        for (d, s) in d.iter_mut().zip(s) {
            let s = px(*s).map(|v| d255(v * reveal));
            let left = 255 - s[3];
            let f = |d: u8, s: u16| (d255(d as u16 * left) + s) as u8;
            *d = Bgra { b: f(d.b, s[0]), g: f(d.g, s[1]), r: f(d.r, s[2]), a: f(d.a, s[3]) };
        }
    }
}

/// `line` (a pixel in `S`, 16 times as much) with those between: from the middle of one to the
/// middle of the next, for each.
fn spread(line: &[[u16; 4]], wide: &mut [[u8; 4 * S]]) {
    for (o, two) in wide.iter_mut().zip(line.windows(2)) {
        for i in 0..4 * S {
            let (f, k) = ((i / 4 * 2 + 1) as u16, i % 4);
            o[i] = ((two[0][k] * (2 * S as u16 - f) + two[1][k] * f) >> 7) as u8;
        }
    }
}

/// `soft` (of 256) of `from` (b, g, r, a) over `dst`, the rest what's there.
fn mix(dst: &mut [Bgra], from: &[u8], soft: u16) {
    let from = from.as_chunks::<4>().0;
    if soft == 256 {
        dst.iter_mut().zip(from).for_each(|(d, &[b, g, r, a])| *d = Bgra { b, g, r, a });
        return;
    }
    for (d, s) in dst.iter_mut().zip(from) {
        let f = |d: u8, s: u8| ((s as u16 * soft + d as u16 * (256 - soft)) >> 8) as u8;
        *d = Bgra { b: f(d.b, s[0]), g: f(d.g, s[1]), r: f(d.r, s[2]), a: f(d.a, s[3]) };
    }
}

#[test]
fn whats_in_it_shows_inside_the_shape() {
    let (w, h) = (80usize, 60usize);
    let at = |b: &[Bgra], x: usize, y: usize| px(b[y * w + x]);
    // A white square at 30..40 x 20..30.
    let mut c = Caster::new(0);
    c.under = (0..w * h).map(|i| if (30..40).contains(&(i % w)) && (20..30).contains(&(i / w)) { Bgra { b: 255, g: 255, r: 255, a: 255 } } else { Bgra { b: 0, g: 0, r: 0, a: 0 } }).collect();
    let mut buf = vec![Bgra { b: 0, g: 0, r: 0, a: 0 }; w * h];
    let shape = |l: f32, t: f32, r: f32, b: f32| vec![(l, t), (r, t), (r, b), (l, b)];
    let full = Cast { line: shape(10.0, 10.0, 70.0, 50.0), bg: slint::Color::from_rgb_u8(20, 20, 20), cut: RECT { left: 10, top: 10, right: 70, bottom: 50 }, reveal: 1.0, rise: 0.0, blur: 0.0 };
    let r = c.cast(&mut buf, (w, h), &full, true, None).unwrap();
    assert_eq!((r.left, r.top, r.right, r.bottom), (10, 10, 70, 50));
    assert_eq!((at(&buf, 9, 20), at(&buf, 20, 20), at(&buf, 35, 25)), ([0; 4], [20, 20, 20, 255], [255; 4]));
    // The line round it, brighter than its glass, all of it opaque.
    assert!(at(&buf, 10, 30)[0] > 35 && at(&buf, 40, 10)[0] > 35 && at(&buf, 10, 30)[3] == 255 && at(&buf, 11, 30)[0] == 20);
    // Nothing new: nothing to do. Slint drew a part of it again: those rows.
    assert!(c.cast(&mut buf, (w, h), &full, false, None).is_none());
    let part = RECT { left: 30, top: 20, right: 40, bottom: 30 };
    let r = c.cast(&mut buf, (w, h), &full, false, Some(part)).unwrap();
    assert!(r == part && at(&buf, 35, 25) == [255; 4] && at(&buf, 45, 25) == [20, 20, 20, 255]);
    // Smaller, faint and lower: where it was is empty, the square 5 px down, half of it.
    let less = Cast { line: shape(20.0, 15.5, 60.0, 50.0), reveal: 0.5, rise: 5.0, ..full.clone() };
    let r = c.cast(&mut buf, (w, h), &less, false, None).unwrap();
    assert!(r.left == 10 && at(&buf, 15, 30) == [0; 4] && at(&buf, 35, 22)[0] == 20);
    assert!((130..146).contains(&at(&buf, 35, 30)[0]) && (110..146).contains(&at(&buf, 30, 15)[3]));
    // Blurred: spread out, as opaque as it was, and as much light in all.
    let sum = |b: &[Bgra]| (0..w * h).filter(|i| (14..66).contains(&(i % w)) && (14..46).contains(&(i / w))).map(|i| b[i].r as u32 - 20).sum::<u32>() as f32;
    for blur in [2.0, 4.0, 6.5] {
        c.cast(&mut buf, (w, h), &Cast { blur, ..full.clone() }, false, None);
        assert!(at(&buf, 35, 25)[0] > 60 && at(&buf, 42, 25)[0] > 20 && at(&buf, 42, 25)[3] == 255, "{blur}");
        assert!((sum(&buf) / (235.0 * 100.0) - 1.0).abs() < 0.06, "{blur}: {}", sum(&buf));
    }
}
