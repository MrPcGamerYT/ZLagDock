//! Whole-config snapshots: settings.json + state.json (pins, icon order, tray, Start pins) in one
//! JSON value. Saved ones live in %APPDATA%\ZLagDock\profiles\<name>.json; export and import write
//! or read the file the user picks. API keys stay out: they live in Windows' credential store
//! (`secrets`), not in these files.
use crate::settings::{self, DockState};
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};

/// The automatic undo slot: what applying or importing a setup replaced.
pub const PREVIOUS: &str = "~previous";

fn profiles() -> PathBuf {
    settings::dir().join("profiles")
}

/// A name as a file name: Windows' forbidden characters become '_'.
fn file(name: &str) -> Result<PathBuf, String> {
    let n: String = name.trim().chars().map(|c| if "<>:\"/\\|?*".contains(c) || c.is_control() { '_' } else { c }).take(60).collect();
    let n = n.trim_end_matches(['.', ' ']);
    if n.is_empty() {
        return Err("empty name".into());
    }
    Ok(profiles().join(format!("{n}.json")))
}

/// The current config.
pub fn export() -> Value {
    json!({ "Z LAG Dock": 1, "settings": settings::load(), "state": settings::load_state() })
}

/// Replace the current config with `config` (an export or a saved one). Settings are parsed key by
/// key like a load; the bar follows them live. Its state it only reads at start: when that
/// changes, the bar is closed first (so it can't write its old state back), then started again
/// (`bar`: its exe, when it can't tell its own).
pub fn import(config: &Value, bar: &Path) -> Result<(), String> {
    let s = config.get("settings").filter(|v| v.is_object()).ok_or("not a Z LAG Dock config")?;
    settings::save(&settings::parse(Some(&s.to_string()))).map_err(|e| e.to_string())?;
    let Some(st) = config.get("state").and_then(|v| serde_json::from_value::<DockState>(v.clone()).ok()) else { return Ok(()) };
    if st == settings::load_state() {
        return Ok(());
    }
    let dock = crate::shell::dock::stop().map(|exe| exe.unwrap_or_else(|| bar.to_path_buf()));
    settings::save_state(&st).map_err(|e| e.to_string())?;
    if let Some(exe) = dock {
        std::process::Command::new(exe).spawn().map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Saved configs, newest first.
pub fn list() -> Vec<String> {
    let mut v: Vec<_> = fs::read_dir(profiles())
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            if p.extension()? != "json" {
                return None;
            }
            Some((e.metadata().and_then(|m| m.modified()).ok(), p.file_stem()?.to_string_lossy().into_owned()))
        })
        .collect();
    v.sort_by(|a, b| b.0.cmp(&a.0));
    v.into_iter().map(|(_, n)| n).collect()
}

/// Save `config` (the current one when None, e.g. an imported file to keep) under `name`.
pub fn save(name: &str, config: Option<Value>) -> Result<(), String> {
    let f = file(name)?;
    fs::create_dir_all(profiles()).map_err(|e| e.to_string())?;
    let c = config.unwrap_or_else(export);
    fs::write(f, serde_json::to_vec_pretty(&c).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
}

/// When saved setup `name` was last written (None: there's no such setup).
pub fn modified(name: &str) -> Option<std::time::SystemTime> {
    fs::metadata(file(name).ok()?).and_then(|m| m.modified()).ok()
}

pub fn get(name: &str) -> Result<Value, String> {
    let t = fs::read_to_string(file(name)?).map_err(|e| e.to_string())?;
    serde_json::from_str(&t).map_err(|e| e.to_string())
}

pub fn delete(name: &str) -> Result<(), String> {
    fs::remove_file(file(name)?).map_err(|e| e.to_string())
}

/// A config written to `path` (an export), pretty.
pub fn write_file(path: &Path, config: &Value) -> Result<(), String> {
    fs::write(path, serde_json::to_vec_pretty(config).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
}

/// A config read from `path` (an import): it must have its settings.
pub fn read_file(path: &Path) -> Result<Value, String> {
    let v: Value = serde_json::from_str(&fs::read_to_string(path).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    if !v.get("settings").is_some_and(Value::is_object) {
        return Err("not a Z LAG Dock config".into());
    }
    Ok(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_file_safe() {
        let n = |s: &str| file(s).map(|p| p.file_name().unwrap().to_string_lossy().into_owned());
        assert_eq!(n("Mi dock").unwrap(), "Mi dock.json");
        assert_eq!(n(" a/b:c? ").unwrap(), "a_b_c_.json");
        assert_eq!(n("x.. ").unwrap(), "x.json");
        assert!(n("  ").is_err() && n("..").is_err());
    }
}
