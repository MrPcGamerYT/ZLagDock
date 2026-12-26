//! Data the widgets and the glass show: AI plan usage, the calendar (agenda), the battery, Bluetooth (the
//! radio and its devices), monitors (display), the network connection, Windows' notifications (how many,
//! Do not disturb), the keyboard layout, system stats, quick toggles, the wallpaper, the weather; and idb, a reader for the data
//! WebView2 apps keep on disk.
pub mod agenda;
pub mod ai;
pub mod battery;
pub mod bluetooth;
/// The battery of USB peripherals: a file per maker or chip.
mod brands;
/// What has been copied: the clipboard's history for the clipboard widget.
pub mod clipboard;
pub mod display;
pub mod ghub;
/// A HID collection opened to ask it something.
mod hid;
pub mod idb;
pub mod keyboard;
pub mod network;
pub mod notifications;
/// Which apps are using the microphone and the camera (the privacy widget).
pub mod privacy;
/// USB peripherals (wired or on their 2.4 GHz receiver) and Xbox controllers, with their battery
/// asked to the device.
pub mod receiver;
/// A toast's picture and links, from Windows' notification database (Z LAG Dock's panel).
pub mod toast;
pub mod system;
pub mod toggles;
pub mod wallpaper;
pub mod weather;
