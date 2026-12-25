//! Backend → frontend events. Producers (window hooks, media/sound/tray watchers, samplers) call
//! [`emit`]; the frontend installs one [`Sink`] at startup that forwards them: the dock to its UI
//! thread (a queue + `PostMessage`).
//! Events are emitted from any thread; a sink must not block.
use crate::media::{now_playing::MediaNow, volume::Sound};
use crate::settings::Settings;
use crate::sources::system::Sample;
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

pub enum Event {
    /// The window list changed: read `apps::list_windows_with()` again.
    Windows,
    /// This window (HWND) came to the front.
    Foreground(isize),
    /// A fullscreen app is (or stopped being) in front on the monitor of `dock` (an HWND passed to
    /// `apps::watch_fullscreen`): hide / show that dock.
    Fullscreen { dock: isize, full: bool },
    /// Tray icons changed: read `tray::tray_raw()` again.
    Tray,
    /// An app's taskbar button state (progress, overlay, flash) changed: read `taskband::buttons()`.
    Taskband,
    /// Now playing changed (None: nothing plays).
    Media(Option<MediaNow>),
    /// Volume / mutes changed.
    Sound(Sound),
    /// The wallpaper may have changed: `wallpaper::current_path()`.
    Wallpaper,
    /// Monitors were plugged / unplugged or changed mode: read `display::monitors()` again.
    /// The dock sends it itself on WM_DISPLAYCHANGE (no producer in core).
    Displays,
    /// The power status changed (plugged in or out, the battery's charge): read
    /// `battery::battery()` again. The dock sends it itself on WM_POWERBROADCAST.
    Power,
    /// A `system::system_watch` sample, for subscriber `to`.
    System { to: String, sample: Sample },
    /// `audio::media_levels_watch` levels ({bands: levels}), for subscriber `to`.
    MediaLevels { to: String, levels: HashMap<usize, Vec<f32>> },
    /// settings.json changed (see `settings::watch`); also readable with `settings::get()`.
    Settings(Arc<Settings>),
    /// Another account is the one an AI provider's app uses, switched here or in Settings
    /// (`sources::ai::switch`): ask for its usage again.
    Account,
}

pub trait Sink: Send + Sync {
    fn emit(&self, event: Event);
    /// Does subscriber `to` (of `system_watch` / `media_levels_watch`) still exist? Producers
    /// drop the ones that don't, and stop when nobody's left.
    fn alive(&self, _to: &str) -> bool {
        true
    }
}

static SINK: OnceLock<Box<dyn Sink>> = OnceLock::new();

/// Once, before starting any producer. Events emitted before it are dropped.
pub fn set_sink(sink: impl Sink + 'static) {
    _ = SINK.set(Box::new(sink));
}

pub fn emit(event: Event) {
    if let Some(s) = SINK.get() {
        s.emit(event);
    }
}

pub fn alive(to: &str) -> bool {
    SINK.get().is_some_and(|s| s.alive(to))
}
