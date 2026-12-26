//! The proxy DLL's Windows resources: just the app icon (resource 1, the same .ico
//! ZLagDock.exe carries; the dock's own tray icon is loaded from the .ico bytes in-module).
//! No manifest: Explorer's own governs the process we run inside.

use std::{env, fs, path::PathBuf};

fn main() {
    let dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let icon = dir.join("../dock/assets/icon.ico");
    println!("cargo:rerun-if-changed={}", icon.display());
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    // RC strings: backslashes doubled, extended-length prefix dropped.
    let icon = fs::canonicalize(&icon).unwrap_or(icon).display().to_string().trim_start_matches(r"\\?\").replace('\\', r"\\");
    let rc = format!("#pragma code_page(65001)\n1 ICON \"{icon}\"\n");
    let out = PathBuf::from(env::var("OUT_DIR").unwrap()).join("ZLagDockShim.rc");
    fs::write(&out, rc).unwrap();
    embed_resource::compile(&out, embed_resource::NONE).manifest_optional().unwrap(); // a DLL needs no manifest
}
