//! Which apps are using the camera, for the privacy widget (the microphone's users come with
//! `media::volume`'s `Sound::mic_apps`: apps holding an active capture session).
//!
//! The camera has no audio-session equivalent. Windows' Capability Access Manager (what feeds
//! Settings > Privacy & security > Camera's "Recent activity") records each app's use of the camera
//! under HKCU\…\CapabilityAccessManager\ConsentStore\webcam: one subkey per packaged app (its
//! package family name, "Contoso.VideoCall_1a2b3c4d5e6f7"), and under `NonPackaged` one per
//! desktop exe (its path with `#` for `\`: "C:#Program Files#Contoso#call.exe"), each with
//! `LastUsedTimeStart` / `LastUsedTimeStop` (FILETIMEs; Stop is 0 while the camera is in use).
//! [`watch_camera`] follows that key with `RegNotifyChangeKeyValue` on a worker thread: asleep
//! until Windows writes there, nothing polled.
//!
//! How far it can be trusted (medium): it is what Windows itself reports, but on some builds the
//! same records were seen not to be kept up to date for the *microphone* (why the microphone is
//! read from its audio sessions instead). So the camera can be missed (an app that isn't recorded:
//! the widget never claims the camera is off, only that no app was detected), or a record can stay
//! "in use" after its app is gone (a crash): a desktop app is only counted while its exe runs, and
//! [`CameraWatch::refresh`] reads again (the widget asks when the pointer comes onto it).
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_READ, REG_NOTIFY_CHANGE_LAST_SET, REG_NOTIFY_CHANGE_NAME, RRF_RT_REG_QWORD, RegCloseKey, RegEnumKeyExW, RegGetValueW,
    RegNotifyChangeKeyValue, RegOpenKeyExW,
};
use windows::Win32::System::Threading::{CreateEventW, INFINITE, SetEvent, WaitForMultipleObjects};
use windows::core::{HSTRING, PCWSTR, PWSTR, w};

/// The camera's records (see the module's notes).
const WEBCAM: &str = r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\webcam";
/// The microphone's records, laid out as the camera's: only read by [`records_kept`].
const MICROPHONE: &str = r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\microphone";
/// The desktop apps' records, under [`WEBCAM`].
const NON_PACKAGED: &str = "NonPackaged";
/// A package's apps (their ids are its subkeys), by package full name.
const REPOSITORY: &str = r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\Repository\Packages";

/// A record says its app is using the camera now: it started (`start`, a FILETIME) and hasn't
/// stopped since (Windows zeroes `stop` while in use; a stop older than the start counts too).
pub fn in_use(start: u64, stop: u64) -> bool {
    start != 0 && (stop == 0 || stop < start)
}

/// A desktop app's record name → its exe's path ("C:#Apps#call.exe" → "C:\Apps\call.exe").
pub fn exe_path(key: &str) -> String {
    key.replace('#', "\\")
}

/// A path's file name, lowercased ("C:\Apps\Call.exe" → "call.exe").
fn file_name(path: &str) -> String {
    path.rsplit('\\').next().unwrap_or(path).to_lowercase()
}

/// A packaged app's name when Windows doesn't give one: its package's name without the publisher's
/// prefix ("Contoso.VideoCall_1a2b3c4d5e6f7" → "VideoCall").
pub fn family_name(family: &str) -> String {
    let name = family.split('_').next().unwrap_or(family);
    name.rsplit('.').next().filter(|s| !s.is_empty()).unwrap_or(name).to_string()
}

/// An event handle shared with the watcher's thread (closed when both are done with it).
struct Ev(HANDLE);
// The handle is only waited on and signalled: both are thread-safe.
unsafe impl Send for Ev {}
unsafe impl Sync for Ev {}
impl Drop for Ev {
    fn drop(&mut self) {
        unsafe { _ = CloseHandle(self.0) };
    }
}

/// An open registry key, closed when dropped.
struct Key(HKEY);
impl Drop for Key {
    fn drop(&mut self) {
        unsafe { _ = RegCloseKey(self.0) };
    }
}

fn open(root: HKEY, path: &str) -> Option<Key> {
    let mut k = HKEY::default();
    unsafe { RegOpenKeyExW(root, &HSTRING::from(path), None, KEY_READ, &mut k) }.is_ok().then_some(Key(k))
}

