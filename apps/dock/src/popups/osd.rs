//! ZLagDock's on-screen indicator: a pill over the bar, centred on the monitor of the pointer, like
//! Windows 11's volume one (osd.slint). It shows for 2 s after the last change (longer while the
//! pointer is on it) and fades. What shows it, each with its option:
//! - `osdVolume`: the volume keys. ZLagDock takes them (keyhook.rs swallows them, so Windows' own
//!   indicator never shows on top of this one) and changes the default output's volume itself, by
//!   Windows' 2 % step; Volume up or down unmutes, Mute toggles. Its slider can be dragged, its
//!   speaker mutes, the wheel over it moves it.
//! - `osdMic`: the microphone in use muted or unmuted, from anywhere (`Event::Sound`). Not when
//!   only the microphones in use changed (a call started on a headset): the apps using one must be
//!   the same in both readings.
//! - `osdToggles`: Wi-Fi, Bluetooth, Keep awake, dark mode or the desktop icons turned on or off
//!   from the bar (its tray icons' clicks, its menu): those places [`post`] a [`Note`], from any
//!   thread. Not from a panel's own switch: the panel already shows it.
//!
//! The volume is set on one worker thread (COM), a key's burst merged into one call. One `Layered`
//! window made on the first note, kept while notes come, dropped after its fade; nothing runs
//! while none shows.
use crate::platform::{self, Layered, Msg};
use zlagdock_core::settings::Position;
use crate::ui::OsdUi;
use zlagdock_core::media::volume::{self, Sound};
use zlagdock_core::settings::Settings;
use slint::ComponentHandle;
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HWND, POINT, RECT, SIZE};

/// Window margin around the box, for its shadow (logical px).
const PAD: f32 = 16.0;
/// The box: its height, the volume one's width, and a text one's: the glyph's room before the
/// text and the margin after it (osd.slint).
const H: f32 = 46.0;
const VOL_W: f32 = 192.0;
const TEXT_X: f32 = 46.0;
const TEXT_END: f32 = 18.0;
const TEXT_PX: f32 = 14.0;
/// Between the bar and the box; and where the bar's edge is taken to be while the dock is hidden
/// (a fullscreen app): this far up from the monitor's bottom (or down from its top).
const GAP: f32 = 12.0;
const NO_BAR: f32 = 48.0;
/// How long it stays after the last change, and its fade out (the slint's 167 ms and a margin).
const SHOW: Duration = Duration::from_millis(2000);
const OUT: Duration = Duration::from_millis(220);
/// Windows' volume step (a key press, a wheel notch).
const STEP: f32 = 0.02;
/// After a change here, `Event::Sound` readings older than it don't move the slider back.
const HOLD: Duration = Duration::from_millis(600);

/// A switch [`Note::Toggle`] reports.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Wifi,
    Bluetooth,
    Awake,
    Dark,
    /// The desktop's icons; "on" is shown.
    Icons,
}

/// What the indicator shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Note {
    /// The default output's volume (its value is the indicator's own, kept up to date).
    Volume,
    /// The microphone in use is muted (true) or not.
    Mic(bool),
    Toggle(Kind, bool),
}

static POSTED: Mutex<Vec<Note>> = Mutex::new(Vec::new());

/// From any thread: show `note` (if its option is on) once the loop runs.
pub fn post(note: Note) {
    POSTED.lock().unwrap().push(note);
    _ = slint::invoke_from_event_loop(|| {}); // wake the loop
}

/// The notes posted since the last call (app.rs hands them to [`Osd::note`]).
pub fn take_posted() -> Vec<Note> {
    std::mem::take(&mut *POSTED.lock().unwrap())
}

/// Where it shows: the monitor (physical px), its scale and refresh rate, the bar's rect (None:
/// hidden) and the screen edge the bar is at.
#[derive(Clone, Copy)]
pub struct Place {
    pub mon: RECT,
    pub scale: f32,
    pub hz: u32,
    pub bar: Option<RECT>,
    pub edge: Position,
}

impl Place {
    /// Under a top bar; else at the bottom (over a bottom bar, or where one would be beside a
    /// bar at the left or right edge, as Windows puts it).
    fn top(&self) -> bool {
        self.edge == Position::Top
    }
}

