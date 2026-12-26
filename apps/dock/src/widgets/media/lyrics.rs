//! The hover card's lyrics view (its button, `hover.lyrics`): the song's lyrics from LRCLIB
//! (core's media::lyrics, asked on a worker, cached on disk), timed and laid out here word by word;
//! media.slint animates each word as it's sung.
//!
//! Timing: only what the source knows. LRCLIB's word-synced songs bring each word's start: the word
//! lights from its left as it starts, in about the time it takes to say (not until the next word:
//! after it there may be a pause), hops and glows. The rest have a time per line: the whole line
//! lights at once, no guess at its words. A line stays lit until the next one starts; a long
//! instrumental gap shows three dots that fill across it.
//!
//! Words are drawn whole, never letter by letter: a letter placed on its own loses its kerning and
//! its place within the pixel, and the text reads ragged.
//!
//! Animation: Rust only says where the track is scrolled (a new line moves it, media.slint glides
//! there) and the song's time when the view was made (`base`, at the popover's `clock-at`); the
//! words then move by themselves in Slint (`animation-tick()`): no frames from here while a line
//! is sung, only a wake when the next line starts. Only the line being sung and the one before
//! (still fading) follow the clock; the rest are drawn as they stand at `base`.
use super::{Inbox, R};
use crate::widgets::text_w;
use zlagdock_core::media::lyrics::{self, Lyrics, Word};
use zlagdock_core::media::now_playing::MediaNow;
use std::time::{Duration, Instant};

/// Shown this much ahead of the song: a line that lights a bit early reads as on time.
pub(super) const LEAD: f64 = 0.15;
/// Words' weight (their size is the option, `Style::fs`); plain (untimed) lyrics are 2 px smaller
/// and lighter, all alike.
const FW: i32 = 700;
const PFW: i32 = 600;
/// The line being sung sits this far down the view.
const FOCUS: f32 = 0.4;
/// A gap this long between one line's singing and the next shows the interlude dots.
const INTERLUDE: f64 = 6.0;
/// After the wheel, the view stays where it was scrolled to for this long, then follows again.
const HOLD: Duration = Duration::from_secs(4);
/// How long a line with only its start takes to light, s.
const FADE: f64 = 0.25;

/// The view's look (the panel's options): letter size, glow 0..1 and jump (px).
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct Style {
    pub(super) fs: f32,
    pub(super) glow: f32,
    pub(super) jump: f32,
}

impl Style {
    /// Row height and the gap between lines, for letters `fs` px.
    fn rows(fs: f32) -> (f32, f32) {
        ((fs * 1.32).round(), (fs * 0.62).round())
    }
}

/// What the view shows.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum St {
    /// Not asked (the view is off, nothing plays).
    Idle,
    Loading,
    Synced,
    Plain,
    Missing,
    Instrumental,
    Failed,
}

/// One timed line: lit from `t0` until `t1` (the next line's start).
#[derive(Clone, Debug, PartialEq)]
struct SLine {
    t0: f64,
    t1: f64,
    /// (text with its trailing space, start, end) per word.
    words: Vec<(String, f64, f64)>,
    /// The source times its words (else only the line's start is known).
    timed: bool,
    /// The interlude dots (`words` is empty).
    dots: bool,
}

/// One word (or an interlude dot) placed on the track (y from the track's top, logical px), with
/// its times (s): it lights from `t0` to `f1`; its glow goes by `end`.
#[derive(Clone, Debug)]
struct Placed {
    line: usize,
    text: String,
    x: f32,
    y: f32,
    w: f32,
    t0: f64,
    f1: f64,
    end: f64,
    /// 0 a timed word, 1 a dot, 2 a plain word, 3 a word of a line that lights at once.
    kind: u8,
}

#[derive(Default)]
struct Lay {
    w: f32,
    fs: f32,
    /// Per line: top and height on the track.
    lines: Vec<(f32, f32)>,
    words: Vec<Placed>,
    total: f32,
}

