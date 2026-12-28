//! What Z LAG Dock's own Start menu lists: most used programs (Explorer's UserAssist), the Start Menu
//! Programs tree, Start pins (state.json), the account picture and name. Everything here is
//! blocking I/O: call it on a worker thread.

use crate::settings;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use windows::Win32::Foundation::{ERROR_NO_MORE_ITEMS, GENERIC_READ};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CLSIDFromString, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree};
use windows::core::{GUID, HRESULT, HSTRING, PCSTR, PCWSTR, PWSTR, w};

const APPS: &str = "shell:AppsFolder\\";

#[derive(Clone, Debug, PartialEq)]
pub struct Prog {
    pub name: String,
    /// What apps::launch / app_icon take: a .lnk / .exe path or `shell:AppsFolder\<id>`.
    pub key: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    Folder { name: String, kids: Vec<Node> },
    Item(Prog),
}

impl Node {
    pub fn name(&self) -> &str {
        match self {
            Node::Folder { name, .. } => name,
            Node::Item(p) => &p.name,
        }
    }
}

/* ---------------- most used ---------------- */

/// Most used programs, best first (run count, then last run), at most `n`: Explorer's counts
/// (UserAssist: what Windows' Start, taskbar and Explorer started) plus Z LAG Dock's own
/// (`count_launch`), summed per program, which is what it runs (a shortcut's target: "Símbolo del
/// sistema.lnk" and cmd.exe are one); then each name once. `all`: apps::all_apps().
// ponytail: plain run count, not Windows 7's decaying score; a .lnk whose target is gone still shows.
pub fn frequent(n: usize, all: &[(String, String)]) -> Vec<Prog> {
    let names = app_names(all);
    let mut runs = user_assist();
    runs.extend(own_launches().into_iter().map(|(k, (c, t))| (k.strip_prefix(APPS).map_or(k.clone(), str::to_string), c, t)));
    let mut by: HashMap<String, (Prog, u32, u64)> = HashMap::new();
    for (raw, count, time) in runs {
        let Some(p) = (count > 0).then(|| to_prog(&raw, &names)).flatten() else { continue };
        let e = by.entry(target(&p.key)).or_insert((p, 0, 0));
        (e.1, e.2) = (e.1 + count, e.2.max(time));
    }
    let mut v: Vec<(Prog, u32, u64)> = by.into_values().collect();
    v.sort_by(|a, b| (b.1, b.2).cmp(&(a.1, a.2)));
    let mut seen = HashSet::new();
    v.into_iter().filter(|(p, ..)| seen.insert(p.name.to_lowercase())).take(n).map(|(p, ..)| p).collect()
}

/* ---------------- Z LAG Dock's own launches ---------------- */

/// Programs Z LAG Dock started (its Start, its dock, its menus): Explorer counts only what Explorer
/// starts. launches.json: key -> (runs, last run FILETIME).
fn launches_path() -> std::path::PathBuf {
    settings::dir().join("launches.json")
}

