//! Keep awake ("No suspender el PC"): the PC kept from sleeping (and, unless asked otherwise, the screen
//! from turning off), as PowerToys Awake does. Session state the dock owns, not a setting: every
//! run starts with it off, like Windows' own requests. One state for everything that shows or
//! changes it:
//! - the bar's menu (`Cmd::Switch`) and the battery icon's "awake" click turn it on until it's
//!   turned off ([`set`], [`toggle`]);
//! - its tray icon (tray.rs), a cup, turns it on or off with a click, and its tooltip says until when;
//! - that icon's panel (widgets/awake.rs) also turns it on for a while ([`keep_for`]) or until
//!   a time of day ([`keep_until`]), and says whether the screen may turn off meanwhile
//!   ([`set_screen`]).
//!
//! Each on / off shows the on-screen indicator (popups/osd.rs, `osdToggles`), except one made from
//! the panel ([`quietly`]): it already shows it (osd.rs's rule). A timed one
//! ending by itself shows it, whoever turned it on.
//!
//! Who hears a change: every change bumps [`version`]. The tray compares it in its `frame` (which runs
//! after every message and timer the loop wakes for) and redraws its cup; the panel's widget folds a
//! changed `version` into its `next_wake` as due at once (as an `Inbox` does), so the registry asks
//! its view again. Nothing polls: a change made anywhere on the UI thread is followed by a frame.
//!
//! A timed one ends by itself: a one-shot `slint::Timer` at its end wakes the loop (the loop
//! sleeps until Slint's next timer), and before it at each minute left, a change too: the cup and
//! the panel say them. The end is wall-clock time (`SystemTime`), so "until 15:30"
//! stays 15:30 across a resume from sleep or a clock change: [`check`] (each tray frame, the
//! widget's wakes) ends it when the clock is past it even if the timer, which counts the loop's
//! monotonic time, hasn't fired yet.
//!
//! The request belongs to the thread that makes it (`toggles::keep_awake`): this is the UI
//! thread's, which lives as long as the dock, and it ends with it.
use crate::popups::osd;
use zlagdock_core::sources::toggles;
use slint::Timer;
use std::cell::Cell;
use std::time::{Duration, SystemTime};
use windows::Win32::Foundation::SYSTEMTIME;
use windows::Win32::Globalization::{GetTimeFormatEx, TIME_NOSECONDS};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::core::PCWSTR;

/// How it's on.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Mode {
    #[default]
    Off,
    /// Until it's turned off.
    Forever,
    /// For this many minutes from when it was picked (it ends at [`end`]).
    For(u32),
    /// Until a time of day ([`end`]).
    Until,
}

/// The quick choices, minutes (the panel's buttons and the icon's click's durations).
pub const DURATIONS: [u32; 4] = [30, 60, 120, 240];

/// A timer that fires this close to the end (wall clock vs. the loop's clock) ends it.
const SLACK: Duration = Duration::from_millis(250);

#[derive(Clone, Copy, PartialEq, Debug)]
struct State {
    mode: Mode,
    /// When it ends by itself (None: off, or until it's turned off).
    end: Option<SystemTime>,
    /// The screen is kept on too (else it may turn off as usual while the PC stays awake).
    screen: bool,
}

thread_local! {
    static ST: Cell<State> = const { Cell::new(State { mode: Mode::Off, end: None, screen: true }) };
    static GEN: Cell<u32> = const { Cell::new(0) };
    /// The latest arming of the end's timer: an earlier one that fires does nothing.
    static ARMED: Cell<u32> = const { Cell::new(0) };
    /// Inside [`quietly`]: no on-screen indicator.
    static QUIET: Cell<bool> = const { Cell::new(false) };
}

/// How it's on now (always `Off` off the UI thread).
pub fn mode() -> Mode {
    ST.get().mode
}

/// Kept awake now (always false off the UI thread).
pub fn on() -> bool {
    mode() != Mode::Off
}

/// When it ends by itself (None: off, or until it's turned off).
pub fn end() -> Option<SystemTime> {
    ST.get().end
}

