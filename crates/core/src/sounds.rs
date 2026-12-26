//! The notification sound (`notifySound`): the user's own sounds, kept in %APPDATA%\ZLagDock\sounds
//! (Windows plays them from there while Z LAG Dock runs), and a sound played once to hear it.
use crate::sources::notifications;
use std::path::PathBuf;

/// Where uploaded sounds are kept.
fn dir() -> PathBuf {
    crate::settings::dir().join("sounds")
}

/// Keep `data` (a .wav: all Windows' sound scheme plays), named after `name` (a file's name), and
/// give its path. At most 4 MB: a notification's sound is a moment long.
pub fn add(name: &str, data: &[u8]) -> Result<String, String> {
    if data.len() > 4 << 20 {
        return Err("too big".into());
    }
    if data.len() < 12 || &data[..4] != b"RIFF" || &data[8..12] != b"WAVE" {
        return Err("not a wav".into());
    }
    let path = dir().join(format!("{}.wav", stem(name)));
    std::fs::create_dir_all(dir()).map_err(|e| e.to_string())?;
    std::fs::write(&path, data).map_err(|e| e.to_string())?;
    Ok(path.to_string_lossy().to_string())
}

/// A file's name as a sound's: letters, digits, spaces, - and _ only ("sound" if nothing's left).
fn stem(name: &str) -> String {
    let stem = std::path::Path::new(name).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let stem: String = stem.chars().filter(|c| c.is_alphanumeric() || " -_".contains(*c)).take(60).collect();
    if stem.trim().is_empty() { "sound".to_string() } else { stem.trim().to_string() }
}

/// The uploaded sounds, by path.
pub fn list() -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir())
        .map(|d| d.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("wav"))).map(|p| p.to_string_lossy().to_string()).collect())
        .unwrap_or_default();
    v.sort();
    v
}

/// Play `file` once (the setting's preview; %WINDIR% allowed), or "" for Windows' own choice
/// (what was set before Z LAG Dock changed it).
pub fn preview(file: &str) {
    let windir = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".into());
    let st = crate::settings::load_state();
    let windows = if st.sound_taken { st.sound_was } else { notifications::sound() };
    let f = if file.is_empty() { windows.unwrap_or_else(|| r"%WINDIR%\Media\Windows Notify System Generic.wav".into()) } else { file.to_string() };
    notifications::play(&f.replace("%WINDIR%", &windir).replace("%SystemRoot%", &windir));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_checks() {
        assert_eq!(stem(r"C:\x\Mi sonido (1).wav"), "Mi sonido 1");
        assert_eq!(stem("???.wav"), "sound");
        assert!(add("a.wav", b"not a wave file").is_err());
    }
}
