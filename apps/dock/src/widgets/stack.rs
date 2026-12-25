//! Cards down a vertical bar (`position` left or right). A card's own view lays it out sideways,
//! too wide for a bar at the left or right edge: there the registry draws each one instead as a
//! column of cells as wide as the bar (ui/widgets/stack.slint), each a picture (a ring, an icon,
//! the tray's glyph) over a short text, the way Windows 10's vertical taskbar stacks its clock.
//! The details stay in the card's panel, which opens beside the bar.
//!
//! The cells come from the data the card's own view gets (each type documents it at the top of
//! its .slint file), so a type needs nothing of its own here, only its line in [`cells`]. Media
//! keeps its own view (its cover alone, as narrow as the bar: media/mod.rs), and so does Privacy
//! (its glyphs in the column's width: privacy.rs), each
//! narrowing itself from `widgets::column`; so do a command that wrote nothing (its icon alone)
//! and a type this doesn't know (`Registry::row`).
//!
//!   card (kind "stack"): s = per cell [text, sub text, text on the picture]
//!     n = [cells, sub text px, then per cell (`CELL` each): look, y, h, picture px, value, tint,
//!          a, b, c, text y (-1: none), text px, sub y (-1: none), dim (0/1), text tint, d, e]
//!     look: 0 text only, 1 ring (value 0..100, a: its text's px), 2 the tray's glyph (img;
//!           a its size, b aspect, c text on it (0/1), d / e that text box's left / width),
//!           3 weather (a kind, b day, c mono), 4 sun, 5 calendar (a state, value progress 0..1
//!           or -1), 6 device (a kind)
//!     tint: -1 the accent, -2 the text colour, else 0xRRGGBB
use super::{HOSTED, WData, data, text_w};
use slint::Model;

/// Numbers per cell.
pub const CELL: usize = 16;
/// Room above the first cell and below the last, and between two.
const PAD: f32 = 6.0;
const GAP: f32 = 6.0;
const ACCENT: f32 = -1.0;
const FG: f32 = -2.0;
const RED: f32 = 0xff5a5f as f32;
const GREEN: f32 = 0x4cd277 as f32;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Pic {
    None,
    Ring { value: f32, tint: f32 },
    Tray { size: f32, aspect: f32, inside: bool, l: f32, w: f32 },
    Weather { kind: f32, day: bool, mono: bool },
    Sun,
    Calendar { state: f32, progress: f32 },
    Device { kind: f32 },
}

#[derive(Clone, Debug)]
struct Cell {
    pic: Pic,
    /// Under the picture (the cell itself without one), bold.
    text: String,
    /// Under that, dimmer and smaller.
    sub: String,
    /// On the picture: a ring's number, the tray glyph's own text (the battery's percentage).
    on: String,
    tint: f32,
    dim: bool,
}

impl Cell {
    fn new(pic: Pic) -> Cell {
        Cell { pic, text: String::new(), sub: String::new(), on: String::new(), tint: FG, dim: false }
    }

    fn text(mut self, t: &str) -> Cell {
        self.text = t.trim().to_owned();
        self
    }

    fn sub(mut self, t: &str) -> Cell {
        self.sub = t.trim().to_owned();
        self
    }

    fn on(mut self, t: &str) -> Cell {
        self.on = t.trim().to_owned();
        self
    }

    fn tint(mut self, t: f32) -> Cell {
        self.tint = t;
        self
    }

    fn dim(mut self, on: bool) -> Cell {
        self.dim = on;
        self
    }
}

fn num(d: &WData, i: usize) -> f32 {
    d.n.row_data(i).unwrap_or(0.0)
}

fn txt(d: &WData, i: usize) -> String {
    d.s.row_data(i).map(|x| x.to_string()).unwrap_or_default()
}

/// A number without its unit sign, to sit inside a ring ("92%" → "92").
fn bare(v: &str) -> String {
    v.trim().trim_end_matches('%').trim().to_owned()
}