fn own_launches() -> HashMap<String, (u32, u64)> {
    std::fs::read(launches_path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// One more run of `key` if it is a program (an .exe, a shortcut, an Apps-folder entry), not a
/// folder, a URL or a search. Written on its own thread: launching never waits for the disk.
pub fn count_launch(key: &str) {
    let k = key.to_lowercase();
    if !(k.starts_with(&APPS.to_lowercase()) || k.ends_with(".exe") || k.ends_with(".lnk")) {
        return;
    }
    let key = key.to_string();
    std::thread::spawn(move || {
        static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner()); // two quick launches: both counted
        let mut m = own_launches();
        let e = m.entry(key).or_insert((0, 0));
        (e.0, e.1) = (e.0 + 1, filetime(std::time::SystemTime::now()));
        if let Ok(s) = serde_json::to_string(&m) {
            _ = std::fs::write(launches_path(), s);
        }
    });
}

/// What was picked from Start's search for each query (`appsearch::Picks`), search.json.
pub fn search_picks() -> crate::shell::appsearch::Picks {
    std::fs::read(settings::dir().join("search.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// Writes them on their own thread: launching never waits for the disk. Two quick saves: the
/// later one stays, whichever thread runs first.
pub fn save_search_picks(p: crate::shell::appsearch::Picks) {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    static LAST: std::sync::Mutex<u64> = std::sync::Mutex::new(0);
    let seq = SEQ.fetch_add(1, Ordering::SeqCst) + 1;
    std::thread::spawn(move || {
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        if seq < *last {
            return;
        }
        *last = seq;
        if let Ok(s) = serde_json::to_string(&p) {
            _ = std::fs::write(settings::dir().join("search.json"), s);
        }
    });
}

/// 100 ns ticks since 1601, as UserAssist's last-run times.
/// Apps added lately, newest first, as Windows' Start's "Recently added": the `n` that Z LAG Dock
/// first saw in the Apps folder (`all`, (name, key)) in the last `days` days and that weren't
/// started from Z LAG Dock since. seen.json: key -> when it was first listed (FILETIME; 0 for what was
/// there when Z LAG Dock first looked, and nothing is new then). Any kind of app, Store or not, with
/// no install date to read.
pub fn recently_added(all: &[(String, String)], days: u64, n: usize) -> Vec<Prog> {
    if all.is_empty() {
        return Vec::new(); // a failed read: nothing is "new" next time because of it
    }
    let path = settings::dir().join("seen.json");
    let mut seen: HashMap<String, u64> = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let now = filetime(std::time::SystemTime::now());
    let first = if seen.is_empty() { 0 } else { now };
    let before = seen.len();
    for (_, k) in all {
        seen.entry(k.clone()).or_insert(first);
    }
    if seen.len() != before
        && let Ok(s) = serde_json::to_string(&seen)
    {
        _ = std::fs::write(&path, s);
    }
    let launched = own_launches();
    let since = now.saturating_sub(days * 864_000_000_000);
    let mut v: Vec<(u64, Prog)> = all
        .iter()
        .filter_map(|(name, key)| {
            let t = seen[key];
            (t > since && launched.get(key).is_none_or(|l| l.1 < t)).then(|| (t, Prog { name: name.clone(), key: key.clone() }))
        })
        .collect();
    v.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.name.cmp(&b.1.name)));
    v.into_iter().take(n).map(|(_, p)| p).collect()
}

/// A file opened lately: its name as Explorer shows it, its path, when it was opened (local time).
#[derive(Clone, Debug)]
pub struct Recent {
    pub prog: Prog,
    pub when: windows::Win32::Foundation::SYSTEMTIME,
}

/// The last `n` files opened, newest first: Windows' own list (the shortcuts it keeps in the Recent
/// folder; none with "Show recommended files in Start, recent files in File Explorer…" off). Not
/// folders, programs, nor files that are gone.
pub fn recent_files(n: usize) -> Vec<Recent> {
    use windows::Win32::UI::Shell::FOLDERID_Recent;
    let Some(dir) = known(&FOLDERID_Recent) else { return Vec::new() };
    let mut links: Vec<_> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("lnk")))
        .filter_map(|p| Some((std::fs::metadata(&p).ok()?.modified().ok()?, p)))
        .collect();
    links.sort_by(|a, b| b.0.cmp(&a.0));
    let mut seen = HashSet::new();
    // Many are folders or gone: a few times `n` are looked at, not all (Windows keeps hundreds).
    links
        .into_iter()
        .take(n * 6)
        .filter_map(|(t, p)| {
            let path = link_target(&p.to_string_lossy())?;
            (is_recent(&path) && seen.insert(path.to_lowercase())).then(|| Recent { prog: Prog { name: shown(Path::new(&path)), key: path }, when: local(filetime(t)) })
        })
        .take(n)
        .collect()
}

/// A path worth a place among the recent files. One on the network isn't looked for: a server
/// that is off holds the answer for many seconds.
fn is_recent(path: &str) -> bool {
    use windows::Win32::Storage::FileSystem::GetDriveTypeW;
    const PROGRAMS: [&str; 6] = ["exe", "lnk", "url", "msi", "bat", "cmd"];
    const REMOTE: u32 = 4; // DRIVE_REMOTE
    let p = Path::new(path);
    let Some(ext) = p.extension() else { return false };
    if PROGRAMS.iter().any(|x| ext.eq_ignore_ascii_case(x)) || super::finder::junk(path) {
        return false;
    }
    path.starts_with(r"\\") || path.get(..3).is_some_and(|d| unsafe { GetDriveTypeW(&HSTRING::from(d)) } == REMOTE) || p.is_file()
}

/// A FILETIME (UTC) as local time.
fn local(t: u64) -> windows::Win32::Foundation::SYSTEMTIME {
    use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
    let (mut utc, mut when) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    unsafe {
        _ = FileTimeToSystemTime(&FILETIME { dwLowDateTime: t as u32, dwHighDateTime: (t >> 32) as u32 }, &mut utc);
        _ = SystemTimeToTzSpecificLocalTime(None, &utc, &mut when);
    }
    when
}

fn filetime(t: std::time::SystemTime) -> u64 {
    t.duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64 / 100 + 116_444_736_000_000_000)
}

/// What `key` runs, lowercased, to spot one program under two keys: a shortcut's target (when it
/// has a file one; Store and advertised shortcuts don't), else the key itself (a path, an AUMID).
fn target(key: &str) -> String {
    let k = key.to_lowercase();
    if !k.ends_with(".lnk") {
        return k;
    }
    link_target(key).map_or(k, |t| t.to_lowercase())
}

/// IShellLinkW::GetPath of a .lnk (environment variables expanded), None without one.
fn link_target(lnk: &str) -> Option<String> {
    link_details(lnk).map(|(t, _)| t)
}

/// A .lnk's target (as `link_target`) and whether it passes arguments.
pub(crate) fn link_details(lnk: &str) -> Option<(String, bool)> {
    use windows::Win32::System::Com::{IPersistFile, STGM_READ};
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
    use windows::core::Interface;
    unsafe {
        _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        l.cast::<IPersistFile>().ok()?.Load(&HSTRING::from(lnk), STGM_READ).ok()?;
        let mut buf = [0u16; 260];
        l.GetPath(&mut buf, std::ptr::null_mut(), 0).ok()?;
        let n = buf.iter().position(|&c| c == 0)?;
        let mut args = [0u16; 1024];
        let has_args = l.GetArguments(&mut args).is_ok() && args[0] != 0;
        (n > 0).then(|| (String::from_utf16_lossy(&buf[..n]), has_args))
    }
}

