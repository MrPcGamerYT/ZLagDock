//! The media widget (options/media.json): now playing (Windows media session) with cover /
//! compact / controls formats, an optional audio visualizer and a hover card with seek + transport.
//!
//! Data: `Event::Media` (pushed by the backend watcher) + one `media_now` on a worker for the
//! first state. The position is advanced locally (a 1 s wake, only while it is visible: `progress`
//! or hover). Options: the card's are top-level, everything of the hover card is in `opts.hover`
//! (its own visualizer, `hover.viz`, included): nothing is shared. Levels: one
//! `media_levels_watch` per visualizer (id 0 the card's, id 1 the hover card's, each with its own
//! fps and bands), only while something plays AND a dock is seen AND that visualizer is shown (the
//! hover's while the card or the hover card is hovered); `Event::MediaLevels` redraws at the push
//! rate, and a short decay (own wakes) settles it to zero once paused. Nothing runs while idle.
//!
//! Lyrics (`hover.lyrics`, lyrics.rs): a button beside the transport swaps the waves for the song's
//! lyrics, animated as they're sung; asked from LRCLIB only while that view is on. The panel can also be
//! taken off the bar (`hover.detach`): the registry floats it (widgets/mod.rs `Float`), and while
//! it floats it's open all the time (`floating`).
//!
//! Drawing: Slint's software renderer scales images nearest-neighbour, so everything that is not
//! text or a plain rectangle (cover, ring, note, buttons, visualizer) is rasterised here at exact
//! physical px into one atlas image (`d.img`, regions stacked vertically) and the view only places
//! and tints sprites of it 1:1. Cover decoding (WIC) and resampling run on a worker.
mod lyrics;
mod opts;
mod raster;

use opts::{Place, Style, Col, Click, HPlace, Layout, Viz, Hover, Opts, parse, cover_like, vplace};
use raster::{Tint, Kind, Spec, WHITE, Cv, sd_rrect, sd_seg, icon, draw_viz, decode_cover, vivid, sample_cover};
#[cfg(test)]
use opts::Format;
use super::cols::{block, wide};
use super::{Inbox, PopView, WIn, Widget, data, still_w, text_w};
use crate::lang::is_es;
use crate::platform::Button;
use crate::platform::resample;
use crate::ui::WData;
use zlagdock_core::bus::Event;
use zlagdock_core::media::now_playing::{MediaAction, MediaNow};
use zlagdock_core::settings::{Settings, WidgetInstance};
use serde_json::Value;
use slint::{Image, Model, Rgba8Pixel, SharedPixelBuffer, VecModel};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx};
use windows::Win32::UI::Shell::SHCreateMemStream;

/// This type's options.json (the quick editor checks its edits against it).
pub(crate) fn schema() -> &'static super::schema::Schema {
    opts::options()
}

pub fn new(inst: &WidgetInstance) -> Option<Box<dyn Widget>> {
    Some(Box::new(make(inst)))
}

/// Settings' preview: an invented song playing (`sample`) with a drawn cover (raster.rs
/// `sample_cover`), fixed levels and, when its button is on, the lyrics view on invented lines.
/// It starts nothing: no session read, no levels capture (never `seen`), no cover, icon or lyrics
/// lookup, no state.json.
pub fn demo(inst: &WidgetInstance) -> Box<dyn Widget> {
    let mut w = make(inst);
    (w.demo, w.seen, w.lyr_read, w.lyr_on) = (true, false, true, true);
    Box::new(w)
}

/// Where the sample song is (s), and how long it lasts.
const SAMPLE_AT: f64 = 61.5;
const SAMPLE_LEN: f64 = 212.0;

/// The sample's levels, `n` bands: strong lows, a lively middle, quieter highs.
fn sample_levels(n: usize, gain: f32) -> Vec<f32> {
    (0..n)
        .map(|i| {
            let x = i as f32 / n.max(2) as f32;
            ((0.85 - 0.55 * x) * (0.6 + 0.4 * (i as f32 * 1.7).sin().abs()) * gain).min(1.0)
        })
        .collect()
}

fn make(inst: &WidgetInstance) -> Media {
    Media {
        label: format!("native/{}", inst.id),
        o: parse(&Value::Null),
        icon: 24.0,
        card_h: 38.0,
        col: None,
        k: 1.0,
        es: false,
        seen: true,
        m: None,
        base: 0.0,
        at: Instant::now(),
        cover_src: None,
        cover: None,
        gen_: 0,
        job: None,
        covers: Inbox::new(),
        src_icon: None,
        src_id: String::new(),
        icons: Inbox::new(),
        first: Inbox::new(),
        got_event: false,
        lay: CardLay::default(),
        vz: [Lv::new(), Lv::new()],
        card_over: false,
        pop_over: false,
        hover: None,
        pop_hover: None,
        tick_due: None,
        epoch: 1,
        cache: [RefCell::new(None), RefCell::new(None)],
        waves: [(); 2].map(|_| (Rc::new(VecModel::from(vec![Image::default()])), Cell::new((0, 0)))),
        id: String::new(),
        floating: false,
        lyr_on: false,
        lyr_read: false,
        lyr: RefCell::new(lyrics::Lyr::new()),
        demo: false,
    }
}

/* ---------------- state ---------------- */

const PAD: f32 = 4.0;
const GAP: f32 = 8.0;
/// Inner padding of the hover card (inside the dock's popover frame).
const POP_IN: f32 = 8.0;
/// The cover over the lyrics, the buttons at the top right (detach; pin and ×) and the lyrics button.
const LYR_COVER: f32 = 44.0;
const TOOL: f32 = 26.0;
const MIC: f32 = 30.0;
/// Header of `d.n` (see media.slint), then sprites of `SP_N` numbers from `SP0` (card) / `POP_SP0` (hover).
const SP0: usize = 32;
const POP_SP0: usize = 48;
const SP_N: usize = 13;

struct Cover {
    card: SharedPixelBuffer<Rgba8Pixel>,
    pop: SharedPixelBuffer<Rgba8Pixel>,
    lyr: SharedPixelBuffer<Rgba8Pixel>,
    tiny: SharedPixelBuffer<Rgba8Pixel>,
    tint: [u8; 3],
}

struct CoverRes {
    gen_: u64,
    px: (u32, u32, u32),
    c: Option<Cover>,
}