/// system.slint's colour codes (0 accent, 1 amber, 2 red, 3 green, 4 none, >= 8 a custom colour
/// as 8 + rgb / 2) as a tint here.
fn sys_tint(c: f32) -> f32 {
    match c {
        c if c < 0.5 => ACCENT,
        c if c < 1.5 => 0xf5b301 as f32,
        c if c < 2.5 => RED,
        c if c < 3.5 => GREEN,
        c if c < 7.5 => FG,
        c => ((c - 8.0) * 2.0).round(),
    }
}

/// Card `kind`'s cells from its view's data `d`; None: a type drawn as itself.
fn cells(kind: &str, d: &WData) -> Option<Vec<Cell>> {
    let c = match kind {
        // s = [time, date, zone label, zone time]; n[0] what (0 time, 1 both, 2 date), n[2] a
        // second zone's column (0: none).
        "clock" => {
            let show = num(d, 0).round();
            let (time, date) = (txt(d, 0), txt(d, 1));
            let main = if show == 2.0 { &date } else { &time };
            let mut c = vec![Cell::new(Pic::None).text(main).sub(if show == 1.0 { &date } else { "" })];
            if num(d, 2) > 0.0 {
                c.push(Cell::new(Pic::None).text(&txt(d, 3)).sub(&txt(d, 2)));
            }
            c
        }
        // The calendar tile, then when: "in 12 min", "Free" (s by layout n[9], state n[5]).
        "agenda" => {
            let state = num(d, 5).round();
            let (a, b) = (txt(d, 0), txt(d, 1));
            let when = match (state as i32, num(d, 9).round() as i32) {
                (0, _) => a.split(" · ").next().unwrap_or("").to_owned(),
                (_, 1) => a.rsplit(" · ").next().unwrap_or("").to_owned(),
                (_, 2) => a,
                _ => b,
            };
            let pic = if num(d, 0) > 0.0 { Pic::Calendar { state, progress: num(d, 6) } } else { Pic::None };
            vec![Cell::new(pic).text(&when).tint(if state == 2.0 { ACCENT } else { FG }).dim(state == 4.0)]
        }
        // Per provider its first meter as a ring with the number in it, the name under it.
        "ai" => {
            let cnt = num(d, 1).max(0.0) as usize;
            if cnt == 0 {
                return Some(vec![Cell::new(Pic::None).text("AI").dim(true)]);
            }
            (0..cnt)
                .map(|i| {
                    let b = 4 + i * 15;
                    let name = txt(d, 7 * i + 6);
                    let name = name.split_whitespace().next().unwrap_or("").to_owned();
                    let (shown, value) = (num(d, b + 2), txt(d, 7 * i + 1));
                    let bad = num(d, b + 10) > 0.0;
                    if shown < 0.0 {
                        Cell::new(Pic::None).text(&value).sub(&name).dim(bad)
                    } else {
                        Cell::new(Pic::Ring { value: shown, tint: num(d, b + 12) }).on(&bare(&value)).sub(&name).dim(bad)
                    }
                })
                .collect()
        }
        // Every metric as a ring (its value, its colour), its label under it, whatever the format.
        "system" => {
            let idle = num(d, 4) > 0.5;
            (0..num(d, 1).max(0.0) as usize)
                .map(|i| {
                    let o = 10 + 9 * i;
                    Cell::new(Pic::Ring { value: num(d, o), tint: sys_tint(num(d, o + 1)) }).on(&bare(&txt(d, 4 * i + 1))).sub(&txt(d, 4 * i)).dim(idle)
                })
                .collect()
        }
        // The icon over the temperature (its first line when both are off).
        "weather" => {
            let pic = if num(d, 0) > 0.5 { Pic::Weather { kind: num(d, 2), day: num(d, 3) > 0.5, mono: num(d, 9) > 0.5 } } else { Pic::None };
            let temp = if num(d, 6) > 0.0 { txt(d, 0) } else { String::new() };
            let text = if temp.is_empty() && pic == Pic::None { txt(d, 1) } else { temp };
            vec![Cell::new(pic).text(&text).dim(num(d, 8) > 0.5)]
        }
        // Nothing written: its icon alone, its own view (as narrow as the bar), or a red "!" when
        // it failed (its own view would be the icon and the mark, too wide).
        "command" if txt(d, 0).is_empty() && num(d, 9) > 0.0 => vec![Cell::new(Pic::None).text("!").tint(RED)],
        "command" if txt(d, 0).is_empty() => return None,
        // The command's text (dimmed while a placeholder): red when it failed, else its JSON colour.
        "command" => vec![Cell::new(Pic::None).text(&txt(d, 0)).tint(if num(d, 9) > 0.0 { RED } else if num(d, 5) > 0.5 { num(d, 6) * 65536.0 + num(d, 7) * 256.0 + num(d, 8) } else { FG }).dim(num(d, 4) > 0.5)],
        "display" => vec![Cell::new(Pic::Sun).text(&if num(d, 3) >= 0.0 { txt(d, 0) } else { String::new() }).dim(num(d, 4) < 0.0)],
        // Per device its glyph over its charge: red when low, green while charging.
        "peripherals" => (0..num(d, 3).max(0.0) as usize)
            .map(|i| {
                let b = 4 + 5 * i;
                let tint = if num(d, b + 3) > 0.5 { RED } else if num(d, b + 4) > 0.5 { GREEN } else { FG };
                Cell::new(Pic::Device { kind: num(d, b) }).text(&if num(d, b + 2) >= 0.0 { txt(d, i) } else { String::new() }).tint(tint)
            })
            .collect(),
        // A tray icon taken out onto the bar (widgets/sysicon.slint): its glyph, its text under it
        // (or on it: the battery's percentage, the bell's count).
        k if HOSTED.iter().any(|&(_, t)| t == k) => {
            let (label, inside) = (txt(d, 0), num(d, 2) > 0.5);
            let pic = Pic::Tray { size: num(d, 0), aspect: num(d, 1), inside, l: num(d, 4), w: num(d, 5) };
            vec![if inside { Cell::new(pic).on(&label) } else { Cell::new(pic).text(&label) }]
        }
        // Media, privacy: their own view, made narrow by themselves (see the top).
        _ => return None,
    };
    Some(c)
}

