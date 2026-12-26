//! Z LAG Dock.exe's Windows resources: icon, version info (name, company, version) and a manifest.
//! A bare exe with none of them, unsigned, in %LOCALAPPDATA%, is what antivirus machine-learning
//! models flag as a trojan (Defender's Bearfoos.A!ml quarantined it). They're also what Task
//! Manager and Windows' Startup apps show for it.

use std::{env, fs, path::PathBuf};

fn main() {
    let dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let icon = dir.join("assets/icon.ico");
    let manifest = dir.join("Z LAG Dock.exe.manifest");
    for p in [&icon, &manifest] {
        println!("cargo:rerun-if-changed={}", p.display());
    }
    // This Cargo.toml's version; CI builds with ZLAGDOCK_BUILD_VERSION set to the release's, such as
    // 0.5.0-nightly.356 (an env var, not an edit: the cache keys on Cargo.toml).
    println!("cargo:rerun-if-env-changed=ZLAGDOCK_BUILD_VERSION");
    let version = env::var("ZLAGDOCK_BUILD_VERSION").ok().filter(|v| !v.is_empty()).unwrap_or_else(|| env::var("CARGO_PKG_VERSION").unwrap());
    // Settings shows it (General, the update check); the installer is stamped with the same.
    println!("cargo:rustc-env=ZLAGDOCK_VERSION={version}");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    // Windows' own is four numbers: a nightly's build is the fourth.
    let numbers = version.replace("-nightly.", ".");
    let mut n = numbers.split('.').map(|p| p.parse::<u16>().unwrap_or(0)).chain(std::iter::repeat(0));
    let num = [(); 4].map(|_| n.next().unwrap().to_string()).join(",");
    // RC strings: backslashes doubled.
    let path = |p: &PathBuf| fs::canonicalize(p).unwrap_or_else(|_| p.clone()).display().to_string().trim_start_matches("\\\\?\\").replace('\\', "\\\\");

    let rc = format!(
        r#"#pragma code_page(65001)
1 ICON "{icon}"
1 24 "{manifest}"
1 VERSIONINFO
FILEVERSION {num}
PRODUCTVERSION {num}
FILEFLAGSMASK 0x3f
FILEFLAGS 0x0
FILEOS 0x40004
FILETYPE 0x1
FILESUBTYPE 0x0
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904b0"
    BEGIN
      VALUE "CompanyName", "Z LAG Dock"
      VALUE "FileDescription", "Z LAG Dock"
      VALUE "FileVersion", "{version}"
      VALUE "InternalName", "Z LAG Dock"
      VALUE "LegalCopyright", "MIT License"
      VALUE "OriginalFilename", "Z LAG Dock.exe"
      VALUE "ProductName", "Z LAG Dock"
      VALUE "ProductVersion", "{version}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#,
        icon = path(&icon),
        manifest = path(&manifest),
    );
    let out = PathBuf::from(env::var("OUT_DIR").unwrap()).join("Z LAG Dock.rc");
    fs::write(&out, rc).unwrap();
    embed_resource::compile(&out, embed_resource::NONE).manifest_required().unwrap();
}