/// The window's top-left for a box `w` × `h` (physical px, the shadow's margin `pad` around it):
/// centred on the monitor, `gap` from the bar's edge (or from where it would be).
fn position(at: &Place, w: i32, h: i32, pad: i32, gap: i32, no_bar: i32) -> POINT {
    let m = at.mon;
    let x = (m.left + m.right) / 2 - w / 2 - pad;
    let bar = at.bar.filter(|_| !at.edge.vertical());
    let y = if at.top() {
        let edge = bar.map_or(m.top + no_bar, |b| b.bottom);
        edge + gap - pad
    } else {
        let edge = bar.map_or(m.bottom - no_bar, |b| b.top);
        edge - gap - h - pad
    };
    POINT { x, y }
}

/// A note's glyph (a path in a 24 × 24 box), whether it's crossed out, and its text.
fn look(n: Note, es: bool) -> (&'static str, bool, &'static str) {
    let t = crate::lang::tr(es);
    const MIC: &str = "M12 3.5a3 3 0 0 1 3 3v5a3 3 0 0 1-6 0v-5a3 3 0 0 1 3-3z M5.5 11.5a6.5 6.5 0 0 0 13 0 M12 18v3";
    const WIFI: &str = "M2.5 9a14 14 0 0 1 19 0 M5.5 12.5a9.5 9.5 0 0 1 13 0 M8.5 16a5 5 0 0 1 7 0 M12 19.5h.01";
    const BT: &str = "M7 7.5l10 9-5 4.5V3l5 4.5-10 9";
    const CUP: &str = "M4.5 9h12v5a5 5 0 0 1-5 5h-2a5 5 0 0 1-5-5z M16.5 10.5h1.5a2.5 2.5 0 0 1 0 5h-1.5 M8 3.5v2.5 M11 3.5v2.5 M14 3.5v2.5";
    const MOON: &str = "M20 14.5A8 8 0 1 1 9.5 4a6.5 6.5 0 0 0 10.5 10.5z";
    const SUN: &str = "M12 7.5a4.5 4.5 0 1 0 0 9a4.5 4.5 0 0 0 0-9z M12 2v2 M12 20v2 M2 12h2 M20 12h2 M4.9 4.9l1.4 1.4 M17.7 17.7l1.4 1.4 M4.9 19.1l1.4-1.4 M17.7 6.3l1.4-1.4";
    const DESKTOP: &str = "M3 4.5h18v11.5H3z M8.5 20h7 M12 16v4";
    match n {
        Note::Volume => ("", false, ""),
        Note::Mic(true) => (MIC, true, t("Microphone muted", "Micrófono silenciado")),
        Note::Mic(false) => (MIC, false, t("Microphone on", "Micrófono activado")),
        Note::Toggle(Kind::Wifi, on) => (WIFI, !on, if on { t("Wi-Fi on", "Wi-Fi activado") } else { t("Wi-Fi off", "Wi-Fi desactivado") }),
        Note::Toggle(Kind::Bluetooth, on) => (BT, !on, if on { t("Bluetooth on", "Bluetooth activado") } else { t("Bluetooth off", "Bluetooth desactivado") }),
        Note::Toggle(Kind::Awake, on) => (CUP, !on, if on { t("Keep awake: on", "No suspender el PC: activado") } else { t("Keep awake: off", "No suspender el PC: desactivado") }),
        Note::Toggle(Kind::Dark, true) => (MOON, false, t("Dark mode on", "Modo oscuro activado")),
        Note::Toggle(Kind::Dark, false) => (SUN, false, t("Dark mode off", "Modo oscuro desactivado")),
        Note::Toggle(Kind::Icons, on) => (DESKTOP, !on, if on { t("Desktop icons shown", "Iconos del escritorio visibles") } else { t("Desktop icons hidden", "Iconos del escritorio ocultos") }),
    }
}

/// The note is on (its option).
fn wanted(n: Note, s: &Settings) -> bool {
    match n {
        Note::Volume => s.osd_volume,
        Note::Mic(_) => s.osd_mic,
        Note::Toggle(..) => s.osd_toggles,
    }
}