#[derive(Clone, Copy, Default, Debug)]
struct R {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

/// The card's static layout (logical px), rebuilt when the track, the options or the size change.
#[derive(Default)]
struct CardLay {
    w: f32,
    idle: bool,
    /// The first text line is the title (bold); otherwise it is the artist / app line.
    bold: bool,
    scroll: bool,
    title: String,
    sub: String,
    /// Art box, its corner radius (circle: size / 2) and its ring stroke (0: none).
    art: Option<(R, f32, f32)>,
    text: Option<(f32, f32, f32)>, // x, y of the first line, width
    bar: Option<R>,
    viz: Option<R>,
    behind: Option<R>,
    btns: Option<(R, f32)>, // sprite box, button icon size
    fs: f32,
}

/// The hover card's layout (logical px).
struct PopG {
    h: f32,
    cover: Option<R>,
    /// Text box (x, y, w, h), height of the title lines, centred text.
    tx: f32,
    ty: f32,
    tw: f32,
    th: f32,
    title_h: f32,
    center: bool,
    viz: Option<R>,
    /// Progress row top.
    prog: Option<f32>,
    btn: Option<R>,
    /// The lyrics view, and the lyrics button's centre.
    lyr: Option<R>,
    mic: Option<(f32, f32)>,
}

/// One visualizer's live levels (surface 0: the card, 1: the hover card).
struct Lv {
    lv: Vec<f32>,
    target: Vec<f32>,
    last_data: Instant,
    last_draw: Instant,
    /// (fps, bands) of the running `media_levels_watch` (id = the surface).
    watching: Option<(u32, usize)>,
    decay_due: Option<Instant>,
}

impl Lv {
    fn new() -> Lv {
        Lv { lv: Vec::new(), target: Vec::new(), last_data: Instant::now(), last_draw: Instant::now(), watching: None, decay_due: None }
    }
}

struct Media {
    label: String,
    o: Opts,
    icon: f32,
    card_h: f32,
    /// Down a vertical bar: its column's width (widgets::column). The card is then its cover alone
    /// (with the progress ring), no wider than that: no text, buttons or waves fit across the bar.
    col: Option<f32>,
    /// Physical px per logical px the dock draws at (system DPI: ponytail, a dock on a monitor
    /// with another DPI shows the atlas resampled).
    k: f32,
    es: bool,
    seen: bool,
    m: Option<MediaNow>,
    /// Position (s) at `at`.
    base: f64,
    at: Instant,
    cover_src: Option<Arc<str>>,
    cover: Option<Cover>,
    gen_: u64,
    /// Last cover job asked: (generation, sizes).
    job: Option<(u64, (u32, u32, u32))>,
    covers: Inbox<CoverRes>,
    /// The session source's app icon (shown when there is no cover), its tint, the id it is for
    /// and the worker's answer.
    src_icon: Option<(Arc<(u32, u32, Vec<u8>)>, [u8; 3])>,
    src_id: String,
    icons: Inbox<(String, Option<Arc<(u32, u32, Vec<u8>)>>)>,
    first: Inbox<Option<MediaNow>>,
    got_event: bool,
    lay: CardLay,
    vz: [Lv; 2],
    card_over: bool,
    pop_over: bool,
    hover: Option<usize>,
    pop_hover: Option<usize>,
    tick_due: Option<Instant>,
    /// Bumped by anything that changes the static part of the atlases.
    epoch: u64,
    /// Static atlas per surface (card, pop): (epoch, region sizes, pixels).
    cache: [RefCell<Option<(u64, Vec<(u32, u32)>, SharedPixelBuffer<Rgba8Pixel>)>>; 2],
    /// The visualizer's picture per surface (`WData.live`), and the size it's drawn at (px).
    waves: [(Rc<VecModel<Image>>, Cell<(u32, u32)>); 2],
    /// The instance's id (state.json keeps its lyrics view by it).
    id: String,
    /// Its panel floats on the desktop (widgets/mod.rs `Float`): open all the time.
    floating: bool,
    /// The panel shows the lyrics (their button), and that was read from state.json.
    lyr_on: bool,
    lyr_read: bool,
    /// The lyrics: asked, timed, laid out (the view keeps where it scrolled: `pop` borrows it).
    lyr: RefCell<lyrics::Lyr>,
    /// Settings' preview ([`demo`]): `sample`'s song, frozen where it is.
    demo: bool,
}

impl Widget for Media {
    fn configure(&mut self, inst: &WidgetInstance, s: &Settings) {
        self.o = parse(&inst.opts);
        if super::slim(s) {
            // One line: the title, or what's shown instead of it.
            self.o.progress = false;
            (self.o.show_artist, self.o.show_app) = (self.o.show_artist && !self.o.show_title, self.o.show_app && !self.o.show_title);
        }
        self.id = inst.id.clone();
        if !std::mem::replace(&mut self.lyr_read, true) {
            self.lyr_on = zlagdock_core::settings::load_state().lyrics_view.contains(&inst.id);
        }
        self.icon = super::scale(s);
        self.card_h = super::card_h(s);
        self.col = super::column(s);
        self.k = (unsafe { windows::Win32::UI::HiDpi::GetDpiForSystem() } as f32 / 96.0).max(1.0);
        self.es = is_es(&s.lang);
        for s in 0..2 {
            let n = self.cfg(s).bands;
            if self.vz[s].lv.len() != n {
                self.vz[s].lv = vec![0.0; n];
                self.vz[s].target.clear();
            }
        }
        if self.demo {
            self.sample();
        } else if self.m.is_none() && !self.got_event && self.job.is_none() && self.first.due().is_none() {
            let f = self.first.clone();
            // ponytail: one thread per start, media_now blocks on WinRT.
            std::thread::spawn(move || {
                let inited = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED).is_ok() };
                let now = zlagdock_core::media::now_playing::media_now();
                if inited {
                    unsafe { windows::Win32::System::Com::CoUninitialize() };
                }
                f.put(now);
            });
        }
        self.refresh_all();
    }

    fn view(&self) -> WData {
        self.card_view()
    }

    fn on_event(&mut self, ev: &Event) -> bool {
        match ev {
            Event::Media(m) => {
                self.got_event = true;
                self.set_media(m.clone());
                true
            }
            Event::MediaLevels { to, levels } if *to == self.label => {
                for s in 0..2 {
                    let bands = self.cfg(s).bands;
                    if self.vz[s].watching.is_none() {
                        continue;
                    }
                    if let Some(l) = levels.get(&bands) {
                        self.vz[s].target = l.clone();
                        self.vz[s].last_data = Instant::now();
                        self.step(s);
                    }
                }
                false // the waves are drawn on their own
            }
            _ => false,
        }
    }

    fn next_wake(&self) -> Option<Instant> {
        [self.tick_due, self.vz[0].decay_due, self.vz[1].decay_due, self.covers.due(), self.icons.due(), self.first.due(), self.lyr.borrow().next_wake()].into_iter().flatten().min()
    }

    fn on_wake(&mut self) -> bool {
        let mut changed = false;
        if let Some(r) = self.first.take()
            && !self.got_event
        {
            self.set_media(r);
            changed = true;
        }
        if let Some(r) = self.covers.take()
            && r.gen_ == self.gen_
        {
            self.job = Some((r.gen_, r.px));
            self.cover = r.c;
            self.dirty();
            changed = true;
        }
        if let Some((id, ic)) = self.icons.take()
            && id == self.src_id
        {
            self.src_icon = ic.map(|i| {
                let opaque: Vec<u8> = i.2.chunks_exact(4).filter(|p| p[3] > 128).flatten().copied().collect();
                let tint = if opaque.is_empty() { WHITE } else { vivid(&opaque) };
                (i, tint)
            });
            self.dirty();
            changed = true;
        }
        let now = Instant::now();
        for s in 0..2 {
            if self.vz[s].decay_due.is_some_and(|t| t <= now) {
                self.step(s);
            }
        }
        if self.tick_due.is_some_and(|t| t <= now) {
            self.tick_due = None;
            self.reschedule();
            changed = true;
        }
        // The lyrics came, or the next line starts: the view scrolls to it.
        let shown = self.lyr_shown();
        let (pos, playing, dur) = (if shown { self.lyr_pos() } else { None }, self.playing(), self.m.as_ref().and_then(|m| m.duration));
        changed |= self.lyr.get_mut().on_wake(pos, playing, dur) && shown;
        changed
    }

    fn button_at(&self, x: f32, y: f32) -> bool {
        self.btn_at(x, y).is_some()
    }

    fn input(&mut self, ev: WIn) -> bool {
        if let WIn::Wheel(d, ..) = ev {
            self.wheel(d);
        }
        let (over, hover) = match ev {
            WIn::Leave => (false, None),
            WIn::Move(x, y) | WIn::Down(_, x, y) | WIn::Up(_, x, y) | WIn::Wheel(_, x, y) => (true, self.btn_at(x, y)),
        };
        let mut pressed = false;
        if let WIn::Up(Button::Left, ..) = ev {
            if let Some(b) = hover {
                self.press(b);
            } else if self.m.is_some() {
                // The click action of the card, outside the buttons.
                match self.o.click {
                    Click::None => {}
                    Click::PlayPause => self.press(1),
                    Click::Next => self.press(2),
                    Click::Previous => self.press(0),
                }
                pressed = self.o.click != Click::None;
            }
        }
        let changed = over != self.card_over || hover != self.hover || pressed;
        let was = self.card_over;
        (self.card_over, self.hover) = (over, hover);
        if over != was {
            self.sync();
        }
        changed
    }

    fn pop(&self, _room: &super::Room) -> Option<PopView> {
        // Everything in it off: no panel over the bar (floating, it keeps its pin and ×).
        if self.o.hover.empty() && !self.floating {
            return None;
        }
        Some(self.pop_view())
    }

    fn pop_input(&mut self, ev: WIn) -> bool {
        // The lyrics view: the wheel scrolls it, a click on a line jumps there, the line under the
        // pointer lights up.
        let area = self.pop_geom().and_then(|g| g.lyr);
        let in_lyr = |x: f32, y: f32| area.is_some_and(|r| x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h);
        let mut changed = false;
        if let WIn::Wheel(d, x, y) = ev {
            match area.filter(|_| in_lyr(x, y)) {
                Some(r) => changed |= self.lyr.get_mut().wheel(d, r.h),
                None => self.wheel(d),
            }
        }
        let hov = match (ev, area) {
            (WIn::Move(x, y), Some(r)) if in_lyr(x, y) => self.lyr.get_mut().line_index(y, r).map_or(-1, |i| i as isize),
            _ => -1,
        };
        if hov != self.lyr.get_mut().hov {
            self.lyr.get_mut().hov = hov;
            changed = true;
        }
        let (over, hover) = match ev {
            WIn::Leave => (false, None),
            WIn::Move(x, y) | WIn::Down(_, x, y) | WIn::Up(_, x, y) | WIn::Wheel(_, x, y) => (true, self.pop_btn_at(x, y)),
        };
        if let WIn::Up(Button::Left, x, y) = ev {
            let line = area.filter(|_| in_lyr(x, y)).and_then(|r| self.lyr.get_mut().line_at(y, r));
            if let Some(b) = hover {
                self.press(b);
            } else if let Some(t) = line {
                self.lyr.get_mut().release();
                self.seek((t - self.o.hover.lyrics_offset).max(0.0));
                changed = true;
            } else if let Some(r) = self.pop_bar()
                && x >= r.x
                && x <= r.x + r.w
                && y >= r.y
                && y <= r.y + r.h
                && let Some(d) = self.m.as_ref().and_then(|m| m.duration)
            {
                let to = ((x - r.x) / r.w).clamp(0.0, 1.0) as f64 * d;
                self.seek(to);
            }
        }
        let changed = changed || over != self.pop_over || hover != self.pop_hover;
        let was = self.pop_over;
        (self.pop_over, self.pop_hover) = (over, hover);
        if over != was {
            self.sync();
        }
        changed
    }

    fn pop_action(&mut self, id: &str, _v: f32) -> bool {
        if id != "lyrics" {
            return false;
        }
        // Its button: the lyrics instead of the waves, or back. Kept for the next start.
        self.lyr_on = !self.lyr_on;
        // ponytail: sync write on the UI thread, a few bytes per click
        _ = zlagdock_core::settings::update_state(|st| {
            st.lyrics_view.retain(|x| x != &self.id);
            if self.lyr_on {
                st.lyrics_view.push(self.id.clone());
            }
        });
        self.lyr.get_mut().snap = true;
        self.refresh_all();
        true
    }

    fn set_float(&mut self, on: bool) {
        self.floating = on;
        self.sync();
    }

    fn pop_grab(&self, x: f32, y: f32) -> bool {
        // Not on its buttons (the top right ones, the transport, lyrics), nor on the timeline.
        if y < TOOL && x >= wide(self.o.hover.width) - self.tools_w() - 2.0 {
            return false;
        }
        let Some(g) = self.pop_geom() else { return true };
        let mic = g.mic.is_some_and(|(mx, my)| (x - mx).abs() <= MIC / 2.0 && (y - my).abs() <= MIC / 2.0);
        let bar = self.pop_bar().is_some_and(|r| x >= r.x && x <= r.x + r.w && y >= r.y && y <= r.y + r.h);
        self.pop_btn_at(x, y).is_none() && !mic && !bar
    }

    fn pop_fps(&self) -> Option<u32> {
        // The words fill by themselves in Slint: smooth at 60, no need for 144.
        (self.lyr_shown() && self.playing()).then_some(60)
    }

    fn seen(&mut self, on: bool) {
        self.seen = on;
        self.sync();
    }

    fn hears_space(&self) -> bool {
        (self.card_over || self.pop_over) && self.m.is_some()
    }

    fn space(&mut self) -> bool {
        self.press(1);
        true
    }
}