/// The screen is kept on too (the default) while it's on.
pub fn screen() -> bool {
    ST.get().screen
}

/// Bumped on every change (mode, end, screen): the tray and the panel compare it.
pub fn version() -> u32 {
    GEN.get()
}

/// The time left until it ends by itself (None: off, or until it's turned off).
pub fn left() -> Option<Duration> {
    Some(end()?.duration_since(SystemTime::now()).unwrap_or_default())
}

/// UI thread only. On: until it's turned off (already on, it stays as it is); off: off.
pub fn set(on: bool) {
    if !on {
        put(Mode::Off, None, screen());
    } else if !self::on() {
        put(Mode::Forever, None, screen());
    }
}

pub fn toggle() {
    set(!on());
}

/// On for `min` minutes from now (None: until it's turned off).
pub fn keep_for(min: Option<u32>) {
    match min {
        Some(m) => put(Mode::For(m), Some(SystemTime::now() + Duration::from_secs(u64::from(m) * 60)), screen()),
        None => put(Mode::Forever, None, screen()),
    }
}

/// On until the next `min_of_day` (local time, minutes since midnight): later today, else tomorrow.
pub fn keep_until(min_of_day: u32) {
    let (now_min, now_sec) = now_local();
    let secs = secs_until(now_min, now_sec, min_of_day);
    put(Mode::Until, Some(SystemTime::now() + Duration::from_secs(secs)), screen());
}

/// Whether the screen is kept on too; applies at once if it's on.
pub fn set_screen(on: bool) {
    let s = ST.get();
    put(s.mode, s.end, on);
}

/// Runs `f`, whose changes show no on-screen indicator: for the icon's panel, which shows the
/// change itself. Everything else (the bar's menu, the tray's cup, the battery's
/// click) calls the functions above directly and shows it.
pub fn quietly<R>(f: impl FnOnce() -> R) -> R {
    let was = QUIET.replace(true);
    let r = f();
    QUIET.set(was);
    r
}

/// Ends it if its time has come by the wall clock (a resume, a clock change, a late timer).
/// Cheap: the tray calls it every frame.
pub fn check() {
    if on() && left().is_some_and(|l| l <= SLACK) {
        put(Mode::Off, None, screen());
    }
}

/// Until the minutes left (rounded up) change, from `left`: to the next whole minute left, and a
/// hair past it; at the end at the latest.
fn next_tick(left: Duration) -> Duration {
    let ms = (left.as_millis() % 60_000) as u64;
    Duration::from_millis((if ms == 0 { 60_000 } else { ms }) + 10).min(left)
}

/// Wakes the loop when the minutes left until `end` change, and at it (None: at no time). Each call makes the earlier ones do nothing, so
/// no timer is restarted or stopped from inside its own callback.
fn arm(end: Option<SystemTime>) {
    let id = ARMED.get().wrapping_add(1);
    ARMED.set(id);
    if let Some(e) = end {
        Timer::single_shot(next_tick(e.duration_since(SystemTime::now()).unwrap_or_default()), move || fire(id));
    }
}

/// Arming `id` fired: over, or a minute less left (or the wall clock was moved back).
fn fire(id: u32) {
    if ARMED.get() != id {
        return;
    }
    match left() {
        Some(l) if l > SLACK => {
            GEN.set(GEN.get().wrapping_add(1));
            arm(ST.get().end);
        }
        Some(_) => put(Mode::Off, None, screen()),
        None => {}
    }
}

fn put(mode: Mode, end: Option<SystemTime>, screen: bool) {
    let end = if mode == Mode::Off { None } else { end };
    let was = ST.get();
    let now = State { mode, end, screen };
    if was == now {
        return;
    }
    ST.set(now);
    GEN.set(GEN.get().wrapping_add(1));
    let (on, was_on) = (mode != Mode::Off, was.mode != Mode::Off);
    if on != was_on || (on && screen != was.screen) {
        toggles::keep_awake(on, screen);
    }
    if end != was.end {
        arm(end);
    }
    if on != was_on && !QUIET.get() {
        osd::post(osd::Note::Toggle(osd::Kind::Awake, on));
    }
}