/// The volume after `steps` key presses up (down, negative) from `v`: on Windows' 2 % grid.
fn stepped(v: f32, steps: i32) -> f32 {
    (((v / STEP).round() + steps as f32) * STEP).clamp(0.0, 1.0)
}

/// What the window's controls asked (its callbacks run inside `Layered::forward`).
#[derive(Clone, Copy)]
enum Ask {
    Volume(f32),
    Mute,
}

struct Open {
    ui: OsdUi,
    layer: Layered,
    note: Note,
    at: Place,
    /// Gone (fading) from then, unless the pointer is on it.
    until: Instant,
    inside: bool,
    asked: Rc<Cell<Option<Ask>>>,
    /// Made but not faded in yet.
    fresh: bool,
}

#[derive(Default)]
pub struct Osd {
    open: Option<Open>,
    /// Gone, fading out.
    dying: Option<(Open, Instant)>,
    /// The default output's (volume, muted) as last known: `Event::Sound`, or set here.
    vol: Option<(f32, bool)>,
    /// When the volume was last set here.
    vol_set: Option<Instant>,
    /// The microphone as last pushed: (muted, the apps using one); None before the first push.
    mic: Option<(Option<bool>, Vec<String>)>,
    /// The volume worker, made on the first change.
    tx: Option<Sender<(Option<f32>, Option<bool>)>>,
}

/// Sets the default output's volume and mute; a burst's calls merged, the latest values win.
fn worker(rx: Receiver<(Option<f32>, Option<bool>)>) {
    while let Ok(first) = rx.recv() {
        let (mut v, mut m) = first;
        for (v2, m2) in rx.try_iter() {
            (v, m) = (v2.or(v), m2.or(m));
        }
        volume::sound_set(volume::Target::Output, None, v, m);
    }
}

impl Osd {
    /// The volume keys (keyhook.rs `take_volume`): `steps` up (down, negative), `mutes` presses
    /// of Mute. Changes the volume and shows it.
    pub fn keys(&mut self, steps: i32, mutes: u32, at: Option<Place>, s: &Settings) {
        // Not known yet (no push so far): read once. Quick (COM, no device enumeration).
        let (v, m) = self.vol.or_else(|| volume::sound_state(false).map(|n| (n.volume, n.muted))).unwrap_or((0.5, false));
        let (nv, nm) = if steps != 0 { (stepped(v, steps), false) } else { (v, m) };
        let nm = if mutes % 2 == 1 { !nm } else { nm };
        self.set(nv, nm, steps != 0, nm != m);
        self.note(Note::Volume, at, s);
    }

    /// Set the output to (`v`, `m`), sending the parts that changed (`vol`, `mute`).
    fn set(&mut self, v: f32, m: bool, vol: bool, mute: bool) {
        self.vol = Some((v, m));
        self.vol_set = Some(Instant::now());
        if let Some(o) = self.open.as_ref().filter(|o| o.note == Note::Volume) {
            o.ui.set_volume(v);
            o.ui.set_muted(m);
        }
        if !vol && !mute {
            return;
        }
        let tx = self.tx.get_or_insert_with(|| {
            let (tx, rx) = channel();
            std::thread::spawn(move || worker(rx));
            tx
        });
        _ = tx.send((vol.then_some(v), mute.then_some(m)));
    }

    /// `Event::Sound`: the volume it shows follows; the microphone muted or unmuted shows it.
    pub fn sound(&mut self, n: &Sound, at: Option<Place>, s: &Settings) {
        if !self.vol_set.is_some_and(|t| t.elapsed() < HOLD) {
            self.vol = Some((n.volume, n.muted));
            if let Some(o) = self.open.as_ref().filter(|o| o.note == Note::Volume) {
                o.ui.set_volume(n.volume);
                o.ui.set_muted(n.muted);
            }
        }
        let now = (n.mic_muted, n.mic_apps.clone());
        if let Some((Some(was), apps)) = &self.mic
            && let Some(muted) = now.0
            && muted != *was
            && *apps == now.1
        {
            self.note(Note::Mic(muted), at, s);
        }
        self.mic = Some(now);
    }