fn rot13(s: &str) -> String {
    let r = |c: char, a: u8| ((c as u8 - a + 13) % 26 + a) as char;
    s.chars().map(|c| match c {
        'a'..='z' => r(c, b'a'),
        'A'..='Z' => r(c, b'A'),
        _ => c,
    }).collect()
}

/// The exe and shortcut UserAssist keys.
const USER_ASSIST: [&str; 2] = ["{CEBFF5CD-ACE2-4F4F-9178-9926F41749EA}", "{F4E57C4B-2036-45F0-A9AB-443BCFE33D9F}"];

/// (decoded value name, run count, last run FILETIME) of the UserAssist keys.
fn user_assist() -> Vec<(String, u32, u64)> {
    use windows::Win32::System::Registry::{HKEY, HKEY_CURRENT_USER, KEY_READ, RegCloseKey, RegEnumValueW, RegOpenKeyExW};
    let mut out = Vec::new();
    for guid in USER_ASSIST {
        let path = HSTRING::from(format!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\UserAssist\{guid}\Count"));
        let mut key = HKEY::default();
        unsafe {
            if RegOpenKeyExW(HKEY_CURRENT_USER, &path, None, KEY_READ, &mut key).is_err() {
                continue;
            }
            for i in 0.. {
                let (mut name, mut data) = ([0u16; 1024], [0u8; 72]);
                let (mut nl, mut dl) = (name.len() as u32, data.len() as u32);
                let r = RegEnumValueW(key, i, Some(PWSTR(name.as_mut_ptr())), &mut nl, None, None, Some(data.as_mut_ptr()), Some(&mut dl));
                if r == ERROR_NO_MORE_ITEMS {
                    break;
                }
                // Windows 7+ records are 72 bytes; anything else (UEME_CTLSESSION...) errs or is short.
                if r.is_err() || dl != 72 {
                    continue;
                }
                let count = u32::from_le_bytes(data[4..8].try_into().unwrap());
                let time = u64::from_le_bytes(data[60..68].try_into().unwrap());
                out.push((rot13(&String::from_utf16_lossy(&name[..nl as usize])), count, time));
            }
            _ = RegCloseKey(key);
        }
    }
    out
}

/// A UserAssist entry as something to launch, or None for junk (setup, help, gone, Explorer...).
fn to_prog(raw: &str, names: &HashMap<String, String>) -> Option<Prog> {
    let shown = names.get(&raw.to_lowercase()).cloned();
    let junk = |s: &str| {
        let s = s.to_lowercase();
        ["uninst", "setup", "install", "help", "readme", "léame", "explorer", "msiexec", "rundll32", "dllhost", "consent", "werfault", "openwith"].iter().any(|w| s.contains(w))
    };
    // No backslash: an AppUserModelID; only those Start knows (that also drops UEME_* counters).
    if !raw.contains('\\') {
        let name = shown?;
        return (!junk(raw) && !junk(&name)).then(|| Prog { name, key: format!("{APPS}{raw}") });
    }
    let path = resolve(raw)?;
    let file = path.rsplit('\\').next()?.to_lowercase();
    if !(file.ends_with(".exe") || file.ends_with(".lnk")) || junk(&file) || !Path::new(&path).exists() {
        return None;
    }
    let name = shown.unwrap_or_else(|| stem(&path));
    Some(Prog { name, key: path })
}

/// `{known folder GUID}\rest` -> a real path; other paths as they are.
fn resolve(raw: &str) -> Option<String> {
    let Some(rest) = raw.strip_prefix('{') else { return Some(raw.into()) };
    let (guid, rest) = rest.split_once('}')?;
    let id = unsafe { CLSIDFromString(&HSTRING::from(format!("{{{guid}}}"))) }.ok()?;
    Some(format!("{}{rest}", known(&id)?))
}

/// The program file behind an app key (`shell:AppsFolder\{known folder}\x.exe` or a path): the
/// exe / shortcut that "Run as administrator", "Open file location" and Properties act on. None
/// for packaged apps and links.
pub fn app_path(key: &str) -> Option<String> {
    let raw = key.strip_prefix(APPS).unwrap_or(key);
    let ok = |p: &String| {
        let f = p.to_lowercase();
        (f.ends_with(".exe") || f.ends_with(".lnk")) && Path::new(p).exists()
    };
    // Desktop apps listed by an id of their own (Edge: `MSEdge`) keep their target in the entry.
    resolve(raw).filter(ok).or_else(|| entry_target(key).filter(ok))
}

/// An Apps-folder entry's shortcut target (System.Link.TargetParsingPath).
fn entry_target(key: &str) -> Option<String> {
    use windows::Win32::Storage::EnhancedStorage::PKEY_Link_TargetParsingPath;
    use windows::Win32::UI::Shell::{IShellItem2, SHCreateItemFromParsingName};
    unsafe {
        _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let item: IShellItem2 = SHCreateItemFromParsingName(&HSTRING::from(key), None).ok()?;
        let p = item.GetString(&PKEY_Link_TargetParsingPath).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as _));
        s.filter(|s| !s.is_empty())
    }
}

/// What a folder's shell name opens, as that folder's own path: Documents, Pictures, Videos,
/// Music or Downloads. `shell:Personal` is Documents, the user's own. `None`: not a folder.
///
/// The shell's library (Documents redirected, or a library) would open in Explorer at a different
/// path, but this gives the known folder's own location: Start shows the path Explorer opens.
pub fn shell_folder_open(key: &str) -> Option<String> {
    known(&folder_id(key)?)
}