/// Local time now: (minutes since midnight, seconds into the minute).
pub fn now_local() -> (u32, u32) {
    let t = unsafe { GetLocalTime() };
    (u32::from(t.wHour) * 60 + u32::from(t.wMinute), u32::from(t.wSecond))
}

/// From `now_min`:`now_sec` (local) to the next `at` (minutes since midnight), in seconds: later
/// today, else tomorrow (the same minute as now: a day ahead).
pub fn secs_until(now_min: u32, now_sec: u32, at: u32) -> u64 {
    let d = (at % 1440 + 1440 - now_min % 1440) % 1440;
    let d = if d == 0 { 1440 } else { d };
    u64::from(d) * 60 - u64::from(now_sec.min(59))
}

/// The local time of day (hour, minute) `ahead_s` seconds after `now_s` seconds since midnight,
/// rounded to the minute.
fn end_hm(now_s: i64, ahead_s: i64) -> (u16, u16) {
    let m = (now_s + ahead_s + 30).div_euclid(60).rem_euclid(1440);
    ((m / 60) as u16, (m % 60) as u16)
}

/// The local time of day (minutes since midnight) at `t` (DST changes ahead aren't applied).
pub fn min_of_day(t: SystemTime) -> u32 {
    let (now_min, now_sec) = now_local();
    let now = SystemTime::now();
    let ahead = match t.duration_since(now) {
        Ok(d) => d.as_secs() as i64,
        Err(e) => -(e.duration().as_secs() as i64),
    };
    let (h, m) = end_hm(i64::from(now_min) * 60 + i64::from(now_sec), ahead);
    u32::from(h) * 60 + u32::from(m)
}

/// A time of day (minutes since midnight) as the locale writes it, without seconds ("15:30",
/// "3:30 PM").
pub fn hm_text(min_of_day: u32, es: bool) -> String {
    let mut st: SYSTEMTIME = unsafe { GetLocalTime() };
    st.wHour = ((min_of_day / 60) % 24) as u16;
    st.wMinute = (min_of_day % 60) as u16;
    st.wSecond = 0;
    st.wMilliseconds = 0;
    let loc: Vec<u16> = crate::lang::locale(es).encode_utf16().chain([0]).collect();
    let mut buf = [0u16; 32];
    let n = unsafe { GetTimeFormatEx(PCWSTR(loc.as_ptr()), TIME_NOSECONDS, Some(&st), PCWSTR::null(), Some(&mut buf)) };
    if n <= 1 {
        return format!("{}:{:02}", st.wHour, st.wMinute);
    }
    String::from_utf16_lossy(&buf[..n as usize - 1])
}

/// Its end as the locale writes it (None: off, or until it's turned off).
pub fn end_text(es: bool) -> Option<String> {
    end().map(|e| hm_text(min_of_day(e), es))
}

/// A while, short: "25 min", "1 h", "1 h 5 min" (minutes rounded up: never "0 min").
pub fn span_text(d: Duration) -> String {
    let m = d.as_secs().div_ceil(60).max(1);
    match (m / 60, m % 60) {
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{h} h"),
        (h, m) => format!("{h} h {m} min"),
    }
}

/// Spanish says "la 1:00" but "las 15:30".
fn las(t: &str) -> &'static str {
    if t.starts_with("1:") || t.starts_with("01:") { "la" } else { "las" }
}

/// "Until 15:30" (`t`: the time as written).
pub fn until_text(t: &str, es: bool) -> String {
    if es { format!("Hasta {} {t}", las(t)) } else { format!("{} {t}", crate::lang::en("Until")) }
}