impl Drop for Media {
    fn drop(&mut self) {
        for s in 0..2 {
            if self.vz[s].watching.take().is_some() {
                zlagdock_core::media::levels::media_levels_unwatch(&self.label, s as u32);
            }
        }
    }
}

impl Media {
    fn dirty(&mut self) {
        self.epoch += 1;
    }

    /// The visualizer of a surface: 0 the card's, 1 the hover card's.
    fn cfg(&self, s: usize) -> &Viz {
        if s == 0 { &self.o.viz } else { &self.o.hover.viz }
    }

    /// Everything that depends on options / size / track.
    fn refresh_all(&mut self) {
        self.relayout();
        self.ensure_cover();
        self.dirty();
        self.sync();
        self.lyr_sync();
    }

    /// The panel shows the lyrics now: their button is on and pressed, and something plays.
    fn lyr_shown(&self) -> bool {
        self.o.hover.lyrics && self.lyr_on && self.m.is_some()
    }

    /// The song's time as the lyrics count it: the user's own correction added (`lyricsOffset`).
    fn lyr_pos(&self) -> Option<f64> {
        self.pos().map(|p| p + self.o.hover.lyrics_offset)
    }

    /// Ask for this song's lyrics while they're shown, and follow its lines; nothing otherwise.
    fn lyr_sync(&mut self) {
        let (shown, pos, playing) = (self.lyr_shown(), self.lyr_pos(), self.playing());
        let lyr = self.lyr.get_mut();
        match &self.m {
            Some(m) if shown => {
                // The preview's lines are there already (`sample`).
                if !self.demo {
                    lyr.ask(m);
                }
                lyr.retime(pos, playing);
            }
            Some(_) => {
                lyr.retime(None, false);
            }
            None => lyr.reset(),
        }
    }

    /// Width of the buttons at the top right: detach over the bar, pin and × while floating.
    fn tools_w(&self) -> f32 {
        if self.floating {
            2.0 * TOOL + 2.0
        } else if self.o.hover.detach {
            TOOL
        } else {
            0.0
        }
    }

    /// Settings' preview: the sample song in the UI's language at `SAMPLE_AT`, its lyrics and
    /// levels (for the options' bands and gain).
    fn sample(&mut self) {
        let es = self.es;
        let t = |en: &str, sp: &str| String::from(if es { sp } else { crate::lang::en(en) });
        let m = MediaNow {
            title: t("Sample song", "Canción de ejemplo"),
            artist: "The Examples".into(),
            album: t("Sample album", "Álbum de ejemplo"),
            app: t("Music player", "Reproductor"),
            source: String::new(),
            playing: true,
            cover: None,
            position: Some(SAMPLE_AT),
            duration: Some(SAMPLE_LEN),
        };
        *self.lyr.get_mut() = lyrics::Lyr::demo(es, m.duration);
        (self.base, self.at, self.m) = (SAMPLE_AT, Instant::now(), Some(m));
        for s in 0..2 {
            let (n, gain) = (self.cfg(s).bands, self.cfg(s).gain);
            self.vz[s].lv = sample_levels(n, gain);
        }
    }

    fn set_media(&mut self, m: Option<MediaNow>) {
        let mut m = m;
        let cover: Option<Arc<str>> = m.as_mut().and_then(|m| m.cover.take()).map(Into::into);
        if cover != self.cover_src {
            self.cover_src = cover;
            self.cover = None;
            self.job = None;
            self.gen_ += 1;
        }
        let src = m.as_ref().map(|m| m.source.clone()).unwrap_or_default();
        if src != self.src_id {
            self.src_id = src.clone();
            self.src_icon = None;
            if !src.is_empty() {
                let inbox = self.icons.clone();
                std::thread::spawn(move || inbox.put((src.clone(), zlagdock_core::shell::apps::source_icon(&src))));
            }
        }
        self.base = m.as_ref().and_then(|m| m.position).unwrap_or(0.0);
        self.at = Instant::now();
        self.m = m;
        self.refresh_all();
    }

    fn playing(&self) -> bool {
        self.m.as_ref().is_some_and(|m| m.playing)
    }

    fn pos(&self) -> Option<f64> {
        let m = self.m.as_ref()?;
        m.position?;
        Some(if m.playing && !self.demo { (self.base + self.at.elapsed().as_secs_f64()).min(m.duration.unwrap_or(f64::MAX)) } else { self.base })
    }

    fn pct(&self) -> f32 {
        match (self.pos(), self.m.as_ref().and_then(|m| m.duration)) {
            (Some(p), Some(d)) if d > 0.0 => (p / d).clamp(0.0, 1.0) as f32,
            _ => 0.0,
        }
    }

    /// Does a surface show its visualizer right now (apart from playing / seen)?
    fn shows_viz(&self, s: usize) -> bool {
        if s == 0 {
            self.o.viz.on && (self.lay.viz.is_some() || self.lay.behind.is_some())
        } else {
            let open = self.card_over || self.pop_over || self.floating;
            self.o.pop && self.o.hover.viz.on && open && (!self.lyr_shown() || self.o.hover.viz_place == HPlace::Behind)
        }
    }

    /// Start or stop what runs only while needed: the 1 s position tick, the levels capture of
    /// each surface (its own subscription, its own fps and bands).
    fn sync(&mut self) {
        self.reschedule();
        for s in 0..2 {
            let (fps, bands) = (self.cfg(s).fps, self.cfg(s).bands);
            let want = (self.playing() && self.seen && self.shows_viz(s)).then_some((fps, bands));
            if want != self.vz[s].watching {
                if self.vz[s].watching.take().is_some() {
                    zlagdock_core::media::levels::media_levels_unwatch(&self.label, s as u32);
                }
                if let Some((fps, bands)) = want {
                    zlagdock_core::media::levels::media_levels_watch(&self.label, s as u32, fps, bands);
                    self.vz[s].watching = want;
                } else {
                    self.vz[s].target.clear();
                    self.decay(s);
                }
            }
        }
    }

