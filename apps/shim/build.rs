//! The proxy DLL's Windows resources: the app icon (resource 1, the same .ico ZLagDock.exe
//! carries; the dock's own tray icon is loaded from the .ico bytes in-module) and version info
//! (so Task Manager and Explorer's property pages name it like the exe: an unsigned DLL with
//! neither reads as suspect to antivirus heuristics). No manifest: Explorer's own governs the
//! process we run inside.

use std::{env, fs, path::PathBuf};

fn main() {
    let dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let icon = dir.join("../dock/assets/icon.ico");
    println!("cargo:rerun-if-changed={}", icon.display());
    // The release version (CI sets it from the tag), else this crate's.
    println!("cargo:rerun-if-env-changed=ZLAGDOCK_BUILD_VERSION");
    let version = env::var("ZLAGDOCK_BUILD_VERSION").ok().filter(|v| !v.is_empty()).unwrap_or_else(|| env::var("CARGO_PKG_VERSION").unwrap());
    // Windows' own is four numbers.
    let mut n = version.split('.').map(|p| p.parse::<u16>().unwrap_or(0)).chain(std::iter::repeat(0));
    let num = [(); 4].map(|_| n.next().unwrap().to_string()).join(",");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    // RC strings: backslashes doubled, extended-length prefix dropped.
    let icon = fs::canonicalize(&icon).unwrap_or(icon).display().to_string().trim_start_matches(r"\\?\").replace('\\', r"\\");
    let rc = format!(
        r#"#pragma code_page(65001)
1 ICON "{icon}"
1 VERSIONINFO
FILEVERSION {num}
PRODUCTVERSION {num}
FILEFLAGSMASK 0x3f
FILEFLAGS 0x0
FILEOS 0x40004
FILETYPE 0x2
FILESUBTYPE 0x0
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904b0"
    BEGIN
      VALUE "CompanyName", "Z LAG Dock"
      VALUE "FileDescription", "Z LAG Dock proxy DLL (hosts the dock inside Explorer)"
      VALUE "FileVersion", "{version}"
      VALUE "InternalName", "ZLagDockShim"
      VALUE "LegalCopyright", "MIT License"
      VALUE "OriginalFilename", "ZLagDockShim.dll"
      VALUE "ProductName", "Z LAG Dock"
      VALUE "ProductVersion", "{version}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#
    );
    let out = PathBuf::from(env::var("OUT_DIR").unwrap()).join("ZLagDockShim.rc");
    fs::write(&out, rc).unwrap();
    embed_resource::compile(&out, embed_resource::NONE).manifest_optional().unwrap(); // a DLL needs no manifest
}