/// What the state is, in a line: "Desactivado", "Activado", "Hasta las 15:30 (25 min)". `end`: its
/// end as written; `left`: the time left as written.
pub fn state_line(mode: Mode, end: Option<&str>, left: Option<&str>, es: bool) -> String {
    let t = crate::lang::tr(es);
    match (mode, end) {
        (Mode::Off, _) => t("Off", "Desactivado").into(),
        (Mode::Forever, _) | (_, None) => t("On", "Activado").into(),
        (_, Some(e)) => match left {
            Some(l) => format!("{} ({l})", until_text(e, es)),
            None => until_text(e, es),
        },
    }
}

/// The tray cup's tooltip: whether it's on, until when, and what its click does, if it's to turn it
/// on or off (`click`).
pub fn tip(click: bool, es: bool) -> String {
    let t = crate::lang::tr(es);
    let state = match (on(), end_text(es)) {
        (false, _) => t("Keep awake: off", "No suspender el PC: desactivado").to_string(),
        (true, None) => t("Keep awake: on", "No suspender el PC: activado").to_string(),
        (true, Some(e)) if es => format!("No suspender el PC: activado hasta {} {e}", las(&e)),
        (true, Some(e)) => format!("{} {e}", crate::lang::en("Keep awake: on until")),
    };
    match (click, on()) {
        (false, _) => state,
        (true, true) => format!("{state} · {}", t("click to turn it off", "clic para desactivarlo")),
        (true, false) => format!("{state} · {}", t("click to turn it on", "clic para activarlo")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn until_a_time() {
        // 14:10:20 → 15:30: 80 min less 20 s.
        assert_eq!(secs_until(14 * 60 + 10, 20, 15 * 60 + 30), 80 * 60 - 20);
        // Earlier than now: tomorrow.
        assert_eq!(secs_until(14 * 60 + 10, 0, 9 * 60), (24 * 60 - 310) * 60);
        // The same minute: a day ahead.
        assert_eq!(secs_until(600, 0, 600), 1440 * 60);
        // Past midnight.
        assert_eq!(secs_until(23 * 60 + 30, 0, 30), 60 * 60);
    }

    #[test]
    fn end_of_day() {
        // 15:00:40 + 30 min → 15:30:40 → 15:31.
        assert_eq!(end_hm(15 * 3600 + 40, 1800), (15, 31));
        assert_eq!(end_hm(15 * 3600 + 20, 1800), (15, 30));
        // Across midnight, and back.
        assert_eq!(end_hm(23 * 3600 + 50 * 60, 3600), (0, 50));
        assert_eq!(end_hm(10 * 60, -20 * 60), (23, 50));
    }

    #[test]
    fn ticks() {
        // 30:00 left: the next change is a minute away; 29:59.5: half a second less. Never past the end.
        assert_eq!(next_tick(Duration::from_secs(1800)), Duration::from_millis(60_010));
        assert_eq!(next_tick(Duration::from_millis(1_799_500)), Duration::from_millis(59_510));
        assert_eq!(next_tick(Duration::from_secs(20)), Duration::from_secs(20));
    }

    #[test]
    fn texts() {
        let m = |s: u64| span_text(Duration::from_secs(s));
        assert_eq!((m(0), m(61), m(25 * 60), m(3600), m(3600 + 5 * 60), m(2 * 3600 - 1)), ("1 min".into(), "2 min".into(), "25 min".into(), "1 h".into(), "1 h 5 min".into(), "2 h".into()));
        assert_eq!(state_line(Mode::Off, None, None, true), "Desactivado");
        assert_eq!(state_line(Mode::Forever, None, None, true), "Activado");
        assert_eq!(state_line(Mode::For(30), Some("15:30"), Some("25 min"), true), "Hasta las 15:30 (25 min)");
        assert_eq!(state_line(Mode::Until, Some("1:00"), None, true), "Hasta la 1:00");
        assert_eq!(state_line(Mode::Until, Some("3:30 PM"), Some("2 h"), false), "Until 3:30 PM (2 h)");
        assert_eq!((until_text("01:30", true), until_text("17:30", true), until_text("5:30 PM", false)), ("Hasta la 01:30".into(), "Hasta las 17:30".into(), "Until 5:30 PM".into()));
    }
}