    fn reschedule(&mut self) {
        let open = self.card_over || self.pop_over || self.floating;
        let need = self.playing() && self.m.as_ref().is_some_and(|m| m.duration.is_some()) && (self.o.progress || (open && self.o.hover.progress));
        self.tick_due = match (need, self.tick_due) {
            (true, None) => Some(Instant::now() + Duration::from_secs(1)),
            (false, _) => None,
            (_, t) => t,
        };
    }

    /// One smoothing step toward the target (fast attack, slow release), and the waves drawn so.
    fn step(&mut self, s: usize) {
        let now = Instant::now();
        let (bands, gain, smooth, fps) = {
            let v = self.cfg(s);
            (v.bands, v.gain, v.smooth, v.fps)
        };
        let playing = self.playing();
        let z = &mut self.vz[s];
        let live = z.watching.is_some() && playing && now.duration_since(z.last_data) < Duration::from_millis(500);
        let dt = now.duration_since(z.last_draw).as_secs_f32() * 1000.0;
        z.last_draw = now;
        let k = dt.min(100.0) / (1000.0 / 60.0);
        let (up, down) = (1.0 - 0.45f32.powf(k), 1.0 - (0.96 - (1.0 - smooth) * 0.3).powf(k));
        if z.lv.len() != bands {
            z.lv = vec![0.0; bands];
        }
        let mut moved = false;
        for (i, o) in z.lv.iter_mut().enumerate() {
            let t = if live { (z.target.get(i).copied().unwrap_or(0.0) * gain).min(1.0) } else { 0.0 };
            let d = (t - *o) * if t > *o { up } else { down };
            *o += d;
            moved |= d.abs() > 0.001;
        }
        // Settling (no data coming): wake again until it is flat; then sleep.
        z.decay_due = (!live && z.lv.iter().any(|&l| l > 0.005)).then(|| now + Duration::from_millis(1000 / fps.max(1) as u64));
        // Silence: still waves, nothing to draw.
        if moved && self.shows_viz(s) {
            self.draw_waves(s);
        }
    }

    /// The visualizer of surface `s` as its levels are now, at the size its view last asked for.
    fn draw_waves(&self, s: usize) {
        let ((model, size), v) = (&self.waves[s], self.cfg(s));
        let (w, h) = size.get();
        if w * h == 0 {
            return;
        }
        let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(w, h);
        let b = buf.make_mut_bytes();
        b.fill(0);
        let mut cv = Cv { b, stride: w as usize, ox: 0, oy: 0, w: w as usize, h: h as usize };
        draw_viz(&mut cv, v, &self.vz[s].lv, self.k, v.color == Col::Rainbow);
        model.set_row_data(0, Image::from_rgba8(buf));
    }

    fn decay(&mut self, s: usize) {
        let fps = self.cfg(s).fps;
        let z = &mut self.vz[s];
        if z.lv.iter().any(|&l| l > 0.005) && z.decay_due.is_none() {
            z.decay_due = Some(Instant::now() + Duration::from_millis(1000 / fps.max(1) as u64));
        }
    }

    /// The wheel on the card or the popover: the playing app's volume, as the volume mixer's
    /// slider (Windows' step per notch).
    fn wheel(&self, d: i32) {
        let Some(m) = self.m.as_ref().filter(|_| d != 0 && zlagdock_core::settings::get().media_wheel) else { return };
        let (src, by) = (m.source.clone(), d as f32 / 120.0 * 0.02);
        std::thread::spawn(move || {
            // One at a time: each reads the volume it steps from.
            static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
            let _one = ONE.lock();
            zlagdock_core::media::volume::source_step(&src, by);
        });
    }

    /// 0 previous, 1 play/pause, 2 next.
    fn press(&mut self, b: usize) {
        match b {
            0 => control(MediaAction::Previous),
            2 => control(MediaAction::Next),
            _ => {
                // Optimistic, keeping the position where it got to.
                if let Some(p) = self.pos() {
                    self.base = p;
                }
                self.at = Instant::now();
                if let Some(m) = &mut self.m {
                    m.playing = !m.playing;
                }
                control(MediaAction::PlayPause);
                self.refresh_all();
            }
        }
    }

    fn seek(&mut self, to: f64) {
        self.base = to;
        self.at = Instant::now();
        control(MediaAction::Seek(to));
        self.dirty();
        let (pos, playing) = (if self.lyr_shown() { self.lyr_pos() } else { None }, self.playing());
        self.lyr.get_mut().retime(pos, playing);
    }

    /* ----- cover ----- */

    /// Sizes the cover is drawn at in the card, the hover card and over the lyrics, physical px.
    fn cover_px(&self) -> (u32, u32, u32) {
        let art = self.lay.art.map_or(1.0, |(r, ..)| r.w);
        let ring = self.lay.art.map_or(0.0, |a| a.2);
        let inner = if ring > 0.0 { art - 2.0 * ring - 3.0 } else { art };
        let h = &self.o.hover;
        (px(inner, self.k), px(h.cover_size.min(h.width - 2.0 * POP_IN), self.k), px(LYR_COVER, self.k))
    }

    fn ensure_cover(&mut self) {
        if self.demo {
            // The preview's cover, drawn here at the sizes the layout asks for.
            let px = self.cover_px();
            if self.job.is_none_or(|j| j.1 != px) {
                (self.cover, self.job) = (Some(sample_cover(px)), Some((0, px)));
            }
            return;
        }
        let Some(src) = self.cover_src.clone() else { return };
        let want = (self.gen_, self.cover_px());
        if self.job == Some(want) {
            return;
        }
        self.job = Some(want);
        let (inbox, gen_, px) = (self.covers.clone(), want.0, want.1);
        std::thread::spawn(move || {
            let c = decode_cover(&src, px.0, px.1, px.2);
            inbox.put(CoverRes { gen_, px, c });
        });
    }

    /* ----- layout ----- */

    fn relayout(&mut self) {
        let (i, o) = (self.icon, &self.o);
        let h = self.card_h;
        let cy = h / 2.0;
        let mut l = CardLay { idle: self.m.is_none(), scroll: o.scroll, bold: true, ..Default::default() };
        if self.m.is_none() && o.idle_hide {
            self.lay = l;
            return;
        }
        let c = self.col.map_or((i * 0.82).round(), |col| (i * 0.82).round().min(col - 2.0 * PAD));
        let fs = super::text_px(i);
        let lh = fs * 1.25;
        let v = &o.viz;
        let bare = self.col.is_some() || cover_like(o);
        let place = self.m.as_ref().filter(|_| self.col.is_none()).and_then(|_| vplace(o));
        let (viz_h, below_h) = ((i * v.height / 100.0).round().max(8.0), (i * 0.34 * v.height / 100.0).round().max(6.0));
        // The cover's corner radius: the option (% of its size), or `auto`.
        let radius = |auto: f32| o.cover_radius.map_or(auto, |p| p / 100.0 * c);
        let mut x = PAD;
        l.fs = fs;
        if bare || self.m.is_none() {
            let ring = (o.progress && self.m.is_some()).then(|| (c * 0.09).round().max(3.0)).unwrap_or(0.0);
            let rad = if ring > 0.0 { c / 2.0 } else if self.m.is_some() { radius(c / 2.0) } else { radius(8.0) };
            l.art = Some((R { x, y: cy - c / 2.0, w: c, h: c }, rad, ring));
            x += c + GAP;
            if place == Some(Place::Beside) {
                l.viz = Some(R { x, y: cy - viz_h / 2.0, w: v.width, h: viz_h });
                x += v.width + GAP;
            }
        } else {
            let m = self.m.as_ref().unwrap();
            if o.show_cover {
                l.art = Some((R { x, y: cy - c / 2.0, w: c, h: c }, radius(7.0), 0.0));
                x += c + GAP;
            }
            let sub = [if o.show_artist { m.artist.as_str() } else { "" }, if o.show_app { m.app.as_str() } else { "" }].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(" · ");
            // Without the title the artist line is the only (regular) one.
            (l.bold, l.title, l.sub) = if o.show_title { (true, m.title.clone(), sub) } else { (false, sub, String::new()) };
            let fixed = matches!(place, Some(Place::Replace | Place::Below));
            let iw = if fixed { o.max_width } else { text_w(&l.title, fs, if l.bold { 600 } else { 400 }).max(text_w(&l.sub, fs, 400)).clamp(40.0, o.max_width) };
            let rep_h = (viz_h * if o.progress { 0.8 } else { 1.0 }).round();
            let first = if place == Some(Place::Replace) { rep_h } else if l.sub.is_empty() { lh } else { 2.0 * lh };
            let below = place == Some(Place::Below);
            let second = if below { Some(below_h) } else if o.progress { Some(3.0) } else { None };
            let total = first + second.map_or(0.0, |s| 3.0 + s);
            // Up by the first line's top half-leading: the ink starts that far below its box, while
            // the bar's bottom is its edge, so a box-centred stack reads low.
            // Replace + bar: quiet waves are a line in the middle of their box, loud ones fill it;
            // up by a quarter of the box sits between the two.
            let y0 = cy - total / 2.0 - if place == Some(Place::Replace) { if second.is_some() { rep_h / 4.0 } else { 0.0 } } else { (lh - fs) / 2.0 };
            if place == Some(Place::Replace) {
                l.viz = Some(R { x, y: y0, w: iw, h: rep_h });
            } else {
                l.text = Some((x, y0, iw));
            }
            if let Some(sh) = second {
                let r = R { x, y: y0 + first + 3.0, w: iw, h: sh };
                if below { l.viz = Some(r) } else { l.bar = Some(r) }
            }
            x += iw + GAP;
            if place == Some(Place::Beside) {
                l.viz = Some(R { x, y: cy - viz_h / 2.0, w: v.width, h: viz_h });
                x += v.width + GAP;
            }
        }
        // After the text / cover / visualizer, in every format; `x` (hence `l.w`) includes them.
        if o.btn_on && self.col.is_none() && self.m.is_some() && o.buttons.iter().any(|&b| b) {
            let s = (i * 0.42).round();
            let (bw, bh) = (btns_w(s, o.buttons), s * 1.15 + 8.0);
            l.btns = Some((R { x, y: cy - bh / 2.0, w: bw, h: bh }, s));
            x += bw + GAP;
        }
        l.w = (x - GAP + PAD).max(0.0);
        if place == Some(Place::Behind) {
            let bh = (h * v.height / 100.0).round();
            l.behind = Some(R { x: 0.0, y: cy - bh / 2.0, w: l.w, h: bh });
        }
        self.lay = l;
    }