/// The user's Documents folder, the path Explorer opens. `None` when Windows won't say.
pub fn documents() -> Option<String> {
    use windows::Win32::UI::Shell::FOLDERID_Documents;
    known(&FOLDERID_Documents)
}

/// The folder a Start/launch key is, as its Windows folder ID, or `None` when it isn't a folder.
/// `shell:Personal` is Documents; the "My ..." names are their folder IDs; anything else is no.
fn folder_id(key: &str) -> Option<GUID> {
    use windows::Win32::UI::Shell::{FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_Music, FOLDERID_Pictures, FOLDERID_Videos};
    // `shell:Personal` is Documents (the user's own); "My ..." names are their folder IDs.
    match key.to_ascii_lowercase().as_str() {
        "shell:personal" | "shell:my documents" => Some(FOLDERID_Documents),
        "shell:my music" => Some(FOLDERID_Music),
        "shell:my pictures" => Some(FOLDERID_Pictures),
        "shell:my video" => Some(FOLDERID_Videos),
        "shell:downloads" => Some(FOLDERID_Downloads),
        _ => None,
    }
}

pub(crate) fn known(id: &GUID) -> Option<String> {
    use windows::Win32::UI::Shell::{KF_FLAG_DEFAULT, SHGetKnownFolderPath};
    unsafe {
        let p = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as _));
        s
    }
}

/// Start's apps by lowercased parsing name (the part after `shell:AppsFolder\`) -> display name.
fn app_names(all: &[(String, String)]) -> HashMap<String, String> {
    all.iter().filter_map(|(n, k)| Some((k.strip_prefix(APPS)?.to_lowercase(), n.clone()))).collect()
}

fn stem(path: &str) -> String {
    Path::new(path).file_stem().map_or_else(|| path.into(), |s| s.to_string_lossy().into_owned())
}

/* ---------------- what changed ---------------- */