pub(super) struct Lyr {
    /// The song asked for ("" none): title, artist and length.
    key: String,
    pub(super) st: St,
    inbox: Inbox<(String, Result<Lyrics, String>)>,
    sheet: Vec<SLine>,
    plain: Vec<String>,
    lay: Lay,
    /// The line being sung (-1: before the first).
    cur: isize,
    /// When the next line starts: the view scrolls to it then.
    due: Option<Instant>,
    /// The wheel scrolled the view: that offset until then.
    hold: Option<(f32, Instant)>,
    /// The next view jumps there instead of gliding (a new song, a new layout, just opened).
    pub(super) snap: bool,
    /// Offset of the last view (the glide starts there: its words must still be drawn).
    last_off: f32,
    /// The line under the pointer (-1 none).
    pub(super) hov: isize,
}

impl Lyr {
    pub(super) fn new() -> Lyr {
        Lyr { key: String::new(), st: St::Idle, inbox: Inbox::new(), sheet: Vec::new(), plain: Vec::new(), lay: Lay::default(), cur: -1, due: None, hold: None, snap: true, last_off: 0.0, hov: -1 }
    }

    /// Settings' preview (media `demo`): invented lines, timed as LRCLIB's would be; nothing asked.
    pub(super) fn demo(es: bool, duration: Option<f64>) -> Lyr {
        let lrc = if es {
            "[00:55.00]Esta es una letra de ejemplo\n[01:00.50]para ver cómo se canta\n[01:05.00]una línea tras otra\n[01:09.50]hasta llegar al final"
        } else {
            "[00:55.00]This is a sample lyric\n[01:00.50]to show how it is sung\n[01:05.00]one line after another\n[01:09.50]until the very end"
        };
        // Word by word, for the glow and the hop to show.
        let mut lines = lyrics::parse_lrc(lrc);
        for l in &mut lines {
            let timed = spread(&l.words, l.t, l.t + 3.0);
            for (w, (_, t, _)) in l.words.iter_mut().zip(timed) {
                w.t = Some(t);
            }
        }
        Lyr { st: St::Synced, sheet: sheet(&lines, duration), ..Lyr::new() }
    }

    pub(super) fn next_wake(&self) -> Option<Instant> {
        [self.inbox.due(), self.due, self.hold.map(|h| h.1)].into_iter().flatten().min()
    }

    /// Ask for song `m`'s lyrics if they aren't the ones held (a worker; the answer comes to `on_wake`).
    pub(super) fn ask(&mut self, m: &MediaNow) {
        let key = format!("{}\u{1}{}\u{1}{}", m.title, m.artist, m.duration.map_or(0, |d| d.round() as i64));
        if key == self.key {
            return;
        }
        self.key = key.clone();
        self.st = St::Loading;
        (self.sheet, self.plain, self.lay, self.cur, self.due, self.hold, self.snap) = (Vec::new(), Vec::new(), Lay::default(), -1, None, None, true);
        let (inbox, title, artist, album, dur) = (self.inbox.clone(), m.title.clone(), m.artist.clone(), m.album.clone(), m.duration);
        // ponytail: a thread per song, only while the lyrics view is on.
        std::thread::spawn(move || inbox.put((key, lyrics::find(&title, &artist, &album, dur))));
    }

    /// The answer came, the line changed or the wheel's hold ended. True: the view changed.
    pub(super) fn on_wake(&mut self, pos: Option<f64>, playing: bool, duration: Option<f64>) -> bool {
        let mut changed = false;
        if let Some((key, r)) = self.inbox.take()
            && key == self.key
        {
            self.st = match r {
                Ok(Lyrics::Synced(l)) => {
                    self.sheet = sheet(&l, duration);
                    St::Synced
                }
                Ok(Lyrics::Plain(p)) => {
                    self.plain = p;
                    St::Plain
                }
                Ok(Lyrics::Instrumental) => St::Instrumental,
                Ok(Lyrics::Missing) => St::Missing,
                Err(_) => St::Failed,
            };
            self.lay = Lay::default();
            self.snap = true;
            changed = true;
        }
        if self.hold.is_some_and(|h| h.1 <= Instant::now()) {
            self.hold = None;
            changed = true;
        }
        changed | self.retime(pos, playing)
    }

    /// Which line is sung at `pos` (+ the lead), and when the next starts. True: another line.
    pub(super) fn retime(&mut self, pos: Option<f64>, playing: bool) -> bool {
        let Some(p) = pos.map(|p| p + LEAD).filter(|_| self.st == St::Synced) else {
            self.due = None;
            return false;
        };
        let cur = self.sheet.iter().rposition(|l| l.t0 <= p).map_or(-1, |i| i as isize);
        let changed = cur != self.cur;
        self.cur = cur;
        self.due = self.sheet.get((cur + 1) as usize).filter(|_| playing).map(|l| Instant::now() + Duration::from_secs_f64((l.t0 - p).max(0.0) + 0.005));
        changed
    }