/// `text` in lines at most `w` wide (`px`, `weight`), broken between words: at most `max` lines,
/// a word too long and the last line when more would follow cut short with "…".
fn wrap(text: &str, px: f32, weight: i32, w: f32, max: usize) -> Vec<String> {
    let fits = |t: &str| text_w(t, px, weight) <= w;
    let mut lines: Vec<String> = Vec::new();
    let mut cur = String::new();
    for word in text.split_whitespace() {
        let next = if cur.is_empty() { word.to_owned() } else { format!("{cur} {word}") };
        if fits(next.as_str()) {
            cur = next;
            continue;
        }
        if !cur.is_empty() {
            lines.push(std::mem::take(&mut cur));
        }
        cur = word.to_owned();
    }
    if !cur.is_empty() {
        lines.push(cur);
    }
    let more = lines.len() > max;
    lines.truncate(max);
    let last = lines.len().saturating_sub(1);
    for (i, l) in lines.iter_mut().enumerate() {
        let cut_short = more && i == last;
        if cut_short || !fits(l.as_str()) {
            *l = cut(l.as_str(), cut_short, &fits);
        }
    }
    lines
}

/// The longest start of `t` that fits with "…" after it (`t` itself when it fits and `always` is false).
fn cut(t: &str, always: bool, fits: &dyn Fn(&str) -> bool) -> String {
    if !always && fits(t) {
        return t.to_owned();
    }
    let chars: Vec<char> = t.chars().collect();
    for n in (1..=chars.len()).rev() {
        let s = format!("{}…", chars[..n].iter().collect::<String>().trim_end());
        if fits(s.as_str()) {
            return s;
        }
    }
    "…".to_owned()
}

/// Line height for text `px` high.
fn line(px: f32) -> f32 {
    (px * 1.3).round()
}