/// Changes whenever Start's app list can have: a folder of either Start Menu tree gained, lost or
/// renamed an entry, or a packaged app was (un)installed for this user. Cheap (a few ms): folder
/// times and one registry key, no shell calls; the list itself is read only when this moves.
// ponytail: a shortcut edited in place (same name) doesn't move it; it shows after any install.
pub fn apps_stamp() -> u64 {
    use std::hash::{Hash, Hasher};
    use windows::Win32::UI::Shell::{FOLDERID_CommonPrograms, FOLDERID_Programs};
    fn dirs<H: Hasher>(p: &Path, h: &mut H) {
        std::fs::metadata(p).and_then(|m| m.modified()).ok().hash(h);
        for e in std::fs::read_dir(p).into_iter().flatten().flatten() {
            if e.file_type().is_ok_and(|t| t.is_dir()) {
                dirs(&e.path(), h);
            }
        }
    }
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for id in [FOLDERID_Programs, FOLDERID_CommonPrograms] {
        if let Some(d) = known(&id) {
            d.hash(&mut h);
            dirs(Path::new(&d), &mut h);
        }
    }
    key_time(r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\Repository\Packages").hash(&mut h);
    h.finish()
}

/// Changes when a program ran (Explorer wrote its UserAssist counters, Z LAG Dock its launches.json):
/// time for `frequent` again.
pub fn used_stamp() -> u64 {
    let own = std::fs::metadata(launches_path()).and_then(|m| m.modified()).map_or(0, filetime);
    USER_ASSIST.iter().fold(own, |a, g| a.rotate_left(1) ^ key_time(&format!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\UserAssist\{g}\Count")))
}

/// An HKCU key's last write time (FILETIME as u64), 0 without the key.
fn key_time(path: &str) -> u64 {
    use windows::Win32::Foundation::FILETIME;
    use windows::Win32::System::Registry::{HKEY, HKEY_CURRENT_USER, KEY_READ, RegCloseKey, RegOpenKeyExW, RegQueryInfoKeyW};
    let mut key = HKEY::default();
    let mut ft = FILETIME::default();
    unsafe {
        if RegOpenKeyExW(HKEY_CURRENT_USER, &HSTRING::from(path), None, KEY_READ, &mut key).is_err() {
            return 0;
        }
        _ = RegQueryInfoKeyW(key, None, None, None, None, None, None, None, None, None, None, Some(&mut ft));
        _ = RegCloseKey(key);
    }
    (ft.dwHighDateTime as u64) << 32 | ft.dwLowDateTime as u64
}

/* ---------------- all programs ---------------- */

/// The user's and all users' Start Menu\Programs as one tree, folders first, A–Z, localized
/// names; plus Store apps that have no shortcut, at the top level. `all`: apps::all_apps().
pub fn programs_tree(all: &[(String, String)]) -> Vec<Node> {
    use windows::Win32::UI::Shell::{FOLDERID_CommonPrograms, FOLDERID_Programs};
    unsafe { _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let mut tree = Vec::new();
    for id in [FOLDERID_Programs, FOLDERID_CommonPrograms] {
        if let Some(dir) = known(&id) {
            merge(&mut tree, walk(Path::new(&dir)));
        }
    }
    let mut seen = HashSet::new();
    item_names(&tree, &mut seen);
    // ponytail: "covered" = same display name as a shortcut; packaged apps (PFN!App) only.
    for (name, key) in all {
        if key.contains('!') && !seen.contains(&name.to_lowercase()) {
            tree.push(Node::Item(Prog { name: name.clone(), key: key.clone() }));
        }
    }
    sort(&mut tree);
    tree
}

fn walk(dir: &Path) -> Vec<Node> {
    let Ok(rd) = std::fs::read_dir(dir) else { return Vec::new() };
    rd.flatten()
        .filter_map(|e| {
            let p = e.path();
            if e.file_type().ok()?.is_dir() {
                let kids = walk(&p);
                return (!kids.is_empty()).then(|| Node::Folder { name: shown(&p), kids });
            }
            let ext = p.extension()?.to_str()?.to_ascii_lowercase();
            if !matches!(ext.as_str(), "lnk" | "url" | "appref-ms") {
                return None; // desktop.ini and friends
            }
            // With "hide extensions" off the display name keeps it: not in a menu.
            let mut name = shown(&p);
            let cut = name.len().saturating_sub(ext.len() + 1);
            if name.get(cut..).is_some_and(|s| s.eq_ignore_ascii_case(&format!(".{ext}"))) {
                name.truncate(cut);
            }
            Some(Node::Item(Prog { name, key: p.to_string_lossy().into_owned() }))
        })
        .collect()
}

/// The name Explorer shows (desktop.ini's LocalizedResourceName etc.), else the file stem.
fn shown(p: &Path) -> String {
    use windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES;
    use windows::Win32::UI::Shell::{SHFILEINFOW, SHGFI_DISPLAYNAME, SHGetFileInfoW};
    let mut fi = SHFILEINFOW::default();
    let ok = unsafe { SHGetFileInfoW(&HSTRING::from(p.as_os_str()), FILE_FLAGS_AND_ATTRIBUTES(0), Some(&mut fi), size_of::<SHFILEINFOW>() as u32, SHGFI_DISPLAYNAME) } != 0;
    let n = fi.szDisplayName.iter().position(|&c| c == 0).unwrap_or(0);
    if ok && n > 0 { String::from_utf16_lossy(&fi.szDisplayName[..n]) } else { stem(&p.to_string_lossy()) }
}

/// Folders merged by name (case-insensitive); the same shortcut in both trees is kept once.
fn merge(into: &mut Vec<Node>, from: Vec<Node>) {
    for n in from {
        let k = (n.name().to_lowercase(), matches!(n, Node::Folder { .. }));
        match (into.iter_mut().find(|a| (a.name().to_lowercase(), matches!(a, Node::Folder { .. })) == k), n) {
            (Some(Node::Folder { kids, .. }), Node::Folder { kids: more, .. }) => merge(kids, more),
            (Some(_), _) => {}
            (None, n) => into.push(n),
        }
    }
}

fn sort(nodes: &mut [Node]) {
    nodes.sort_by_cached_key(|n| (!matches!(n, Node::Folder { .. }), n.name().to_lowercase()));
    for n in nodes {
        if let Node::Folder { kids, .. } = n {
            sort(kids);
        }
    }
}

fn item_names(nodes: &[Node], out: &mut HashSet<String>) {
    for n in nodes {
        match n {
            Node::Folder { kids, .. } => item_names(kids, out),
            Node::Item(p) => {
                out.insert(p.name.to_lowercase());
            }
        }
    }
}

/* ---------------- pins ---------------- */

/// Start pins in order. Names: the dock pin's, Start's app name (`all`: apps::all_apps()), else
/// the file stem.
pub fn start_pins(all: &[(String, String)]) -> Vec<Prog> {
    let st = settings::load_state();
    let names = app_names(all);
    st.start_pins
        .iter()
        .map(|key| {
            let name = st.pins.iter().find(|p| p.app == *key).map(|p| p.name.clone())
                .or_else(|| names.get(&key.strip_prefix(APPS)?.to_lowercase()).cloned())
                .or_else(|| key.starts_with("::{").then(|| super::apps::shell_name(key)).flatten())
                .unwrap_or_else(|| stem(key));
            Prog { name, key: key.clone() }
        })
        .collect()
}

/// Pin (to the end) / unpin `key`. Only the key is stored; `start_pins` finds the name again.
pub fn set_start_pin(key: &str, _name: &str, on: bool) {
    _ = settings::update_state(|s| {
        s.start_pins.retain(|k| k != key);
        if on {
            s.start_pins.push(key.into());
        } else {
            // An unpinned tile forgets its size: pinned again, it comes back medium.
            s.start_tile_sizes.retain(|k, _| !k.eq_ignore_ascii_case(key));
        }
    });
}

/* ---------------- Windows' own Start pins ---------------- */

/// Windows' Start pins as Z LAG Dock's keys, from Export-StartLayout's list (start2.bin, where Windows
/// keeps them, is encrypted). None: it couldn't be read. Blocks (~1 s: PowerShell).
fn windows_pins() -> Option<Vec<String>> {
    use std::os::windows::process::CommandExt;
    let out = std::env::temp_dir().join(format!("Z LAG Dock-start-{}.json", std::process::id()));
    let cmd = format!("Export-StartLayout -Path '{}'", out.display());
    let ok = std::process::Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &cmd])
        .creation_flags(windows::Win32::System::Threading::CREATE_NO_WINDOW.0)
        .status()
        .is_ok_and(|s| s.success());
    let text = std::fs::read_to_string(&out).ok();
    _ = std::fs::remove_file(&out);
    parse_layout(&text.filter(|_| ok)?)
}

/// Export-StartLayout's `pinnedList`: a Store app by its AUMID, a program by its shortcut (Windows
/// pins a desktop icon by the Start Menu's shortcut of the same program).
fn parse_layout(text: &str) -> Option<Vec<String>> {
    let v: serde_json::Value = serde_json::from_str(text).ok()?;
    let expand = |s: &str| -> String { s.split('%').enumerate().map(|(i, p)| if i % 2 == 1 { std::env::var(p).unwrap_or_else(|_| format!("%{p}%")) } else { p.to_string() }).collect() };
    let pins = v.get("pinnedList")?.as_array()?.iter().filter_map(|p| match p.get("packagedAppId").and_then(|v| v.as_str()) {
        Some(id) => Some(super::apps::canonical_app(&format!("{APPS}{id}"))),
        None => Some(super::apps::canonical_app(&expand(p.get("desktopAppLink")?.as_str()?))),
    });
    Some(pins.collect())
}

/// Pins made in Windows' own Start since Z LAG Dock last looked ("Pin to Start" on a desktop icon, in
/// Explorer) go to the end of Z LAG Dock's Start. The first look only remembers Windows' list: what
/// was pinned there before isn't brought over. Blocks: not on a UI thread.
pub fn import_windows_pins() {
    let Some(now) = windows_pins() else { return };
    _ = settings::update_state(|s| {
        if let Some(seen) = &s.win_start_pins {
            for k in now.iter().filter(|k| !seen.contains(k)) {
                if !s.start_pins.iter().any(|p| p.eq_ignore_ascii_case(k)) {
                    s.start_pins.push(k.clone());
                }
            }
        }
        s.win_start_pins = Some(now);
    });
}

/// Import Windows' Start pins now and each time they change, from then on (while Z LAG Dock's Start is
/// in use; once started it stays: a change costs one PowerShell run). Windows writes them to
/// start2.bin: its folder is watched, and only that file's change counts.
pub fn watch_windows_pins() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use windows::Win32::Storage::FileSystem::{FILE_NOTIFY_CHANGE_LAST_WRITE, FindFirstChangeNotificationW, FindNextChangeNotification};
    use windows::Win32::System::Threading::{INFINITE, WaitForSingleObject};
    use windows::Win32::UI::Shell::FOLDERID_LocalAppData;
    static ON: AtomicBool = AtomicBool::new(false);
    if ON.swap(true, Ordering::AcqRel) {
        return;
    }
    std::thread::spawn(|| {
        let Some(local) = known(&FOLDERID_LocalAppData) else { return };
        let dir = format!(r"{local}\Packages\Microsoft.Windows.StartMenuExperienceHost_cw5n1h2txyewy\LocalState");
        let stamp = || std::fs::metadata(format!(r"{dir}\start2.bin")).and_then(|m| m.modified()).ok();
        let mut last = stamp();
        import_windows_pins();
        let Ok(h) = (unsafe { FindFirstChangeNotificationW(&HSTRING::from(dir.as_str()), false, FILE_NOTIFY_CHANGE_LAST_WRITE) }) else { return };
        loop {
            unsafe { WaitForSingleObject(h, INFINITE) };
            std::thread::sleep(std::time::Duration::from_secs(1)); // Windows may write it more than once
            if unsafe { FindNextChangeNotification(h) }.is_err() {
                return;
            }
            let now = stamp();
            if now != last {
                last = now;
                import_windows_pins();
            }
        }
    });
}

/* ---------------- tile sizes (the Windows 8.1 Start screen) ---------------- */

/// The sizes a tile has, as `start_tile_sizes` stores them ("medium" is the default).
pub const TILE_SIZES: [&str; 4] = ["small", "medium", "wide", "large"];

/// The size stored for pin `key` (keys compare ignoring case, like the pins): "small" | "medium" |
/// "wide" | "large"; "medium" without one or with a value this version doesn't know.
pub fn tile_size(sizes: &std::collections::BTreeMap<String, String>, key: &str) -> &'static str {
    let v = sizes.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v.as_str());
    match v {
        Some("small") => "small",
        Some("wide") => "wide",
        Some("large") => "large",
        _ => "medium",
    }
}

