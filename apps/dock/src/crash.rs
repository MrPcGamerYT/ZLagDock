//! What a panic leaves behind: Z LAG Dock has no console, so its message went nowhere. `crash.log`
//! beside settings.json gets it, from the bar and from Settings alike. It stays on this PC; a bug
//! report can attach it (CONTRIBUTING.md).
use std::io::Write;
use std::path::Path;
use windows::Win32::System::SystemInformation::GetLocalTime;

/// Past this the log starts over: only the last crashes matter.
const MAX: u64 = 64 * 1024;

/// From here on, write every panic (any thread's) to the log, then do what was done before.
pub fn log_panics() {
    // Once per process: a hosted restart re-enters here, and re-wrapping would log each panic
    // once per restart so far.
    static DONE: std::sync::Once = std::sync::Once::new();
    DONE.call_once(|| {
        let next = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
        let t = unsafe { GetLocalTime() };
        let what = if std::env::args().any(|a| a == "--settings") { "Settings" } else { "bar" };
        let entry = format!(
            "{:04}-{:02}-{:02} {:02}:{:02}:{:02}  Z LAG Dock {} ({what}), thread '{}'\n{info}\n\n",
            t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond,
            crate::settings_app::general::VERSION,
            std::thread::current().name().unwrap_or("unnamed"),
        );
            _ = append(&zlagdock_core::settings::dir().join("crash.log"), &entry);
            next(info);
        }));
    });
}

/// Last thing the UI thread started: written beside a hang note so the log says where it stopped.
/// Not a log on its own (a live settings change updates it many times a second).
static LAST: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

/// Remember what the UI thread is doing now, for the hang note.
pub fn mark(text: &str) {
    if let Ok(mut last) = LAST.lock() {
        last.clear();
        last.push_str(text);
    }
}

fn last() -> String {
    LAST.lock().map(|s| s.clone()).unwrap_or_default()
}

/// Note something that is not a panic (the watchdog: the UI thread stopped answering).
pub fn note(text: &str) {
    let t = unsafe { GetLocalTime() };
    let doing = last();
    let entry = format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}  Z LAG Dock {}{}\n{text}{}\n\n",
        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond,
        crate::settings_app::general::VERSION,
        if std::env::args().any(|a| a == "--settings") { " (Settings)" } else { " (bar)" },
        if doing.is_empty() { String::new() } else { format!("\nlast action: {doing}") },
    );
    _ = append(&zlagdock_core::settings::dir().join("crash.log"), &entry);
}

fn append(path: &Path, entry: &str) -> std::io::Result<()> {
    let full = std::fs::metadata(path).is_ok_and(|m| m.len() > MAX);
    let mut o = std::fs::OpenOptions::new();
    if full { o.write(true).truncate(true) } else { o.append(true).create(true) };
    o.open(path)?.write_all(entry.as_bytes())
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_log_starts_over_when_full() {
        let path = std::env::temp_dir().join(format!("Z LAG Dock-crash-{}.log", std::process::id()));
        super::append(&path, "one\n").unwrap();
        super::append(&path, "two\n").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "one\ntwo\n");
        std::fs::write(&path, vec![b'x'; super::MAX as usize + 1]).unwrap();
        super::append(&path, "three\n").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "three\n");
        _ = std::fs::remove_file(&path);
    }
}