    /// Show `n` (if its option is on) at `at`: in the window that shows, or a new one.
    pub fn note(&mut self, n: Note, at: Option<Place>, s: &Settings) {
        let Some(at) = at.filter(|_| wanted(n, s)) else { return };
        // Another monitor or scale: a new window there.
        if self.open.as_ref().is_some_and(|o| o.at.mon != at.mon || o.at.scale != at.scale) {
            self.close();
        }
        let es = crate::lang::is_es(&s.lang);
        let (glyph, slash, text) = look(n, es);
        let w = match n {
            Note::Volume => VOL_W,
            _ => (TEXT_X + crate::widgets::text_w(text, TEXT_PX, 400) + TEXT_END).ceil(),
        };
        if self.open.is_none() {
            self.dying = None;
            let (ui, win) = platform::create(|| OsdUi::new().unwrap());
            ui.show().unwrap();
            crate::ui::panel(&ui);
            let asked: Rc<Cell<Option<Ask>>> = Default::default();
            let a = asked.clone();
            ui.on_set_volume(move |v| a.set(Some(Ask::Volume(v))));
            let a = asked.clone();
            ui.on_toggle_mute(move || a.set(Some(Ask::Mute)));
            ui.set_pad(PAD);
            ui.set_top(at.top());
            let layer = Layered::new(win);
            self.open = Some(Open { ui, layer, note: n, at, until: Instant::now(), inside: false, asked, fresh: true });
        }
        let Some(o) = self.open.as_mut() else { return };
        o.note = n;
        o.at.bar = at.bar;
        o.until = Instant::now() + SHOW;
        o.ui.set_slider(n == Note::Volume);
        o.ui.set_glyph(glyph.into());
        o.ui.set_slash(slash);
        o.ui.set_text(text.into());
        if let Some((v, m)) = self.vol.filter(|_| n == Note::Volume) {
            o.ui.set_volume(v);
            o.ui.set_muted(m);
        }
        let k = at.scale;
        let px = |v: f32| (v * k).round() as i32;
        let (bw, bh, pad) = (px(w), px(H), px(PAD));
        let pos = position(&at, bw, bh, pad, px(GAP), px(NO_BAR));
        let fresh = o.fresh;
        o.layer.place(pos, SIZE { cx: bw + 2 * pad, cy: bh + 2 * pad }, k);
        if fresh {
            o.layer.render();
            o.layer.show(true);
        } else {
            o.layer.raise();
        }
    }

    fn close(&mut self) {
        if let Some(o) = self.open.take() {
            o.ui.set_shown(false);
            o.layer.click_through();
            self.dying = Some((o, Instant::now()));
        }
    }

    /// Settings changed: a note whose option is now off goes at once.
    pub fn settings(&mut self, s: &Settings) {
        if self.open.as_ref().is_some_and(|o| !wanted(o.note, s)) {
            self.close();
        }
    }

    pub fn owns(&self, h: HWND) -> bool {
        self.open.as_ref().is_some_and(|o| o.layer.hwnd == h)
    }

    /// Input on its window: the pointer to Slint (the speaker, the slider), the wheel moves the
    /// volume; while the pointer is on it, it stays.
    pub fn msg(&mut self, m: Msg) {
        let Some(o) = &mut self.open else { return };
        match m {
            Msg::Move(..) => o.inside = true,
            Msg::Leave => {
                o.inside = false;
                o.until = o.until.max(Instant::now() + SHOW / 2);
            }
            _ => {}
        }
        if let Msg::Wheel(d, ..) = m {
            if o.note == Note::Volume
                && let Some((v, muted)) = self.vol
            {
                let nv = stepped(v, d.signum());
                self.set(nv, false, true, muted);
            }
            return;
        }
        o.layer.forward(m, o.at.scale);
        match o.asked.take() {
            Some(Ask::Volume(v)) => {
                let muted = self.vol.is_some_and(|x| x.1);
                self.set(v, false, true, muted); // moving it unmutes, like Windows' own
            }
            Some(Ask::Mute) => {
                let (v, muted) = self.vol.unwrap_or((0.5, false));
                self.set(v, !muted, false, true);
            }
            None => {}
        }
    }