/// The stored sizes (state.json), for Start's worker.
pub fn tile_sizes() -> std::collections::BTreeMap<String, String> {
    settings::load_state().start_tile_sizes
}

/// Give pin `key` this size. "medium" stores nothing (it's what no entry means).
pub fn set_tile_size(key: &str, size: &str) {
    _ = settings::update_state(|s| {
        s.start_tile_sizes.retain(|k, _| !k.eq_ignore_ascii_case(key));
        if matches!(size, "small" | "wide" | "large") {
            s.start_tile_sizes.insert(key.into(), size.into());
        }
    });
}

/* ---------------- power ---------------- */

/// Whether hibernation is on (powercfg /h), for Start's "Hibernate". Quick: no I/O to speak of.
pub fn can_hibernate() -> bool {
    unsafe { windows::Win32::System::Power::IsPwrHibernateAllowed() }
}

/// Hibernate, through shutdown.exe like apps::power's other actions (it enables the privilege).
pub fn hibernate() {
    use std::os::windows::process::CommandExt;
    use windows::Win32::System::Threading::CREATE_NO_WINDOW;
    let exe = format!(r"{}\System32\shutdown.exe", std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into()));
    _ = std::process::Command::new(exe).arg("/h").creation_flags(CREATE_NO_WINDOW.0).spawn();
}