    /// Forget the song (nothing plays, the view was turned off): asked again next time.
    pub(super) fn reset(&mut self) {
        self.key.clear();
        self.st = St::Idle;
        (self.sheet, self.plain, self.lay, self.cur, self.due, self.hold, self.snap) = (Vec::new(), Vec::new(), Lay::default(), -1, None, None, true);
    }

    /// Lay the lines out `w` px wide with letters `fs` px (again only when either or the lyrics
    /// changed).
    fn layout(&mut self, w: f32, fs: f32) {
        if self.lay.w == w && self.lay.fs == fs && !self.lay.lines.is_empty() {
            return;
        }
        let mut lay = Lay { w, fs, ..Lay::default() };
        let (row, gap) = Style::rows(fs);
        let mut y = 0.0;
        match self.st {
            St::Synced => {
                let space = text_w("x x", fs, FW) - text_w("xx", fs, FW);
                for (i, l) in self.sheet.iter().enumerate() {
                    if l.dots {
                        // Three dots, filling one after the other across the gap.
                        let (d, dot) = ((l.t1 - l.t0) / 3.0, (fs * 0.56).round());
                        for k in 0..3 {
                            let t = l.t0 + d * k as f64;
                            lay.words.push(Placed { line: i, text: String::new(), x: 2.0 + k as f32 * dot * 1.8, y: y + 4.0, w: dot, t0: t, f1: t + d, end: l.t1, kind: 1 });
                        }
                        let h = dot + 8.0;
                        lay.lines.push((y, h));
                        y += h + gap;
                        continue;
                    }
                    let (mut x, mut row_i) = (0.0f32, 0usize);
                    for (text, a, b) in &l.words {
                        let word = text.trim();
                        let ww = text_w(word, fs, FW).ceil();
                        if x > 0.0 && x + ww > w {
                            (x, row_i) = (0.0, row_i + 1);
                        }
                        let (t0, f1, kind) = if l.timed { (*a, said(*a, *b, word), 0) } else { (l.t0, l.t0 + FADE, 3) };
                        lay.words.push(Placed { line: i, text: word.to_string(), x, y: y + row_i as f32 * row, w: ww, t0, f1, end: *b, kind });
                        x += ww + if text.ends_with(' ') { space } else { 0.0 };
                    }
                    let h = (row_i + 1) as f32 * row;
                    lay.lines.push((y, h));
                    y += h + gap;
                }
            }
            St::Plain => {
                let (pfs, (prow, _)) = (fs - 2.0, Style::rows(fs - 2.0));
                let space = text_w("x x", pfs, PFW) - text_w("xx", pfs, PFW);
                for (i, l) in self.plain.iter().enumerate() {
                    if l.is_empty() {
                        lay.lines.push((y, 0.0));
                        y += gap; // a verse break
                        continue;
                    }
                    let (mut x, mut row_i) = (0.0f32, 0usize);
                    for word in l.split_whitespace() {
                        let ww = text_w(word, pfs, PFW).ceil();
                        if x > 0.0 && x + ww > w {
                            (x, row_i) = (0.0, row_i + 1);
                        }
                        lay.words.push(Placed { line: i, text: word.to_string(), x, y: y + row_i as f32 * prow, w: ww, t0: -1.0, f1: -1.0, end: -1.0, kind: 2 });
                        x += ww + space;
                    }
                    let h = (row_i + 1) as f32 * prow;
                    lay.lines.push((y, h));
                    y += h + 4.0;
                }
            }
            _ => {}
        }
        lay.total = y;
        self.lay = lay;
        self.snap = true;
    }

    /// Where the track is scrolled to (px down from its top) in a view `h` high.
    fn offset(&self, h: f32) -> f32 {
        if let Some((o, _)) = self.hold {
            return o;
        }
        match self.st {
            St::Synced => {
                let i = self.cur.max(0) as usize;
                self.lay.lines.get(i).map_or(0.0, |&(y, lh)| y + lh / 2.0 - h * FOCUS)
            }
            _ => 0.0,
        }
    }