    fn btn_at(&self, x: f32, y: f32) -> Option<usize> {
        let (r, s) = self.lay.btns?;
        Self::hit(r, s, self.o.buttons, x, y)
    }

    fn hit(r: R, s: f32, mask: [bool; 3], x: f32, y: f32) -> Option<usize> {
        let cy = r.y + r.h / 2.0;
        btn_slots(s, mask).iter().position(|&(off, w)| w > 0.0 && x >= r.x + off && x < r.x + off + w && (y - cy).abs() <= w / 2.0)
    }

    /* ----- hover card geometry ----- */

    /// (title, artist, album · app) of the hover card: empty when its line is off (the third
    /// always over the lyrics, whose header is a single row).
    fn pop_texts(m: &MediaNow, h: &Hover, lyr: bool) -> (String, String, String) {
        let pick = |on: bool, s: &str| if on { s.to_owned() } else { String::new() };
        let meta = if lyr { String::new() } else { [pick(h.album, &m.album), pick(h.app, &m.app)].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ") };
        (pick(h.title, &m.title), pick(h.artist, &m.artist), meta)
    }

    fn pop_geom(&self) -> Option<PopG> {
        let g = self.pop_geom_in(0.0)?;
        // A block of Start taller than it: the waves (or the lyrics) take the rest; or give it.
        let more = block().map_or(0.0, |b| b.1 - g.h);
        if more != 0.0 { self.pop_geom_in(more) } else { Some(g) }
    }

    /// Laid out `more` px taller than it needs.
    fn pop_geom_in(&self, more: f32) -> Option<PopG> {
        let (m, h) = (self.m.as_ref()?, &self.o.hover);
        // Everything sits `p` inside the card (the dock frame adds its own padding around it).
        let p = POP_IN;
        let w = wide(h.width) - 2.0 * p;
        // Over the lyrics the header is one compact row: a small cover, the title on one line.
        let lyr = self.lyr_shown();
        let (title, artist, meta) = Self::pop_texts(m, h, lyr);
        let layout = if lyr { Layout::Row } else { h.layout };
        let cs = if lyr { LYR_COVER.min(w) } else { h.cover_size.min(w) };
        let mut tw = if layout == Layout::Row && h.cover { w - cs - 12.0 } else { w };
        // Clear of the buttons at the top right (they reach into the padding).
        let tools = self.tools_w();
        if layout == Layout::Row && tools > 0.0 {
            tw -= tools - 4.0;
        }
        let lines = if lyr { 1 } else { h.title_lines };
        let title_h = if title.is_empty() { 0.0 } else { (text_w(&title, 14.0, 600) / tw.max(1.0)).ceil().max(1.0).min(lines as f32) * 19.0 };
        let text_h = title_h + if artist.is_empty() { 0.0 } else { 16.0 } + if meta.is_empty() { 0.0 } else { 14.0 };
        let waves = h.viz.on && h.viz_place != HPlace::Behind;
        let grow = if lyr { more.max(60.0f32.min(h.lyrics_h) - h.lyrics_h) } else if waves { more.clamp(16.0f32.min(h.viz.height) - h.viz.height, 2.0 * h.viz.height) } else { 0.0 };
        // What nothing takes: half over it, half under it.
        let spare = (more - grow).max(0.0) / 2.0;
        let top = p + spare;
        let (hh, cover, tx, ty, th, center) = match layout {
            Layout::Row => {
                let hh = if h.cover { cs.max(text_h) } else { text_h };
                (hh, h.cover.then(|| R { x: p, y: top + (hh - cs) / 2.0, w: cs, h: cs }), p + if h.cover { cs + 12.0 } else { 0.0 }, top, hh, false)
            }
            Layout::Stack => {
                let ty = top + if h.cover { cs + if text_h > 0.0 { 12.0 } else { 0.0 } } else { 0.0 };
                (ty - top + text_h, h.cover.then(|| R { x: p + ((w - cs) / 2.0).round(), y: top, w: cs, h: cs }), p, ty, text_h, true)
            }
        };
        let mut y = top + hh;
        let mut lyr_r = None;
        if lyr {
            let r = R { x: p, y: y + 8.0, w, h: h.lyrics_h + grow };
            y = r.y + r.h;
            lyr_r = Some(r);
        }
        let (vh, mut viz) = (h.viz.height + grow, None);
        if !lyr && h.viz.on && h.viz_place == HPlace::Middle {
            let r = R { x: p, y: y + 10.0, w, h: vh };
            y = r.y + r.h;
            viz = Some(r);
        }
        let prog = (h.progress && m.duration.is_some()).then(|| {
            let t = y + 10.0;
            y = t + 16.0;
            t
        });
        // The transport's row, with the lyrics button at its right end.
        let btn = (h.buttons.iter().any(|&b| b) || h.lyrics).then(|| {
            let (bw, bh) = (btns_w(h.btn_size, h.buttons), (h.btn_size * 1.15 + 8.0).max(if h.lyrics { MIC } else { 0.0 }));
            let r = R { x: p + ((w - bw) / 2.0).round(), y: y + 6.0, w: bw, h: bh };
            y = r.y + bh;
            r
        });
        let mic = btn.filter(|_| h.lyrics).map(|b| (p + w - MIC / 2.0 + 4.0, b.y + b.h / 2.0));
        if !lyr && h.viz.on && h.viz_place == HPlace::Bottom {
            let r = R { x: p, y: y + 10.0, w, h: vh };
            y = r.y + r.h;
            viz = Some(r);
        }
        if h.viz.on && h.viz_place == HPlace::Behind {
            viz = Some(R { x: p, y: p, w, h: y + spare - p });
        }
        Some(PopG { h: y + spare + p, cover, tx, ty, tw, th, title_h, center, viz, prog, btn, lyr: lyr_r, mic })
    }

    /// The progress bar (the whole row, or between the two times).
    fn pop_bar(&self) -> Option<R> {
        let t = self.pop_geom()?.prog?;
        let w = wide(self.o.hover.width) - 2.0 * POP_IN;
        Some(if self.o.hover.time {
            let lw = self.time_w();
            R { x: POP_IN + lw + 10.0, y: t, w: w - 2.0 * (lw + 10.0), h: 16.0 }
        } else {
            R { x: POP_IN, y: t, w, h: 16.0 }
        })
    }

    fn time_w(&self) -> f32 {
        let d = self.m.as_ref().and_then(|m| m.duration).unwrap_or(0.0);
        still_w(&clock(d), 11.0, 400)
    }

    fn pop_btn_at(&self, x: f32, y: f32) -> Option<usize> {
        let r = self.pop_geom()?.btn?;
        Self::hit(r, self.o.hover.btn_size, self.o.hover.buttons, x, y)
    }

    /* ----- atlas ----- */

    /// Tint of a visualizer (surface 0 card, 1 hover card): (tint, baked rainbow).
    fn viz_tint(&self, s: usize) -> Tint {
        let v = self.cfg(s);
        match v.color {
            Col::Accent => Tint::Accent,
            Col::Text if s == 1 => Tint::White,
            Col::Text => Tint::Fg,
            Col::Cover => self.cover.as_ref().map_or(Tint::Accent, |c| Tint::Rgb(c.tint)),
            Col::Custom => Tint::Rgb(v.custom),
            Col::Rainbow => Tint::None,
        }
    }

    /// Paint `specs` into an atlas (static regions cached per `epoch`), return it and the sprite numbers.
    fn atlas(&self, surf: usize, specs: &[Spec], pct: f32) -> (Image, Vec<f32>) {
        let k = self.k;
        // The waves take no room in it (`draw_waves`).
        let sizes: Vec<(u32, u32)> = specs.iter().map(|s| if matches!(s.kind, Kind::Viz(_)) { (0, 0) } else { (px(s.r.w, k), px(s.r.h, k)) }).collect();
        let (aw, ah) = (sizes.iter().map(|s| s.0).max().unwrap_or(1), sizes.iter().map(|s| s.1).sum::<u32>().max(1));
        let mut c = self.cache[surf].borrow_mut();
        if !c.as_ref().is_some_and(|c| c.0 == self.epoch && c.1 == sizes) {
            let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(aw, ah);
            let b = buf.make_mut_bytes();
            b.fill(0);
            let mut y = 0;
            for (s, &(w, h)) in specs.iter().zip(&sizes) {
                let mut cv = Cv { b: &mut *b, stride: aw as usize, ox: 0, oy: y as usize, w: w as usize, h: h as usize };
                if !s.kind.dynamic() {
                    self.paint(&mut cv, s, k, 0.0);
                }
                y += h;
            }
            *c = Some((self.epoch, sizes.clone(), buf));
        }
        let mut buf = c.as_ref().unwrap().2.clone();
        // The cached pixels are shared: copied only when something is drawn over them.
        if specs.iter().any(|s| s.kind.dynamic()) {
            let b = buf.make_mut_bytes();
            let mut y = 0u32;
            for (s, &(w, h)) in specs.iter().zip(&sizes) {
                if s.kind.dynamic() {
                    let mut cv = Cv { b: &mut *b, stride: aw as usize, ox: 0, oy: y as usize, w: w as usize, h: h as usize };
                    self.paint(&mut cv, s, k, pct);
                }
                y += h;
            }
        }
        let (mut y, mut n) = (0u32, vec![0.0; specs.len() * SP_N]);
        for (i, (s, &(w, h))) in specs.iter().zip(&sizes).enumerate() {
            // Snapped to the physical grid so the sprite lands 1:1.
            let (dx, dy) = ((s.r.x * k).round() / k, (s.r.y * k).round() / k);
            let (rgb, code) = s.tint.code();
            let (mut top, mut w, mut h) = (y as f32, w, h);
            if let Kind::Viz(v) = s.kind {
                (top, w, h) = (-1.0, px(s.r.w, k), px(s.r.h, k));
                self.waves[v].1.set((w, h));
                self.draw_waves(v);
            }
            n[i * SP_N..][..SP_N].copy_from_slice(&[0.0, top, w as f32, h as f32, dx, dy, w as f32 / k, h as f32 / k, code, rgb[0] as f32, rgb[1] as f32, rgb[2] as f32, s.op]);
            y += sizes[i].1;
        }
        (Image::from_rgba8(buf), n)
    }

    fn paint(&self, cv: &mut Cv, s: &Spec, k: f32, pct: f32) {
        let (w, h) = (cv.w as f32, cv.h as f32);
        match s.kind {
            Kind::Cover(shape_r, which) => {
                let Some(c) = &self.cover else { return };
                let src = match which {
                    0 => &c.card,
                    1 => &c.pop,
                    _ => &c.lyr,
                };
                if (src.width(), src.height()) != (cv.w as u32, cv.h as u32) {
                    return;
                }
                let r = shape_r * k;
                for (j, p) in src.as_bytes().chunks_exact(4).enumerate() {
                    let (x, y) = ((j % cv.w) as i32, (j / cv.w) as i32);
                    let cov = (0.5 - sd_rrect(x as f32 + 0.5, y as f32 + 0.5, w / 2.0, h / 2.0, w / 2.0, h / 2.0, r, r)).clamp(0.0, 1.0);
                    cv.over(x, y, [p[0], p[1], p[2]], p[3] as f32 / 255.0 * cov);
                }
            }
            Kind::Source(shape_r, a) => {
                let Some((ic, tint)) = &self.src_icon else { return };
                let r = shape_r * k;
                for y in 0..cv.h as i32 {
                    for x in 0..cv.w as i32 {
                        let cov = (0.5 - sd_rrect(x as f32 + 0.5, y as f32 + 0.5, w / 2.0, h / 2.0, w / 2.0, h / 2.0, r, r)).clamp(0.0, 1.0);
                        cv.over(x, y, *tint, a * cov);
                    }
                }
                // Centred, not stretched: the icon's longer side fills 62 % of the square.
                let f = 0.62 * w.min(h) / ic.0.max(ic.1) as f32;
                let (iw, ih) = (((ic.0 as f32 * f).round() as u32).max(1), ((ic.1 as f32 * f).round() as u32).max(1));
                let img = resample::resize(&ic.2, ic.0, ic.1, iw, ih);
                let (ox, oy) = ((cv.w as u32).saturating_sub(iw) / 2, (cv.h as u32).saturating_sub(ih) / 2);
                for (j, p) in img.as_bytes().chunks_exact(4).enumerate() {
                    cv.over((ox + j as u32 % iw) as i32, (oy + j as u32 / iw) as i32, [p[0], p[1], p[2]], p[3] as f32 / 255.0);
                }
            }
            Kind::Backdrop => {
                let Some(c) = &self.cover else { return };
                let big = resample::resize(c.tiny.as_bytes(), c.tiny.width(), c.tiny.height(), cv.w as u32, cv.h as u32);
                // The frame's corner inside its border (fluent.slint `Fl.corner`).
                let r = (crate::ui::panel_corner() - 1.0).max(0.0) * k;
                for (j, p) in big.as_bytes().chunks_exact(4).enumerate() {
                    let (x, y) = ((j % cv.w) as i32, (j / cv.w) as i32);
                    let cov = (0.5 - sd_rrect(x as f32 + 0.5, y as f32 + 0.5, w / 2.0, h / 2.0, w / 2.0, h / 2.0, r, r)).clamp(0.0, 1.0);
                    cv.over(x, y, [p[0], p[1], p[2]], p[3] as f32 / 255.0 * cov);
                }
            }
            Kind::Note => {
                let sc = w / 24.0;
                let sw = 1.8 * sc / 2.0;
                let seg = |a: (f32, f32), b: (f32, f32)| move |x: f32, y: f32| sd_seg(x, y, a.0 * sc, a.1 * sc, b.0 * sc, b.1 * sc) - sw;
                let (s1, s2, s3) = (seg((9.0, 18.0), (9.0, 5.5)), seg((9.0, 5.5), (20.0, 3.5)), seg((20.0, 3.5), (20.0, 16.0)));
                let ring = |cx: f32, cy: f32| move |x: f32, y: f32| ((x - cx * sc).hypot(y - cy * sc) - 2.5 * sc).abs() - sw;
                let (r1, r2) = (ring(6.5, 18.0), ring(17.5, 16.0));
                cv.fill(&|_| WHITE, 1.0, &|x, y| s1(x, y).min(s2(x, y)).min(s3(x, y)).min(r1(x, y)).min(r2(x, y)));
            }
            Kind::Track | Kind::Arc => {
                let rw = self.lay.art.map_or(3.0, |a| a.2) * k;
                let r = (w - rw) / 2.0;
                let (cx, cy) = (w / 2.0, h / 2.0);
                if matches!(s.kind, Kind::Track) {
                    cv.fill(&|_| WHITE, 1.0, &|x, y| ((x - cx).hypot(y - cy) - r).abs() - rw / 2.0);
                } else {
                    let v = pct.max(0.02);
                    let end = v * std::f32::consts::TAU;
                    let tip = |a: f32| (cx + r * a.sin(), cy - r * a.cos());
                    let (t0, t1) = (tip(0.0), tip(end));
                    cv.fill(&|_| WHITE, 1.0, &|x, y| {
                        let ring = ((x - cx).hypot(y - cy) - r).abs() - rw / 2.0;
                        let ang = (x - cx).atan2(cy - y).rem_euclid(std::f32::consts::TAU);
                        let arc = if ang <= end { ring } else { f32::MAX };
                        // Round caps (a butt end below 0.5 %).
                        arc.min((x - t0.0).hypot(y - t0.1) - rw / 2.0).min((x - t1.0).hypot(y - t1.1) - rw / 2.0)
                    });
                }
            }
            Kind::Viz(_) => {} // `draw_waves`
            Kind::Btns(s_icon, playing, mask) => {
                let slots = btn_slots(s_icon, mask);
                let sizes = [s_icon, s_icon * 1.15, s_icon];
                for (b, (&(off, sw), &sz)) in slots.iter().zip(&sizes).enumerate() {
                    if !mask[b] {
                        continue;
                    }
                    let cx = (off + sw / 2.0) * k;
                    let (cy, szp) = (h / 2.0, sz * k);
                    icon(cv, b, cx - szp / 2.0, cy - szp / 2.0, szp / 24.0, playing);
                }
            }
        }
    }

    /* ----- views ----- */

    fn card_view(&self) -> WData {
        let l = &self.lay;
        if l.w <= 0.0 {
            return data(0.0, &[], &[]);
        }
        let v = &self.o.viz;
        let mut specs: Vec<Spec> = Vec::new();
        let mut n = vec![0.0f32; SP0];
        n[1] = l.idle as u8 as f32;
        if let Some((x, y, w)) = l.text {
            n[2..9].copy_from_slice(&[1.0, x, y, w, l.fs, l.fs * 1.25, !l.sub.is_empty() as u8 as f32]);
        }
        n[27] = l.bold as u8 as f32;
        n[28] = l.scroll as u8 as f32;
        if let Some(b) = l.bar {
            n[9..14].copy_from_slice(&[1.0, b.x, b.y, b.w, self.pct()]);
        }
        let mut pct = self.pct();
        if let Some(b) = l.behind {
            specs.push(Spec { kind: Kind::Viz(0), r: b, tint: self.viz_tint(0), op: v.opacity / 100.0 });
        }
        if let Some((a, rad, ring)) = l.art {
            n[14..19].copy_from_slice(&[1.0, a.x, a.y, a.w, rad]);
            let inner = if ring > 0.0 { a.w - 2.0 * ring - 3.0 } else { a.w };
            let ir = R { x: a.x + (a.w - inner) / 2.0, y: a.y + (a.h - inner) / 2.0, w: inner, h: inner };
            if ring > 0.0 {
                // The ring's bg is not drawn: only the track and the arc.
                n[14] = 0.0;
                specs.push(Spec { kind: Kind::Track, r: a, tint: Tint::Fg, op: 0.22 });
                specs.push(Spec { kind: Kind::Arc, r: a, tint: Tint::Accent, op: 1.0 });
            }
            if self.cover.is_some() {
                specs.push(Spec { kind: Kind::Cover(if rad >= a.w / 2.0 { inner / 2.0 } else { rad }, 0), r: ir, tint: Tint::None, op: 1.0 });
            } else if self.src_icon.is_some() {
                specs.push(Spec { kind: Kind::Source(if rad >= a.w / 2.0 { inner / 2.0 } else { rad }, 0.22), r: ir, tint: Tint::None, op: 1.0 });
            } else {
                let s = (a.w * 0.5).round();
                specs.push(Spec { kind: Kind::Note, r: R { x: a.x + (a.w - s) / 2.0, y: a.y + (a.h - s) / 2.0, w: s, h: s }, tint: Tint::Fg, op: 1.0 });
            }
        }
        if let Some(r) = l.viz {
            specs.push(Spec { kind: Kind::Viz(0), r, tint: self.viz_tint(0), op: v.opacity / 100.0 });
        }
        if let Some((r, s)) = l.btns {
            let mask = self.o.buttons;
            specs.push(Spec { kind: Kind::Btns(s, self.playing(), mask), r, tint: Tint::Fg, op: 1.0 });
            let cy = r.y + r.h / 2.0;
            let sl = btn_slots(s, mask);
            n[19..27].copy_from_slice(&[self.hover.map_or(-1.0, |h| h as f32), cy, r.x + sl[0].0 + sl[0].1 / 2.0, r.x + sl[1].0 + sl[1].1 / 2.0, r.x + sl[2].0 + sl[2].1 / 2.0, s + 8.0, s * 1.15 + 8.0, 1.0]);
        }
        if self.hover.is_none() {
            n[19] = -1.0;
        }
        n[0] = specs.len() as f32;
        if l.art.is_none() {
            pct = 0.0;
        }
        let (img, sp) = self.atlas(0, &specs, pct);
        n.extend(sp);
        let mut d = data(l.w, &[&l.title, &l.sub], &n);
        (d.img, d.live) = (img, self.waves[0].0.clone().into());
        d
    }

    fn pop_view(&self) -> PopView {
        let h = &self.o.hover;
        let nothing = if self.es { "No suena nada" } else { crate::lang::en("Nothing playing") };
        let (Some(m), Some(g)) = (self.m.as_ref(), self.pop_geom()) else {
            let d = data(0.0, &["", "", "", "", "", nothing], &[0.0; 4]);
            // Floating, it keeps room for its pin and × at the top right.
            return PopView { d, w: wide(h.width), h: if self.floating { TOOL } else { 15.0 } };
        };
        let w = wide(h.width);
        let lyr = g.lyr.is_some();
        let mut specs: Vec<Spec> = Vec::new();
        let mut n = vec![0.0f32; POP_SP0];
        n[1] = 1.0;
        if h.backdrop && self.cover.is_some() {
            // The whole popover, inside the frame's 1 px border (WidgetPop pads us POP_PAD_X / POP_PAD_Y), as the
            // Settings preview does: not a box within the frame.
            let (px, py) = (super::POP_PAD_X - 1.0, super::POP_PAD_Y - 1.0);
            specs.push(Spec { kind: Kind::Backdrop, r: R { x: -px, y: -py, w: w + 2.0 * px, h: g.h + 2.0 * py }, tint: Tint::None, op: h.backdrop_op });
        }
        let viz = g.viz.map(|r| Spec { kind: Kind::Viz(1), r, tint: self.viz_tint(1), op: h.viz.opacity / 100.0 });
        let behind = h.viz_place == HPlace::Behind;
        if behind && let Some(s) = viz {
            specs.push(s);
        }
        if let Some(r) = g.cover {
            // The small cover over the lyrics keeps the big one's roundness.
            let rad = if lyr { (h.cover_radius * r.w / h.cover_size.max(1.0)).max(4.0) } else { h.cover_radius }.min(r.w / 2.0);
            if self.cover.is_some() {
                specs.push(Spec { kind: Kind::Cover(rad, if lyr { 2 } else { 1 }), r, tint: Tint::None, op: 1.0 });
            } else if self.src_icon.is_some() {
                specs.push(Spec { kind: Kind::Source(rad, 0.3), r, tint: Tint::None, op: 1.0 });
            } else {
                let s = (r.w * 0.5).round();
                specs.push(Spec { kind: Kind::Note, r: R { x: r.x + (r.w - s) / 2.0, y: r.y + (r.h - s) / 2.0, w: s, h: s }, tint: Tint::White, op: 1.0 });
            }
            n[25..30].copy_from_slice(&[1.0, r.x, r.y, r.w, rad]);
        }
        if !behind && let Some(s) = viz {
            specs.push(s);
        }
        if let Some(b) = g.btn.filter(|_| h.buttons.iter().any(|&b| b)) {
            specs.push(Spec { kind: Kind::Btns(h.btn_size, m.playing, h.buttons), r: b, tint: Tint::White, op: 1.0 });
            let cy = b.y + b.h / 2.0;
            let (s, sl) = (h.btn_size, btn_slots(h.btn_size, h.buttons));
            n[11..19].copy_from_slice(&[self.pop_hover.map_or(-1.0, |x| x as f32), cy, b.x + sl[0].0 + sl[0].1 / 2.0, b.x + sl[1].0 + sl[1].1 / 2.0, b.x + sl[2].0 + sl[2].1 / 2.0, s + 8.0, s * 1.15 + 8.0, 1.0]);
        }
        n[2] = g.title_h;
        n[3] = g.tx;
        n[4] = g.tw;
        n[20] = g.ty;
        n[21] = g.th;
        n[22] = g.center as u8 as f32;
        n[23] = (h.title_lines == 1 || lyr) as u8 as f32;
        n[24] = h.time as u8 as f32;
        n[30] = POP_IN;
        // The buttons at the top right (detach over the bar; the pin and × come with `floating`)
        // and the lyrics button.
        n[32] = (h.detach && !self.floating) as u8 as f32;
        if let Some((mx, my)) = g.mic {
            n[33..37].copy_from_slice(&[1.0, mx, my, lyr as u8 as f32]);
        }
        let (pos, dur) = (self.pos().unwrap_or(0.0), m.duration.unwrap_or(0.0));
        if let (Some(t), Some(b)) = (g.prog, self.pop_bar()) {
            n[5..11].copy_from_slice(&[1.0, t, if h.time { self.time_w() } else { 0.0 }, b.x, b.w, self.pct()]);
        }
        n[0] = specs.len() as f32;
        n[19] = self.cover.is_some() as u8 as f32;
        let (img, sp) = self.atlas(1, &specs, 0.0);
        n.extend(sp);
        let (title, artist, meta) = Self::pop_texts(m, h, lyr);
        let mut s: Vec<String> = vec![title, artist, meta, clock(pos), clock(dur), nothing.to_string()];
        if let Some(area) = g.lyr {
            // After the sprites: its header, then its words (lyrics.rs `view`, media.slint LyrWord).
            let sty = lyrics::Style { fs: h.lyrics_size, glow: h.lyrics_glow, jump: h.lyrics_jump };
            let lb = self.lyr.borrow_mut().view(area, sty, pos + h.lyrics_offset, m.playing, self.es, &mut n, &mut s);
            n[37] = lb as f32;
        }
        let strs: Vec<&str> = s.iter().map(String::as_str).collect();
        let mut d = data(0.0, &strs, &n);
        (d.img, d.live) = (img, self.waves[1].0.clone().into());
        PopView { d, w, h: g.h.max(8.0) }
    }
}

/// Centres of the transport buttons (x offset from the sprite box start, hit width); a button that
/// is off has width 0 and the others close up.
fn btn_slots(s: f32, mask: [bool; 3]) -> [(f32, f32); 3] {
    let widths = [s + 8.0, s * 1.15 + 8.0, s + 8.0];
    let (mut out, mut off) = ([(0.0, 0.0); 3], 0.0);
    for i in 0..3 {
        if mask[i] {
            out[i] = (off, widths[i]);
            off += widths[i] + 2.0;
        }
    }
    out
}

/// Width of the transport buttons box.
fn btns_w(s: f32, mask: [bool; 3]) -> f32 {
    btn_slots(s, mask).iter().map(|&(off, w)| off + w).fold(0.0, f32::max)
}

fn control(action: MediaAction) {
    // ponytail: a thread per click (WinRT blocks); the backend's event brings the real state back.
    std::thread::spawn(move || _ = zlagdock_core::media::now_playing::media_control(action));
}

fn px(v: f32, k: f32) -> u32 {
    (v * k).round().max(1.0) as u32
}

/// m:ss, or h:mm:ss for long tracks.
fn clock(s: f64) -> String {
    let s = s.max(0.0) as u64;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s % 3600 / 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opts_clock_geometry() {
        // Defaults, and a wrong type keeps the default.
        let d = parse(&Value::Null);
        assert_eq!((d.format, d.max_width, d.progress, d.idle_hide, d.viz.place, d.viz.style, d.viz.bands, d.viz.fps), (Format::Compact, 180.0, true, false, Place::Beside, Style::Wave, 24, 30));
        assert_eq!((d.show_title, d.show_artist, d.show_cover, d.cover_radius, d.scroll, d.buttons, d.click), (true, true, true, None, false, [true; 3], Click::None));
        // The hover defaults are today's hover card: its own waves at 85 %, 28 px, under the text.
        let h = &d.hover;
        assert_eq!((h.layout, h.width, h.cover_size, h.cover_radius, h.title_lines, h.backdrop_op, h.viz_place), (Layout::Row, 276.0, 72.0, 10.0, 2, 0.35, HPlace::Middle));
        assert_eq!((h.viz.on, h.viz.height, h.viz.opacity, h.btn_size, h.buttons), (true, 28.0, 85.0, 20.0, [true; 3]));
        let o = parse(&serde_json::json!({"format": "cover", "maxWidth": "x", "viz": {"place": "replace", "fps": 500, "color": "custom", "custom": "#102030", "bands": 8}}));
        assert_eq!((o.format, o.max_width, o.viz.fps, o.viz.bands, o.viz.custom), (Format::Cover, 180.0, 60, 8, [0x10, 0x20, 0x30]));
        // "replace" has no text to replace in Cover; the legacy "waves" format becomes compact + replace.
        assert_eq!(vplace(&o), Some(Place::Beside));
        let w = parse(&serde_json::json!({"format": "waves", "waveStyle": "bars"}));
        assert_eq!((w.format, vplace(&w), w.viz.style), (Format::Compact, Some(Place::Replace), Style::Bars));
        assert_eq!(vplace(&parse(&serde_json::json!({"viz": {"on": false}}))), None);
        // Old shape: the hover shared the card's waves (`viz.popover` gone) -> its own copy starts from them.
        let old = parse(&serde_json::json!({"viz": {"style": "dots", "bands": 12, "color": "rainbow", "popover": true}}));
        assert_eq!((old.hover.viz.on, old.hover.viz.style, old.hover.viz.bands, old.hover.viz.color), (true, Style::Dots, 12, Col::Rainbow));
        assert!(!parse(&serde_json::json!({"viz": {"popover": false}})).hover.viz.on);
        assert!(!parse(&serde_json::json!({"viz": {"on": false}})).hover.viz.on);
        // New shape: the two visualizers are independent, and the card's `on` no longer hides the hover's.
        let n = parse(&serde_json::json!({"viz": {"on": false, "style": "bars"}, "hover": {"layout": "stack", "title": false, "titleLines": 9, "buttons": {"play": false}, "viz": {"on": true, "place": "behind", "bands": 10, "fps": "x"}}}));
        assert_eq!((n.viz.on, n.viz.style, n.hover.viz.on, n.hover.viz.style, n.hover.viz.bands, n.hover.viz.fps, n.hover.viz_place), (false, Style::Bars, true, Style::Wave, 10, 30, HPlace::Behind));
        assert_eq!((n.hover.layout, n.hover.title, n.hover.title_lines, n.hover.buttons, n.buttons), (Layout::Stack, false, 3, [true, false, true], [true; 3]));
        // Card options: no text lines makes it the cover layout.
        let c = parse(&serde_json::json!({"showTitle": false, "showArtist": false, "coverRadius": 120, "textOverflow": "scroll", "click": "next", "buttons": {"prev": false}}));
        assert_eq!((cover_like(&c), c.cover_radius, c.scroll, c.click, c.buttons), (true, Some(50.0), true, Click::Next, [false, true, true]));
        assert!(!cover_like(&parse(&Value::Null)));
        // Card buttons master switch: off by default, old "controls" saves migrate to on, an explicit `on` wins.
        assert!(!c.btn_on && !parse(&Value::Null).btn_on);
        assert!(parse(&serde_json::json!({"format": "controls"})).btn_on);
        assert!(parse(&serde_json::json!({"format": "controls", "buttons": {"prev": false}})).btn_on);
        assert!(!parse(&serde_json::json!({"format": "controls", "buttons": {"on": false}})).btn_on);
        assert!(parse(&serde_json::json!({"format": "cover", "buttons": {"on": true}})).btn_on);
        assert_eq!((clock(65.4), clock(3725.0)), ("1:05".into(), "1:02:05".into()));
        // Buttons that are off close up the others.
        assert_eq!(btn_slots(20.0, [false, true, true]), [(0.0, 0.0), (0.0, 31.0), (33.0, 28.0)]);
        assert_eq!(btns_w(20.0, [true; 3]), 2.0 * 28.0 + 31.0 + 4.0);
        assert_eq!(btns_w(20.0, [false; 3]), 0.0);
        // The vivid colour of a flat red: red hue, lightness lifted into 58-72 %.
        let red: Vec<u8> = (0..4).flat_map(|_| [200u8, 20, 20, 255]).collect();
        let c = vivid(&red);
        assert!(c[0] > c[1] && c[0] > c[2]);
        // A bar of full level fills its column; zero draws a dot-sized capsule.
        let (mut b, v) = (vec![0u8; 8 * 8 * 4], parse(&Value::Null).viz);
        let mut cv = Cv { b: &mut b, stride: 8, ox: 0, oy: 0, w: 8, h: 8 };
        draw_viz(&mut cv, &Viz { style: Style::Classic, ..v }, &[1.0, 0.0], 1.0, false);
        assert_eq!(b[(4 * 8 + 1) * 4 + 3], 255);
        assert_eq!(b[(2 * 8 + 5) * 4 + 3], 0);
    }
}