/* ---------------- the user ---------------- */

/// The account picture as straight RGBA, `size`x`size`.
// ponytail: stretched to a square (account pictures are square); crop if a non-square one shows up.
/// Decoded once per file, time and size: Start asks on every open.
pub fn user_picture(size: u32) -> Option<(u32, u32, Vec<u8>)> {
    type Pic = (String, Option<std::time::SystemTime>, u32, Option<(u32, u32, Vec<u8>)>);
    static LAST: std::sync::Mutex<Option<Pic>> = std::sync::Mutex::new(None);
    let path = registry_picture().or_else(picture_path).filter(|p| Path::new(p).exists()).or_else(|| {
        Some(format!(r"{}\Microsoft\User Account Pictures\user.png", std::env::var("ProgramData").ok()?))
    })?;
    let time = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((p, t, s, pic)) = last.as_ref() {
        if *p == path && *t == time && *s == size {
            return pic.clone();
        }
    }
    let pic = decode(&path, size.max(1));
    *last = Some((path, time, size, pic.clone()));
    pic
}

/// The current account's picture as Settings stores it (HKLM\...\AccountPicture\Users\<SID>\Image448,
/// what Windows' own Start shows; works for Microsoft and local accounts).
fn registry_picture() -> Option<String> {
    use windows::Win32::Foundation::{CloseHandle, HANDLE, HLOCAL, LocalFree};
    use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
    use windows::Win32::Security::{GetTokenInformation, TOKEN_QUERY, TOKEN_USER, TokenUser};
    use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    unsafe {
        let mut tok = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut tok).ok()?;
        let mut buf = vec![0u8; 256];
        let mut n = 0u32;
        let got = GetTokenInformation(tok, TokenUser, Some(buf.as_mut_ptr().cast()), buf.len() as u32, &mut n);
        _ = CloseHandle(tok);
        got.ok()?;
        let sid = (*(buf.as_ptr() as *const TOKEN_USER)).User.Sid;
        let mut s = PWSTR::null();
        ConvertSidToStringSidW(sid, &mut s).ok()?;
        let sid = s.to_string().ok();
        _ = LocalFree(Some(HLOCAL(s.0 as _)));
        let key = HSTRING::from(format!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\AccountPicture\Users\{}", sid?));
        let mut bytes = 0u32;
        RegGetValueW(HKEY_LOCAL_MACHINE, &key, w!("Image448"), RRF_RT_REG_SZ, None, None, Some(&mut bytes)).ok().ok()?;
        let mut v = vec![0u16; bytes as usize / 2];
        RegGetValueW(HKEY_LOCAL_MACHINE, &key, w!("Image448"), RRF_RT_REG_SZ, None, Some(v.as_mut_ptr().cast()), Some(&mut bytes)).ok().ok()?;
        Some(String::from_utf16_lossy(&v).trim_end_matches('\0').to_string())
    }
}

/// shell32!SHGetUserPicturePathW, ordinal 261: undocumented, what Open-Shell / StartIsBack use.
/// SGUPP_CREATEPICTURESDIR makes it write the current picture to a file if needed.
fn picture_path() -> Option<String> {
    use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
    type F = unsafe extern "system" fn(PCWSTR, u32, PWSTR, u32) -> HRESULT;
    unsafe {
        let m = LoadLibraryW(w!("shell32.dll")).ok()?;
        let f: F = std::mem::transmute(GetProcAddress(m, PCSTR(261 as *const u8))?);
        let mut buf = [0u16; 260];
        f(PCWSTR::null(), 0x8000_0000, PWSTR(buf.as_mut_ptr()), buf.len() as u32).ok().ok()?;
        let n = buf.iter().position(|&c| c == 0)?;
        (n > 0).then(|| String::from_utf16_lossy(&buf[..n]))
    }
}

/// Any image WIC reads, scaled to `size`x`size` RGBA.
fn decode(path: &str, size: u32) -> Option<(u32, u32, Vec<u8>)> {
    use windows::Win32::Graphics::Imaging::{
        CLSID_WICImagingFactory, GUID_WICPixelFormat32bppBGRA, IWICImagingFactory, WICBitmapDitherTypeNone,
        WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnDemand,
    };
    unsafe {
        _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let f: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let dec = f.CreateDecoderFromFilename(&HSTRING::from(path), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand).ok()?;
        let conv = f.CreateFormatConverter().ok()?;
        conv.Initialize(&dec.GetFrame(0).ok()?, &GUID_WICPixelFormat32bppBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom).ok()?;
        let scaled = f.CreateBitmapScaler().ok()?;
        scaled.Initialize(&conv, size, size, WICBitmapInterpolationModeFant).ok()?;
        let mut px = vec![0u8; (size * size * 4) as usize];
        scaled.CopyPixels(std::ptr::null(), size * 4, &mut px).ok()?;
        // WIC's scaler swaps red and blue on 32bppRGBA: decode as BGRA, swap here (as notifications.rs).
        px.chunks_exact_mut(4).for_each(|p| p.swap(0, 2));
        Some((size, size, px))
    }
}