    /// How far the wheel may scroll in a view `h` high.
    fn range(&self, h: f32) -> (f32, f32) {
        match self.st {
            St::Synced => (-h * FOCUS, (self.lay.total - h * (1.0 - FOCUS)).max(0.0)),
            _ => (0.0, (self.lay.total - h).max(0.0)),
        }
    }

    /// The wheel over the view (`area` high): scroll it by hand for a while. True: it moved.
    pub(super) fn wheel(&mut self, d: i32, h: f32) -> bool {
        if !matches!(self.st, St::Synced | St::Plain) || self.lay.lines.is_empty() {
            return false;
        }
        let (lo, hi) = self.range(h);
        let o = (self.offset(h) - d as f32 / 120.0 * 48.0).clamp(lo, hi);
        // Plain lyrics have nothing to follow: they stay where they were put.
        let until = if self.st == St::Plain { Instant::now() + Duration::from_secs(86400 * 365) } else { Instant::now() + HOLD };
        self.hold = Some((o, until));
        true
    }

    /// The timed line at `y` in the view (`area`), for a click: its start.
    pub(super) fn line_at(&self, y: f32, area: R) -> Option<f64> {
        let i = self.line_index(y, area)?;
        self.sheet.get(i).filter(|_| self.st == St::Synced).map(|l| l.t0)
    }

    pub(super) fn line_index(&self, y: f32, area: R) -> Option<usize> {
        let ty = y - area.y + self.offset(area.h);
        let gap = Style::rows(self.lay.fs).1;
        self.lay.lines.iter().position(|&(ly, lh)| ty >= ly - gap / 2.0 && ty < ly + lh + gap / 2.0)
    }

    /// A click on a line jumps there: the view follows the song again at once.
    pub(super) fn release(&mut self) {
        self.hold = None;
    }

    /// The view's numbers (from `n.len()`, which goes in the header) and strings, for `area` in
    /// style `sty`; `pos` is the song's time now. Returns the block's start in `n`.
    pub(super) fn view(&mut self, area: R, sty: Style, pos: f64, playing: bool, es: bool, n: &mut Vec<f32>, s: &mut Vec<String>) -> usize {
        let lb = n.len();
        let mut head = [0.0f32; 16];
        head[1..5].copy_from_slice(&[area.x, area.y, area.w, area.h]);
        head[7] = (pos + LEAD) as f32;
        head[8] = playing as u8 as f32;
        head[12] = self.hov as f32;
        head[14] = sty.glow;
        head[15] = sty.jump;
        let msg = |t: &str, sub: &str, s: &mut Vec<String>| {
            s.push(t.to_string());
            s.push(sub.to_string());
        };
        match self.st {
            St::Synced | St::Plain => {
                self.layout(area.w, sty.fs);
                head[0] = if self.st == St::Synced { 1.0 } else { 2.0 };
                let off = self.offset(area.h);
                head[5] = off;
                head[6] = std::mem::take(&mut self.snap) as u8 as f32;
                let fs = if self.st == St::Synced { sty.fs } else { sty.fs - 2.0 };
                let row = Style::rows(fs).0;
                head[10] = fs;
                head[11] = row;
                // What's in view now and where the glide starts from, a row's margin around.
                let (a, b) = (off.min(self.last_off) - row, off.max(self.last_off) + area.h + row);
                self.last_off = off;
                msg("", "", s);
                // The line being sung and the one before (fading) follow the clock in Slint.
                let live = |line: usize| self.st == St::Synced && (line as isize == self.cur || line as isize == self.cur - 1);
                let mut words: Vec<f32> = Vec::new();
                let mut count = 0;
                for p in self.lay.words.iter().filter(|p| p.y + row >= a && p.y <= b) {
                    let (l0, l1) = self.sheet.get(p.line).map_or((-1.0, -1.0), |l| (l.t0 as f32, l.t1 as f32));
                    words.extend_from_slice(&[p.x, p.y, p.w, p.t0 as f32, p.f1 as f32, p.end as f32, l0, l1, p.kind as f32, p.line as f32, live(p.line) as u8 as f32]);
                    s.push(p.text.clone());
                    count += 1;
                }
                head[9] = count as f32;
                n.extend_from_slice(&head);
                n.extend(words);
                return lb;
            }
            St::Loading => {
                head[13] = 0.0;
                msg(if es { "Buscando la letra…" } else { crate::lang::en("Looking for the lyrics…") }, "", s);
            }
            St::Missing => {
                head[13] = 1.0;
                msg(if es { "No hay letra para esta canción" } else { crate::lang::en("No lyrics for this song") }, if es { "Puede que sea instrumental o que LRCLIB no la tenga." } else { crate::lang::en("It may be instrumental, or LRCLIB doesn't have it yet.") }, s);
            }
            St::Instrumental => {
                head[13] = 1.0;
                msg(if es { "Canción instrumental" } else { crate::lang::en("Instrumental") }, if es { "Esta canción no tiene letra." } else { crate::lang::en("This song has no lyrics.") }, s);
            }
            St::Failed | St::Idle => {
                head[13] = 1.0;
                msg(if es { "No se pudo buscar la letra" } else { crate::lang::en("Couldn't look up the lyrics") }, if es { "LRCLIB no responde. Se volverá a intentar con la próxima canción." } else { crate::lang::en("LRCLIB isn't answering. It's tried again with the next song.") }, s);
            }
        }
        head[0] = 3.0;
        n.extend_from_slice(&head);
        lb
    }
}