/// The names of key `k`'s subkeys.
fn subkeys(k: HKEY) -> Vec<String> {
    let mut out = Vec::new();
    let mut buf = [0u16; 512];
    for i in 0u32.. {
        let mut n = buf.len() as u32;
        if unsafe { RegEnumKeyExW(k, i, Some(PWSTR(buf.as_mut_ptr())), &mut n, None, None, None, None) }.is_err() {
            break; // no more (or unreadable)
        }
        out.push(String::from_utf16_lossy(&buf[..n as usize]));
    }
    out
}

/// A QWORD value of subkey `sub` of `k` (0: missing).
fn qword(k: HKEY, sub: &str, name: PCWSTR) -> u64 {
    let (mut v, mut n) = (0u64, 8u32);
    let r = unsafe { RegGetValueW(k, &HSTRING::from(sub), name, RRF_RT_REG_QWORD, None, Some((&raw mut v).cast()), Some(&mut n)) };
    if r.is_ok() { v } else { 0 }
}

/// The subkeys of `k` whose record says the camera is in use now.
fn using(k: HKEY) -> Vec<String> {
    subkeys(k)
        .into_iter()
        .filter(|s| !s.eq_ignore_ascii_case(NON_PACKAGED))
        .filter(|s| in_use(qword(k, s, w!("LastUsedTimeStart")), qword(k, s, w!("LastUsedTimeStop"))))
        .collect()
}

/// The exe names (lowercased) of every running process.
fn running() -> Vec<String> {
    let mut out = Vec::new();
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return out };
        let mut e = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut ok = Process32FirstW(snap, &mut e).is_ok();
        while ok {
            let n = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(e.szExeFile.len());
            out.push(String::from_utf16_lossy(&e.szExeFile[..n]).to_lowercase());
            ok = Process32NextW(snap, &mut e).is_ok();
        }
        _ = CloseHandle(snap);
    }
    out
}

/// A packaged app's name as Start shows it ("Cámara"): the shell's name of one of its package's
/// apps. None: not installed for this user (or no app of it has a name).
fn packaged_name(family: &str) -> Option<String> {
    use windows::Win32::Storage::Packaging::Appx::GetPackagesByPackageFamily;
    let fam = HSTRING::from(family);
    let fulls: Vec<String> = unsafe {
        let (mut n, mut len) = (0u32, 0u32);
        _ = GetPackagesByPackageFamily(&fam, &mut n, None, &mut len, None);
        if n == 0 || len == 0 {
            return None;
        }
        let mut names = vec![PWSTR::null(); n as usize];
        let mut buf = vec![0u16; len as usize];
        GetPackagesByPackageFamily(&fam, &mut n, Some(names.as_mut_ptr()), &mut len, Some(PWSTR(buf.as_mut_ptr()))).ok().ok()?;
        names.iter().take(n as usize).map(|p| p.to_hstring().to_string_lossy()).collect()
    };
    fulls.iter().find_map(|full| {
        let k = open(HKEY_CURRENT_USER, &format!(r"{REPOSITORY}\{full}"))?;
        subkeys(k.0).into_iter().find_map(|id| crate::shell::apps::shell_name(&format!(r"shell:AppsFolder\{family}!{id}")))
    })
}

/// The names of the apps using the camera now, sorted, each once. `names` caches a record's name.
/// Blocks (registry, the shell for names): the watcher's thread, with COM.
fn camera_users(webcam: HKEY, names: &mut HashMap<String, String>) -> Vec<String> {
    let mut found: Vec<(String, bool)> = using(webcam).into_iter().map(|s| (s, true)).collect();
    if let Some(np) = open(webcam, NON_PACKAGED) {
        let desktop = using(np.0);
        if !desktop.is_empty() {
            // A record left "in use" by an app that is gone (it crashed): only while its exe runs.
            let run = running();
            found.extend(desktop.into_iter().filter(|s| run.contains(&file_name(&exe_path(s)))).map(|s| (s, false)));
        }
    }
    let mut out: Vec<String> = found
        .into_iter()
        .map(|(key, packaged)| {
            names
                .entry(key)
                .or_insert_with_key(|k| if packaged { packaged_name(k).unwrap_or_else(|| family_name(k)) } else { crate::media::volume::exe_label(&exe_path(k)) })
                .clone()
        })
        .filter(|n| !n.is_empty())
        .collect();
    out.sort_by_key(|n| n.to_lowercase());
    out.dedup();
    out
}