/// Card `d` (its kind set) down a vertical bar: a column `col` px wide, for a bar whose widgets
/// scale from `icon` (widgets::scale). `d` itself when its type keeps its own view or it shows
/// nothing.
pub fn column(d: WData, col: f32, icon: f32) -> WData {
    if d.w <= 0.0 {
        return d;
    }
    let Some(cells) = cells(d.kind.as_str(), &d) else { return d };
    let tf = super::text_px(icon); // a text-only cell's text (the clock's time)
    let sf = (tf - 2.0).max(9.0); // under a picture, and every sub text
    let ring = (col - 4.0).min(icon * 0.9).max(18.0);
    let glyph = (icon * 0.55).round().clamp(16.0, 24.0);
    let tile = (icon * 0.62).round().clamp(18.0, 28.0);
    let mut n = vec![cells.len() as f32, sf];
    let mut s: Vec<String> = Vec::new();
    let mut y = PAD;
    for c in &cells {
        let (look, px, a, b, cc, dd, ee) = match c.pic {
            Pic::None => (0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0),
            Pic::Ring { .. } => (1.0, ring, (ring * 0.3).clamp(8.0, 12.0), 0.0, 0.0, 0.0, 0.0),
            Pic::Tray { size, aspect, inside, l, w } => (2.0, size.max(16.0) + 8.0, size, aspect, inside as u8 as f32, l, w),
            Pic::Weather { kind, day, mono } => (3.0, glyph, kind, day as u8 as f32, mono as u8 as f32, 0.0, 0.0),
            Pic::Sun => (4.0, glyph, 0.0, 0.0, 0.0, 0.0, 0.0),
            Pic::Calendar { state, .. } => (5.0, tile, state, 0.0, 0.0, 0.0, 0.0),
            Pic::Device { kind } => (6.0, glyph, kind, 0.0, 0.0, 0.0, 0.0),
        };
        let value = match c.pic {
            Pic::Ring { value, .. } => value,
            Pic::Calendar { progress, .. } => progress,
            _ => 0.0,
        };
        let tint = match c.pic {
            Pic::Ring { tint, .. } => tint,
            _ => FG,
        };
        // A ring's number that doesn't fit in it goes under it, as its text.
        let (mut text, mut on) = (c.text.clone(), c.on.clone());
        if let Pic::Ring { .. } = c.pic {
            let inner = ring - 2.0 * (ring * 0.12).max(2.5) - 4.0;
            if !on.is_empty() && text_w(&on, a, 600) > inner {
                text = std::mem::take(&mut on);
            }
        }
        let tp = if c.pic == Pic::None { tf } else { sf };
        let lines = if text.is_empty() { Vec::new() } else { wrap(&text, tp, 600, col, 3) };
        let subs = if c.sub.is_empty() { Vec::new() } else { wrap(&c.sub, sf, 400, col, 2) };
        let mut h = px;
        let ty = if lines.is_empty() {
            -1.0
        } else {
            h += if px > 0.0 { 2.0 } else { 0.0 };
            let at = h;
            h += lines.len() as f32 * line(tp);
            at
        };
        let sy = if subs.is_empty() {
            -1.0
        } else {
            let at = h;
            h += subs.len() as f32 * line(sf);
            at
        };
        n.extend([look, y, h, px, value, tint, a, b, cc, ty, tp, sy, c.dim as u8 as f32, c.tint, dd, ee]);
        s.extend([lines.join("\n"), subs.join("\n"), on]);
        y += h + GAP;
    }
    debug_assert_eq!(n.len(), 2 + cells.len() * CELL);
    let total = if cells.is_empty() { 0.0 } else { y - GAP + PAD };
    let refs: Vec<&str> = s.iter().map(String::as_str).collect();
    let mut out = data(total, &refs, &n);
    out.kind = "stack".into();
    out.img = d.img;
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_colours() {
        assert_eq!(sys_tint(0.0), ACCENT);
        assert_eq!(sys_tint(2.0), RED);
        assert_eq!(sys_tint(4.0), FG);
        assert_eq!(sys_tint(8.0 + 0x123456 as f32 / 2.0), 0x123456 as f32);
    }

    #[test]
    fn numbers_lose_their_sign() {
        assert_eq!(bare("92%"), "92");
        assert_eq!(bare(" 7 % "), "7");
        assert_eq!(bare("1.2 MB/s"), "1.2 MB/s");
    }
}