/// The user's display name (full name), else the account name.
pub fn display_name() -> String {
    use windows::Win32::Security::Authentication::Identity::{GetUserNameExW, NameDisplay};
    let mut buf = [0u16; 256];
    let mut n = buf.len() as u32;
    let ok: bool = unsafe { GetUserNameExW(NameDisplay, Some(PWSTR(buf.as_mut_ptr())), &mut n) }.into();
    if ok && n > 0 && (n as usize) < buf.len() {
        return String::from_utf16_lossy(&buf[..n as usize]);
    }
    std::env::var("USERNAME").unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_layout_keys() {
        let app = std::env::var("APPDATA").unwrap();
        let t = r#"{"pinnedList":[{"packagedAppId":"Microsoft.Paint_8wekyb3d8bbwe!App"},{"desktopAppLink":"%APPDATA%\\X\\Nope.lnk"},{"secondaryTile":{}}]}"#;
        assert_eq!(parse_layout(t).unwrap(), [format!("{APPS}Microsoft.Paint_8wekyb3d8bbwe!App"), format!(r"{app}\X\Nope.lnk")]);
        assert_eq!(parse_layout("nope"), None);
    }

    #[test]
    fn recent_files_are_documents() {
        let dir = std::env::temp_dir().join("Z LAG Dock-test-recent.dir");
        std::fs::create_dir_all(&dir).unwrap();
        let at = |n: &str| dir.join(n).to_string_lossy().into_owned();
        for n in ["notes.txt", "setup.exe"] {
            std::fs::write(at(n), "").unwrap();
        }
        assert!(is_recent(&at("notes.txt")));
        assert!(is_recent(r"\\server\share\notes.txt")); // not looked for
        for n in [at("setup.exe"), at("gone.txt"), at(""), dir.to_string_lossy().into_owned()] {
            assert!(!is_recent(&n), "{n}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn folder_shell_names() {
        // The GUID a shell folder name maps to, compared by value (a GUID's Debug is not its name).
        use windows::Win32::UI::Shell::{FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_Music, FOLDERID_Pictures, FOLDERID_Videos};
        let id = |k: &str| folder_id(k);
        assert_eq!(id("shell:Personal"), Some(FOLDERID_Documents));
        assert_eq!(id("shell:my documents"), Some(FOLDERID_Documents));
        assert_eq!(id("shell:my music"), Some(FOLDERID_Music));
        assert_eq!(id("shell:my pictures"), Some(FOLDERID_Pictures));
        assert_eq!(id("shell:my video"), Some(FOLDERID_Videos));
        assert_eq!(id("shell:downloads"), Some(FOLDERID_Downloads));
        assert_eq!(id("shell:AppsFolder\\A.B!App"), None); // an app, not a folder
        assert_eq!(id("C:\\Windows"), None);
        assert_eq!(id(""), None);
    }

    #[test]
    fn rot13_decodes_user_assist_names() {
        assert_eq!(rot13(r"{S38OS404-1Q43-42S2-9305-67QR0O28SP23}\abgrcnq.rkr"), r"{F38BF404-1D43-42F2-9305-67DE0B28FC23}\notepad.exe");
        assert_eq!(rot13(&rot13("Mixed 123 ñ")), "Mixed 123 ñ");
    }

    #[test]
    fn targets() {
        // Not a shortcut, or one that can't be read: the key, lowercased.
        assert_eq!(target(r"shell:AppsFolder\Microsoft.WindowsCalculator_8wekyb3d8bbwe!App"), r"shell:appsfolder\microsoft.windowscalculator_8wekyb3d8bbwe!app");
        assert_eq!(target(r"C:\Nope\Gone.LNK"), r"c:\nope\gone.lnk");
        assert_eq!(target(r"C:\Windows\System32\CMD.exe"), r"c:\windows\system32\cmd.exe");
    }

    #[test]
    fn tile_sizes_default_to_medium() {
        let m: std::collections::BTreeMap<String, String> = [("A.exe", "wide"), ("b.exe", "large"), ("c.exe", "small"), ("d.exe", "huge")].map(|(k, v)| (k.to_string(), v.to_string())).into_iter().collect();
        assert_eq!((tile_size(&m, "a.EXE"), tile_size(&m, "b.exe"), tile_size(&m, "c.exe")), ("wide", "large", "small"));
        // Not there, or a size from another version: medium.
        assert_eq!((tile_size(&m, "d.exe"), tile_size(&m, "none.exe"), tile_size(&Default::default(), "a.exe")), ("medium", "medium", "medium"));
        assert!(TILE_SIZES.iter().all(|s| *s == "medium" || tile_size(&[("k".to_string(), s.to_string())].into_iter().collect(), "k") == *s));
    }

    #[test]
    fn tree_merges_and_sorts() {
        let it = |n: &str| Node::Item(Prog { name: n.into(), key: n.into() });
        let dir = |n: &str, kids: Vec<Node>| Node::Folder { name: n.into(), kids };
        let mut t = vec![it("zed"), dir("Tools", vec![it("b")])];
        merge(&mut t, vec![dir("tools", vec![it("a"), it("B")]), it("Alpha"), dir("Games", vec![it("x")]), it("ZED")]);
        sort(&mut t);
        assert_eq!(t, vec![dir("Games", vec![it("x")]), dir("Tools", vec![it("a"), it("b")]), it("Alpha"), it("zed")]);
    }
}