/// Whether Windows still keeps these records on this PC, asked while an app is known to be using
/// the microphone (it holds an active capture session): true if a microphone record says so too.
/// False means Windows no longer writes them (seen on Windows 11 25H2, whose usage history moved
/// to a database only administrators can read), so the camera's can't be trusted either: the
/// privacy widget then stops showing the camera instead of always saying no app uses it.
/// Blocks (registry): a worker thread.
pub fn records_kept() -> bool {
    let Some(mic) = open(HKEY_CURRENT_USER, MICROPHONE) else { return false };
    !using(mic.0).is_empty() || open(mic.0, NON_PACKAGED).is_some_and(|np| !using(np.0).is_empty())
}

struct Shared {
    /// Wakes the thread: read again ([`CameraWatch::refresh`]), or stop.
    wake: Ev,
    stop: AtomicBool,
}

/// Following the camera's users ([`watch_camera`]); dropping it stops the thread.
pub struct CameraWatch(Arc<Shared>);

impl CameraWatch {
    /// Read the records again now (a record can stay "in use" after its app is gone: see the
    /// module's notes). `on` hears only a change.
    pub fn refresh(&self) {
        unsafe { _ = SetEvent(self.0.wake.0) };
    }
}

impl Drop for CameraWatch {
    fn drop(&mut self) {
        self.0.stop.store(true, Ordering::Release);
        self.refresh();
    }
}

/// Follow which apps use the camera: `on` gets their names (sorted; empty: none detected) at once
/// and on every change, from a worker thread. None: it can't be followed (no event).
pub fn watch_camera(on: impl Fn(Vec<String>) + Send + 'static) -> Option<CameraWatch> {
    let wake = Ev(unsafe { CreateEventW(None, false, false, None) }.ok()?);
    let shared = Arc::new(Shared { wake, stop: AtomicBool::new(false) });
    let s = shared.clone();
    std::thread::spawn(move || run(&s, &on));
    Some(CameraWatch(shared))
}

fn run(s: &Shared, on: &dyn Fn(Vec<String>)) {
    unsafe { _ = CoInitializeEx(None, COINIT_MULTITHREADED) }; // the shell: apps' names
    let Ok(changed) = (unsafe { CreateEventW(None, false, false, None) }) else { return };
    let changed = Ev(changed);
    // No record at all yet (the camera never used): nothing to follow.
    let Some(key) = open(HKEY_CURRENT_USER, WEBCAM) else { return };
    let mut names = HashMap::new();
    let mut last: Option<Vec<String>> = None;
    // Armed before reading: a write between the reading and the wait still wakes it. Re-armed only
    // after the registry fired (a refresh leaves the pending one as it is).
    let mut arm = true;
    loop {
        if arm {
            let filter = REG_NOTIFY_CHANGE_NAME | REG_NOTIFY_CHANGE_LAST_SET;
            if unsafe { RegNotifyChangeKeyValue(key.0, true, filter, Some(changed.0), true) }.is_err() {
                return;
            }
        }
        let now = camera_users(key.0, &mut names);
        if last.as_ref() != Some(&now) {
            on(now.clone());
            last = Some(now);
        }
        let r = unsafe { WaitForMultipleObjects(&[changed.0, s.wake.0], false, INFINITE) }.0;
        if s.stop.load(Ordering::Acquire) || r > 1 {
            return;
        }
        arm = r == 0;
        // An app's start or stop is several writes: one reading.
        std::thread::sleep(Duration::from_millis(60));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records() {
        // In use: started, not stopped (0) or stopped before this start.
        assert!(in_use(134_000_000_000_000_000, 0));
        assert!(in_use(134_000_000_000_000_500, 134_000_000_000_000_100));
        assert!(!in_use(134_000_000_000_000_100, 134_000_000_000_000_500));
        assert!(!in_use(0, 0)); // never used
        assert_eq!(exe_path("C:#Program Files#Contoso#call.exe"), r"C:\Program Files\Contoso\call.exe");
        assert_eq!(file_name(&exe_path("C:#Apps#Recorder.EXE")), "recorder.exe");
        assert_eq!(family_name("Contoso.VideoCall_1a2b3c4d5e6f7"), "VideoCall");
        assert_eq!(family_name("Recorder_1a2b3c4d5e6f7"), "Recorder");
    }
}
