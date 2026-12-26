//! Z LAG Dock's backend, for the bar and Settings (both apps/dock). Nothing here knows about a UI:
//! producers push [`bus::Event`]s to whatever [`bus::Sink`] the frontend installed, and the rest
//! are plain (blocking) functions.
//!
//! - [`shell`]: windows, taskbar, tray, run at startup
//! - [`media`]: now playing, audio levels, volume
//! - [`sources`]: AI usage, system stats, wallpaper, weather
//! - [`bus`], [`settings`], [`watch`], [`secrets`]: events, settings.json / state.json,
//!   producer subscriptions, API keys
//! - [`update`]: new versions from GitHub Releases
//! - [`presets`]: the bar's designs (Windows 7 to 11, Z LAG Dock's own)
pub mod backup;
pub mod bus;
pub mod media;
pub mod presets;
pub mod secrets;
pub mod settings;
pub mod shell;
pub mod sounds;
pub mod sources;
pub mod update;
pub mod watch;