/// When `word`, sung from `a` until the next one starts at `b` (s), is all lit: by about how long it
/// takes to say, never later than `b` (what's left until then is a pause, or a held note).
fn said(a: f64, b: f64, word: &str) -> f64 {
    a + (b - a).min(0.16 + 0.05 * word.chars().count() as f64).max(0.08)
}

/// Timed lines -> what the view lights: each word's start and end, the interludes' dots.
fn sheet(lines: &[lyrics::Line], duration: Option<f64>) -> Vec<SLine> {
    let song_end = duration.filter(|d| *d > 0.0).unwrap_or(f64::MAX);
    let sung: Vec<usize> = (0..lines.len()).filter(|&i| !lines[i].words.is_empty()).collect();
    let own = |l: &lyrics::Line| l.words.iter().skip(1).any(|w| w.t.is_some());
    let by_word = lines.iter().any(own);
    let mut out: Vec<SLine> = Vec::new();
    for (k, &i) in sung.iter().enumerate() {
        let l = &lines[i];
        // Lit until the next sung line starts (or a while after the last one).
        let next = sung.get(k + 1).map_or((l.t + 8.0).min(song_end), |&j| lines[j].t).max(l.t + 0.3);
        // The singing ends at the source's end, at a break (a stamp with no text), or by its length.
        let brk = lines.get(i + 1).filter(|b| b.words.is_empty()).map(|b| b.t);
        let chars = |w: &Word| w.text.trim().chars().count() as f64;
        let est = match l.words.iter().rev().find_map(|w| w.t).filter(|&t| t > l.t) {
            // The last word's own start: it lasts about its length.
            Some(lt) => lt + 0.25 + l.words.last().map_or(0.0, chars) * 0.07,
            None => l.t + (0.45 + l.words.iter().map(chars).sum::<f64>() * 0.085).max(0.8),
        };
        let end = l.end.unwrap_or(est).min(brk.unwrap_or(f64::MAX)).min(next - 0.05).max(l.t + 0.3);
        // A long instrumental gap after it: the dots fill it, and this line goes dark when they start.
        let gap = sung.get(k + 1).is_some_and(|_| next - end >= INTERLUDE);
        let t1 = if gap { end + 0.6 } else { next };
        out.push(SLine { t0: l.t, t1, words: spread(&l.words, l.t, end), timed: own(l) || (by_word && l.words.len() == 1), dots: false });
        if gap {
            out.push(SLine { t0: end + 0.6, t1: next, words: Vec::new(), timed: false, dots: true });
        }
    }
    // A long intro before the first line: dots from the start.
    if let Some(first) = out.first()
        && first.t0 >= INTERLUDE * 0.75
    {
        let t1 = first.t0;
        out.insert(0, SLine { t0: 0.5, t1, words: Vec::new(), timed: false, dots: true });
    }
    out
}

