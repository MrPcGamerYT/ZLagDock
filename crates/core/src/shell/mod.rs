//! Windows' shell: the app windows, the taskbar (hide / restore, the appbar strip), the tray
//! (our own `Shell_TrayWnd`), "run at startup" and the running dock (for Settings).
pub mod applook;
pub mod apps;
pub mod appsearch;
pub mod autostart;
pub mod crawl;
pub mod debloat;
pub mod dialogs;
pub mod dock;
pub mod dragdrop;
pub mod explorer;
pub mod finder;
pub mod flyouts;
pub mod picture;
pub mod startdata;
pub mod sysicons;
pub mod taskband;
pub mod stuck;
pub mod taskbar;
pub mod tray;
pub mod winsettings;
