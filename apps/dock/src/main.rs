//! ZLagDock.exe: the dock as its own process — a thin wrapper over the dock library's `entry`
//! (lib.rs). The resident dock normally runs inside Explorer via the proxy DLL (apps/shim,
//! `hosted_entry` there); this exe remains for Settings (`--settings`), giving the shell back
//! (`--restore-taskbar` / `--restore-taskband`), and as a standalone dock when no proxy DLL is
//! registered. See lib.rs for the flags.
#![windows_subsystem = "windows"]

fn main() {
    std::process::exit(zlagdock_dock::entry(std::env::args().collect(), false));
}