/// Each word's start and end: its own start where the source has one; the words between two known
/// starts (or between the last one and `end`) share that time by their length.
fn spread(ws: &[Word], t0: f64, end: f64) -> Vec<(String, f64, f64)> {
    let n = ws.len();
    let mut starts: Vec<Option<f64>> = ws.iter().map(|w| w.t).collect();
    if let Some(s) = starts.first_mut() {
        *s = Some(s.unwrap_or(t0));
    }
    let weight = |w: &Word| w.text.trim().chars().count().max(1) as f64 + 0.6;
    let mut out: Vec<(String, f64, f64)> = ws.iter().map(|w| (w.text.clone(), 0.0, 0.0)).collect();
    let mut i = 0;
    while i < n {
        let mut j = i + 1;
        while j < n && starts[j].is_none() {
            j += 1;
        }
        let a = starts[i].unwrap_or(t0);
        let b = if j < n { starts[j].unwrap_or(end) } else { end }.max(a + 0.25);
        let total: f64 = (i..j).map(|k| weight(&ws[k])).sum();
        let mut acc = 0.0;
        for (k, o) in out.iter_mut().enumerate().take(j).skip(i) {
            let s0 = a + (b - a) * acc / total;
            acc += weight(&ws[k]);
            (o.1, o.2) = (s0, a + (b - a) * acc / total);
        }
        i = j;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use zlagdock_core::media::lyrics::{Line, parse_lrc};

    #[test]
    fn words_spread_over_the_singing() {
        // Line-timed: the words share the line's singing by length, back to back.
        let ws = parse_lrc("[00:10.00]aa bbbb")[0].words.clone();
        let s = spread(&ws, 10.0, 12.0);
        assert_eq!((s[0].1, s[1].2), (10.0, 12.0));
        assert!((s[0].2 - s[1].1).abs() < 1e-9 && s[0].2 < 11.0);
        // Word-timed: each word starts at its own time, ends where the next starts.
        let w = vec![Word { text: "a ".into(), t: Some(1.0) }, Word { text: "b".into(), t: Some(1.5) }];
        let s = spread(&w, 1.0, 2.0);
        assert_eq!((s[0].1, s[0].2, s[1].1, s[1].2), (1.0, 1.5, 1.5, 2.0));
    }

    #[test]
    fn words_light_as_they_are_said() {
        // Quick words: by the next one's start. Before a pause: in their own time, not across it.
        assert_eq!(said(10.0, 10.2, "bailarines"), 10.2);
        assert!(said(10.0, 14.0, "hey") < 10.4);
        // Words are lit one by one only where the source times them.
        let line = sheet(&parse_lrc("[00:01.00]one two\n[00:03.00]three"), None);
        assert!(line.iter().all(|l| !l.timed));
        let word = sheet(&parse_lrc("[00:01.00]<00:01.00>one <00:01.80>two\n[00:03.00]three"), None);
        assert!(word.iter().all(|l| l.timed) && word[0].words[1].1 == 1.8);
        // Laid out whole, one after the other, at the word's own start (measuring takes Slint's platform).
        crate::settings_app::headless::in_memory();
        let mut l = Lyr { st: St::Synced, sheet: word, ..Lyr::new() };
        l.layout(300.0, 16.0);
        assert_eq!(l.lay.words.iter().map(|w| (w.text.as_str(), w.t0, w.kind)).collect::<Vec<_>>(), [("one", 1.0, 0), ("two", 1.8, 0), ("three", 3.0, 0)]);
        assert!(l.lay.words[1].x > l.lay.words[0].x + l.lay.words[0].w);
    }

    #[test]
    fn lines_breaks_and_interludes() {
        let l = parse_lrc("[00:01.00]one two\n[00:03.00]three\n[00:04.00]\n[00:20.00]four");
        let s = sheet(&l, Some(30.0));
        // "three" ends at the break; the gap to "four" is long: dots between, "three" goes dark first.
        assert_eq!(s.iter().map(|l| l.dots).collect::<Vec<_>>(), [false, false, true, false]);
        assert_eq!((s[0].t1, s[1].t0), (3.0, 3.0));
        assert!(s[1].words[0].2 <= 4.0 && s[2].t0 == s[1].t1 && s[2].t1 == 20.0);
        // The last line stays lit a while, not past the song.
        assert_eq!(s[3].t1, 28.0);
        // A long intro: dots before the first line.
        let intro = sheet(&[Line { t: 12.0, end: None, words: vec![Word { text: "hi".into(), t: None }] }], None);
        assert!(intro[0].dots && intro[0].t1 == 12.0 && !intro[1].dots);
    }
}