    /// Each frame: draw, fade in once the first frame is up, fade out when its time is over.
    pub fn frame(&mut self) {
        if let Some((d, since)) = &mut self.dying {
            d.layer.render();
            if since.elapsed() >= OUT {
                self.dying = None;
            }
        }
        let Some(o) = &mut self.open else { return };
        o.layer.render();
        if o.fresh {
            o.fresh = false;
            o.ui.set_shown(true);
        }
        if !o.inside && Instant::now() >= o.until {
            self.close();
        }
    }

    /// When it's due to fade (the loop sleeps until then).
    pub fn next_wake(&self) -> Option<Instant> {
        self.open.as_ref().filter(|o| !o.inside).map(|o| o.until)
    }

    /// The refresh rate to animate at while it fades (None: still).
    pub fn animating(&self) -> Option<u32> {
        let o = self.open.as_ref().filter(|o| o.fresh || o.layer.win.has_active_animations()).map(|o| o.at.hz);
        o.or(self.dying.as_ref().map(|d| d.0.at.hz))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(l: i32, t: i32, r: i32, b: i32) -> RECT {
        RECT { left: l, top: t, right: r, bottom: b }
    }

    #[test]
    fn over_the_bar_centred_on_the_monitor() {
        let mon = rect(0, 0, 1920, 1080);
        let at = |bar: Option<RECT>, top: bool| Place { mon, scale: 1.0, hz: 60, bar, edge: if top { Position::Top } else { Position::Bottom } };
        // The box (192 × 46) 12 px over the bar's top; the window 16 px bigger all round.
        let p = position(&at(Some(rect(600, 1030, 1320, 1072)), false), 192, 46, 16, 12, 48);
        assert_eq!((p.x, p.y), (960 - 96 - 16, 1030 - 12 - 46 - 16));
        // A bar at the top: under it.
        let p = position(&at(Some(rect(600, 8, 1320, 50)), true), 192, 46, 16, 12, 48);
        assert_eq!(p.y, 50 + 12 - 16);
        // The dock hidden (fullscreen): as if its edge were 48 px in.
        let p = position(&at(None, false), 192, 46, 16, 12, 48);
        assert_eq!(p.y, 1080 - 48 - 12 - 46 - 16);
        // A second monitor left of the primary.
        let p = position(&Place { mon: rect(-1920, 0, 0, 1080), ..at(None, false) }, 192, 46, 16, 12, 48);
        assert_eq!(p.x, -960 - 96 - 16);
        // A bar at the left edge: at the bottom, as with no bar there.
        let p = position(&Place { edge: Position::Left, ..at(Some(rect(0, 0, 60, 1080)), false) }, 192, 46, 16, 12, 48);
        assert_eq!(p.y, 1080 - 48 - 12 - 46 - 16);
    }

    #[test]
    fn volume_steps_on_windows_grid() {
        let near = |a: f32, b: f32| (a - b).abs() < 1e-5;
        assert!(near(stepped(0.5, 1), 0.52));
        assert!(near(stepped(0.5, -3), 0.44));
        assert!(near(stepped(0.513, 1), 0.54)); // 0.513 is 0.52 on the grid
        assert_eq!(stepped(0.99, 5), 1.0);
        assert_eq!(stepped(0.01, -2), 0.0);
    }

    #[test]
    fn every_note_has_its_words_and_option() {
        let s = Settings::default();
        for n in [Note::Mic(true), Note::Mic(false), Note::Toggle(Kind::Wifi, true), Note::Toggle(Kind::Bluetooth, false), Note::Toggle(Kind::Awake, true), Note::Toggle(Kind::Dark, false), Note::Toggle(Kind::Icons, true)] {
            for es in [false, true] {
                let (glyph, _, text) = look(n, es);
                assert!(!glyph.is_empty() && !text.is_empty(), "{n:?}");
            }
            assert!(wanted(n, &s), "on by default: {n:?}");
        }
        assert!(look(Note::Mic(true), true).1 && !look(Note::Mic(false), true).1); // muted: crossed out
        let off = Settings { osd_toggles: false, ..Settings::default() };
        assert!(!wanted(Note::Toggle(Kind::Dark, true), &off) && wanted(Note::Mic(true), &off));
    }
}
