//! Z LAG Dock's own file index, for Start's search: the folders the user picks (Settings > Start >
//! Search), read by Z LAG Dock itself, whatever Windows' index covers. Kept fresh without polling:
//! Windows tells a watcher thread when a name changes under a folder (FindFirstChangeNotification),
//! and that folder alone is read again a moment after the changes stop.
//!
//! Each folder is one `Tree`: every name in two flat buffers (as written, and folded, one line
//! each), each entry a few integers (its folder, size, date): ~30 bytes a file, no allocation per
//! entry. Reading it is parallel (FindFirstFileEx's basic info, large fetches, a thread per core).
//! A name search is one SIMD substring scan of the folded buffer (memchr's memmem, GB/s) and a
//! check of the few lines it lands on. A content search reads the text files (newest first) on
//! every core, lower-cases them in place and runs the same scan, and stops when told to.

use super::appsearch::fold;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_REPARSE_POINT, FILE_ATTRIBUTE_SYSTEM, FILE_NOTIFY_CHANGE_DIR_NAME, FILE_NOTIFY_CHANGE_FILE_NAME, FIND_FIRST_EX_LARGE_FETCH, FindClose, FindCloseChangeNotification, FindExInfoBasic,
    FindExSearchNameMatch, FindFirstChangeNotificationW, FindFirstFileExW, FindNextChangeNotification, FindNextFileW, WIN32_FIND_DATAW,
};
use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN, WaitForMultipleObjects};
use windows::core::HSTRING;

/// What to read: the folders, names or paths to leave out (`*` matches anything: `*.tmp`), and
/// whether hidden and system files count.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Opts {
    pub folders: Vec<String>,
    pub exclude: Vec<String>,
    pub hidden: bool,
}

/// One folder's names. Entry `i`: its name `names[name_off[i]..name_off[i + 1]]`, folded
/// `folded[fold_off[i]..fold_off[i + 1] - 1]` (each line ends in '\n'), the folder it is in
/// (`parent`, a folder id: 0 is the root), its own folder id if it is a folder that was read
/// (`dir`, else NONE), FOLDER if it is a folder at all, its size (saturated) and its last change
/// (Unix seconds).
pub struct Tree {
    root: String,
    names: String,
    name_off: Vec<u32>,
    folded: Vec<u8>,
    fold_off: Vec<u32>,
    parent: Vec<u32>,
    flags: Vec<u8>,
    size: Vec<u32>,
    mtime: Vec<u32>,
    /// Folder id -> its entry (NONE for the root).
    dir_entry: Vec<u32>,
}

const NONE: u32 = u32::MAX;
const FOLDER: u8 = 1;

/// A file or folder found: its path, its name, whether it is a folder, its last change.
#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub path: String,
    pub name: String,
    pub folder: bool,
    pub mtime: u32,
}

impl Tree {
    fn len(&self) -> usize {
        self.parent.len()
    }

    fn name(&self, i: usize) -> &str {
        &self.names[self.name_off[i] as usize..self.name_off[i + 1] as usize]
    }

    fn folded(&self, i: usize) -> &[u8] {
        &self.folded[self.fold_off[i] as usize..self.fold_off[i + 1] as usize - 1]
    }

    /// The entry's path: its folders' names up to the root.
    fn path(&self, i: usize) -> String {
        let mut parts = vec![self.name(i)];
        let mut d = self.parent[i];
        while d != 0 {
            let e = self.dir_entry[d as usize] as usize;
            parts.push(self.name(e));
            d = self.parent[e];
        }
        let mut p = self.root.trim_end_matches('\\').to_string();
        for s in parts.iter().rev() {
            p.push('\\');
            p.push_str(s);
        }
        p
    }

    fn hit(&self, i: usize) -> Hit {
        Hit { path: self.path(i), name: self.name(i).to_string(), folder: self.flags[i] & FOLDER != 0, mtime: self.mtime[i] }
    }

    /// The entry the folded buffer's byte `at` is in.
    fn entry_at(&self, at: usize) -> usize {
        self.fold_off.partition_point(|&o| o as usize <= at) - 1
    }
}

/* ---------------- reading a folder ---------------- */

/// One name read: the folder it is in, its own folder id (NONE: not a folder that is read).
struct Rec {
    parent: u32,
    dir: u32,
    folder: bool,
    size: u32,
    mtime: u32,
    name: String,
    folded: String,
}

/// `pat` (folded) matches `s` (folded), `*` standing for anything.
fn glob(pat: &str, s: &str) -> bool {
    match pat.split_once('*') {
        None => pat == s,
        Some((head, rest)) => {
            let Some(mut s) = s.strip_prefix(head) else { return false };
            let parts: Vec<&str> = rest.split('*').collect();
            for (k, p) in parts.iter().enumerate() {
                if k == parts.len() - 1 {
                    return s.ends_with(p) && s.len() >= p.len();
                }
                match s.find(p) {
                    Some(at) => s = &s[at + p.len()..],
                    None => return false,
                }
            }
            true
        }
    }
}

/// Whether a name (or, for a pattern with a `\`, a whole path) is left out. Both folded.
fn excluded(ex: &[String], name: &str, path: &str) -> bool {
    ex.iter().any(|p| if p.contains('\\') { path == p.trim_end_matches('\\') || path.starts_with(&format!("{}\\", p.trim_end_matches('\\'))) } else { glob(p, name) })
}

/// What the search leaves out unless the user changes it: version control, package and build
/// caches, apps' own data, the recycle bin.
pub const DEFAULT_EXCLUDE: &[&str] = &["node_modules", ".git", ".svn", ".hg", "__pycache__", ".venv", ".cache", ".gradle", ".vs", ".idea", "AppData", "$RECYCLE.BIN", "System Volume Information"];

/// Unix seconds of a FILETIME, saturated to u32.
fn unix(lo: u32, hi: u32) -> u32 {
    let t = ((hi as u64) << 32 | lo as u64) / 10_000_000;
    t.saturating_sub(11_644_473_600).min(u32::MAX as u64) as u32
}

/// Every name in `dir` (not `.` / `..`): (name, attributes, size, last change).
fn list(dir: &str, mut each: impl FnMut(String, u32, u64, u32)) {
    // `\\?\`: past MAX_PATH.
    let pat = HSTRING::from(if dir.starts_with(r"\\") { format!("{dir}\\*") } else { format!(r"\\?\{dir}\*") });
    let mut d = WIN32_FIND_DATAW::default();
    unsafe {
        let Ok(h) = FindFirstFileExW(&pat, FindExInfoBasic, &mut d as *mut _ as _, FindExSearchNameMatch, None, FIND_FIRST_EX_LARGE_FETCH) else { return };
        loop {
            let n = d.cFileName.iter().position(|&c| c == 0).unwrap_or(d.cFileName.len());
            let w = &d.cFileName[..n];
            if w != [46] && w != [46, 46] {
                each(String::from_utf16_lossy(w), d.dwFileAttributes, (d.nFileSizeHigh as u64) << 32 | d.nFileSizeLow as u64, unix(d.ftLastWriteTime.dwLowDateTime, d.ftLastWriteTime.dwHighDateTime));
            }
            if FindNextFileW(h, &mut d).is_err() {
                break;
            }
        }
        _ = FindClose(h);
    }
}

/// Read `root` and everything under it, on every core (up to 8: past that the disk is the limit).
pub fn scan(root: &str, o: &Opts) -> Tree {
    let ex: Vec<String> = o.exclude.iter().map(|e| fold(e.trim())).filter(|e| !e.is_empty()).collect();
    // A path is only built and folded for the patterns that are paths.
    let (by_path, by_name): (Vec<String>, Vec<String>) = ex.into_iter().partition(|p| p.contains('\\'));
    let skip = if o.hidden { 0 } else { FILE_ATTRIBUTE_HIDDEN.0 | FILE_ATTRIBUTE_SYSTEM.0 };
    let root = root.trim_end_matches('\\').to_string();
    // Folders to read (id, path) and how many are queued or being read (both under the lock: a
    // worker that saw work pending can't miss the wake-up of the last one), the next folder id.
    let queue = Mutex::new((vec![(0u32, root.clone())], 1usize));
    let (wake, ids) = (Condvar::new(), AtomicU32::new(1));
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).min(8);
    let outs: Vec<Vec<Rec>> = std::thread::scope(|s| {
        let work = || {
            // Background priority (CPU and disk): reading thousands of folders never slows what the
            // user is doing. The scoped thread ends with it.
            unsafe { _ = SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN) };
            let mut out = Vec::new();
            let mut subs = Vec::new();
            loop {
                let job = {
                    let mut q = queue.lock().unwrap_or_else(|e| e.into_inner());
                    loop {
                        if let Some(j) = q.0.pop() {
                            break Some(j);
                        }
                        if q.1 == 0 {
                            break None;
                        }
                        q = wake.wait(q).unwrap();
                    }
                };
                let Some((id, dir)) = job else { break };
                list(&dir, |name, attr, size, mtime| {
                    if attr & skip != 0 {
                        return;
                    }
                    let folded = fold(&name);
                    if by_name.iter().any(|p| glob(p, &folded)) || (!by_path.is_empty() && excluded(&by_path, &folded, &fold(&format!("{dir}\\{name}")))) {
                        return;
                    }
                    let folder = attr & FILE_ATTRIBUTE_DIRECTORY.0 != 0;
                    // A junction or link to a folder: listed, not followed (it may loop).
                    let dir = if folder && attr & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0 {
                        let d = ids.fetch_add(1, Ordering::Relaxed);
                        subs.push((d, format!("{dir}\\{name}")));
                        d
                    } else {
                        NONE
                    };
                    out.push(Rec { parent: id, dir, folder, size: size.min(u32::MAX as u64) as u32, mtime, name, folded });
                });
                // The new folders in as this one counts as done.
                let wake_all = {
                    let mut q = queue.lock().unwrap_or_else(|e| e.into_inner());
                    let n = subs.len();
                    q.0.append(&mut subs);
                    q.1 = q.1 + n - 1;
                    n > 0 || q.1 == 0
                };
                if wake_all {
                    wake.notify_all();
                }
            }
            out
        };
        let hs: Vec<_> = (0..threads).map(|_| s.spawn(work)).collect();
        hs.into_iter().map(|h| h.join().unwrap_or_default()).collect()
    });
    let n: usize = outs.iter().map(Vec::len).sum();
    let mut t = Tree {
        root,
        names: String::new(),
        name_off: Vec::with_capacity(n + 1),
        folded: Vec::new(),
        fold_off: Vec::with_capacity(n + 1),
        parent: Vec::with_capacity(n),
        flags: Vec::with_capacity(n),
        size: Vec::with_capacity(n),
        mtime: Vec::with_capacity(n),
        dir_entry: vec![NONE; ids.load(Ordering::Relaxed) as usize],
    };
    for r in outs.into_iter().flatten() {
        let i = t.parent.len() as u32;
        t.name_off.push(t.names.len() as u32);
        t.names.push_str(&r.name);
        t.fold_off.push(t.folded.len() as u32);
        t.folded.extend_from_slice(r.folded.as_bytes());
        t.folded.push(b'\n');
        t.parent.push(r.parent);
        t.flags.push(if r.folder { FOLDER } else { 0 });
        t.size.push(r.size);
        t.mtime.push(r.mtime);
        if r.dir != NONE {
            t.dir_entry[r.dir as usize] = i;
        }
    }
    t.name_off.push(t.names.len() as u32);
    t.fold_off.push(t.folded.len() as u32);
    t.names.shrink_to_fit();
    t.folded.shrink_to_fit();
    t
}

/* ---------------- searching ---------------- */

/// Whether `t` starts a word at byte `at` of `s`.
fn word_start(s: &[u8], at: usize) -> bool {
    at == 0 || !s[at - 1].is_ascii_alphanumeric() && s[at - 1] < 0x80
}

fn find(s: &[u8], t: &[u8]) -> Option<usize> {
    memchr::memmem::find(s, t)
}

/// How well folded name `s` matches the query's words (`toks`, folded, the longest first): 0 not
/// at all. Each word must be in it; a word under 3 letters only at a word's start.
fn rank(s: &[u8], toks: &[&[u8]], whole: &[u8]) -> u32 {
    let mut starts = true;
    for t in toks {
        let (mut inside, mut at_start, mut from) = (false, false, 0);
        while let Some(at) = find(&s[from..], t).map(|a| a + from) {
            if word_start(s, at) {
                at_start = true;
                break;
            }
            inside = true;
            from = at + 1;
        }
        if !at_start && !(inside && t.len() >= 3) {
            return 0;
        }
        starts &= at_start;
    }
    // The stem as typed, its start, every word at a word's start, anywhere.
    let stem = s.iter().rposition(|&c| c == b'.').map_or(s, |d| &s[..d]);
    if stem == whole || s == whole {
        4
    } else if s.starts_with(whole) {
        3
    } else if starts {
        2
    } else {
        1
    }
}

/// The best `max` entries of `trees` whose name matches `q` (folded words in any order), best
/// match then latest change first. One memmem pass per folder over its folded names.
pub fn names(trees: &[Arc<Tree>], q: &str, max: usize) -> Vec<Hit> {
    let q = fold(q.trim());
    let mut toks: Vec<&[u8]> = q.split_whitespace().map(str::as_bytes).collect();
    toks.sort_by_key(|t| std::cmp::Reverse(t.len()));
    let Some(&first) = toks.first() else { return Vec::new() };
    // One letter finds half the disk: Windows' index wants more too.
    if first.len() < 2 {
        return Vec::new();
    }
    let whole = q.split_whitespace().collect::<Vec<_>>().join(" ");
    let finder = memchr::memmem::Finder::new(first);
    let mut found: Vec<(u32, u32, usize, usize)> = Vec::new(); // (rank, mtime, tree, entry)
    for (k, t) in trees.iter().enumerate() {
        let mut last = usize::MAX;
        for at in finder.find_iter(&t.folded) {
            let e = t.entry_at(at);
            if e == last {
                continue;
            }
            last = e;
            let r = rank(t.folded(e), &toks, whole.as_bytes());
            if r > 0 {
                found.push((r, t.mtime[e], k, e));
            }
        }
    }
    let by = |a: &(u32, u32, usize, usize), b: &(u32, u32, usize, usize)| b.0.cmp(&a.0).then(b.1.cmp(&a.1));
    if found.len() > max {
        found.select_nth_unstable_by(max, by);
        found.truncate(max);
    }
    found.sort_by(by);
    found.into_iter().map(|(_, _, k, e)| trees[k].hit(e)).collect()
}

/// What a content search reads: plain text by its extension (no IFilter: Office files and PDFs
/// come from Windows' index).
const TEXT: &[&str] = &[
    "txt", "md", "markdown", "log", "csv", "tsv", "json", "jsonc", "xml", "yaml", "yml", "toml", "ini", "cfg", "conf", "env", "html", "htm", "css", "scss", "less", "js", "mjs", "cjs", "ts", "tsx", "jsx", "vue", "svelte", "py", "rs", "go", "java", "kt", "kts", "c", "h", "cc",
    "cpp", "hpp", "cs", "fs", "vb", "php", "rb", "pl", "lua", "swift", "dart", "scala", "sh", "bash", "zsh", "ps1", "psm1", "bat", "cmd", "sql", "graphql", "proto", "tex", "bib", "rtf", "srt", "vtt", "nfo", "properties", "gradle", "cmake", "mk", "dockerfile", "gitignore", "slint", "rst", "adoc", "org",
];

/// The files under `trees` whose text holds `q` (any case for ASCII letters), newest changed
/// first, up to `max`. Reads every core's worth of files at once; `stop` is asked between files
/// (a newer query: it gives up), `progress` gets the hits so far every ~80 ms while it reads.
pub fn content(trees: &[Arc<Tree>], q: &str, max: usize, max_bytes: u64, stop: &(dyn Fn() -> bool + Sync), progress: &mut dyn FnMut(&[Hit])) -> Vec<Hit> {
    let q = q.trim();
    if q.len() < 2 {
        return Vec::new();
    }
    // ponytail: ASCII letters match in any case; other letters as typed (lower case) — a
    // Unicode-folding pass per file would cost more than the scan itself.
    let needle = q.to_lowercase().into_bytes();
    // Every text file small enough, newest first: what was touched lately is what's looked for.
    let mut files: Vec<(u32, usize, usize)> = Vec::new();
    for (k, t) in trees.iter().enumerate() {
        for e in 0..t.len() {
            if t.flags[e] & FOLDER != 0 || t.size[e] == 0 || t.size[e] as u64 > max_bytes {
                continue;
            }
            let f = t.folded(e);
            let ext = f.iter().rposition(|&c| c == b'.').map_or(f, |d| &f[d + 1..]);
            if TEXT.iter().any(|x| x.as_bytes() == ext) {
                files.push((t.mtime[e], k, e));
            }
        }
    }
    files.sort_unstable_by(|a, b| b.0.cmp(&a.0));
    let finder = memchr::memmem::Finder::new(&needle);
    let (next, done, hits) = (AtomicUsize::new(0), AtomicBool::new(false), Mutex::new(Vec::<Hit>::new()));
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).min(16);
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| {
                use std::io::Read;
                let mut buf = Vec::new();
                while !done.load(Ordering::Relaxed) {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(&(_, k, e)) = files.get(i) else { break };
                    if stop() {
                        done.store(true, Ordering::Relaxed);
                        break;
                    }
                    let path = trees[k].path(e);
                    buf.clear();
                    let Ok(mut f) = std::fs::File::open(&path) else { continue };
                    if f.read_to_end(&mut buf).is_err() {
                        continue;
                    }
                    // A NUL near the start: binary (or UTF-16): not text we can scan.
                    if memchr::memchr(0, &buf[..buf.len().min(4096)]).is_some() {
                        continue;
                    }
                    buf.make_ascii_lowercase();
                    if finder.find(&buf).is_some() {
                        let mut h = hits.lock().unwrap_or_else(|e| e.into_inner());
                        h.push(trees[k].hit(e));
                        if h.len() >= max {
                            done.store(true, Ordering::Relaxed);
                        }
                    }
                }
            });
        }
        // This thread reports what's found meanwhile.
        // (Every worker takes one index past the end on its way out: then all are done.)
        let (mut shown, mut told) = (0, Instant::now());
        while next.load(Ordering::Relaxed) < files.len() + threads && !done.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(10));
            if told.elapsed() >= Duration::from_millis(80) {
                told = Instant::now();
                let h = hits.lock().unwrap_or_else(|e| e.into_inner());
                if h.len() > shown {
                    shown = h.len();
                    progress(&h);
                }
            }
        }
    });
    let mut h = hits.into_inner().unwrap();
    h.sort_by(|a, b| b.mtime.cmp(&a.mtime));
    h.truncate(max);
    h
}

/* ---------------- kept fresh ---------------- */

struct State {
    opts: Opts,
    /// One per folder of `opts`, as last read (None: not read yet).
    trees: Vec<Option<Arc<Tree>>>,
    /// Bumped at each `configure`: the old watcher and readers stop.
    epoch: u64,
}

static STATE: Mutex<State> = Mutex::new(State { opts: Opts { folders: Vec::new(), exclude: Vec::new(), hidden: false }, trees: Vec::new(), epoch: 0 });
static EPOCH: AtomicU64 = AtomicU64::new(0);

/// Read the folders as `o` says (again, if it changed), and watch them. Nothing for an unchanged
/// `o`: call it at every settings change.
pub fn configure(o: Opts) {
    let epoch = {
        let mut s = STATE.lock().unwrap_or_else(|e| e.into_inner());
        if s.opts == o {
            return;
        }
        s.epoch += 1;
        EPOCH.store(s.epoch, Ordering::Release);
        // A folder still there, read with the same rules, keeps its tree.
        let same = s.opts.exclude == o.exclude && s.opts.hidden == o.hidden;
        let trees = std::mem::take(&mut s.trees);
        let old: Vec<(String, Option<Arc<Tree>>)> = s.opts.folders.iter().cloned().zip(trees).collect();
        s.trees = o.folders.iter().map(|f| old.iter().find(|(p, _)| same && p.eq_ignore_ascii_case(f)).and_then(|(_, t)| t.clone())).collect();
        s.opts = o.clone();
        s.epoch
    };
    if o.folders.is_empty() {
        return;
    }
    std::thread::Builder::new()
        .name("crawl".into())
        .spawn(move || {
            let n = o.folders.len();
            let mut dirty: Vec<bool> = STATE.lock().unwrap_or_else(|e| e.into_inner()).trees.iter().map(Option::is_none).collect();
            // Windows signals a folder's handle when a name under it changes (no polling here).
            let handles: Vec<HANDLE> = o
                .folders
                .iter()
                .filter_map(|f| unsafe { FindFirstChangeNotificationW(&HSTRING::from(f.as_str()), true, FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_DIR_NAME).ok() })
                .collect();
            let watched = handles.len() == n && n <= 64;
            // The first read goes at once; after a change, 2 s after the last one.
            let mut quiet = Instant::now().checked_sub(Duration::from_secs(2)).unwrap_or_else(Instant::now);
            while EPOCH.load(Ordering::Acquire) == epoch {
                // A changed folder is read again 2 s after its last change: a copy of thousands of
                // files is one read, not thousands.
                if dirty.iter().any(|&d| d) && quiet.elapsed() >= Duration::from_secs(2) {
                    for (i, d) in dirty.iter_mut().enumerate() {
                        if std::mem::take(d) {
                            let t = Arc::new(scan(&o.folders[i], &o));
                            let mut s = STATE.lock().unwrap_or_else(|e| e.into_inner());
                            if s.epoch != epoch {
                                break;
                            }
                            s.trees[i] = Some(t);
                        }
                    }
                }
                if !watched {
                    // ponytail: a folder that can't be watched (gone, a network share) isn't
                    // re-read until the settings change.
                    std::thread::sleep(Duration::from_millis(1000));
                    continue;
                }
                let w = unsafe { WaitForMultipleObjects(&handles, false, 1000) };
                let i = w.0.wrapping_sub(WAIT_OBJECT_0.0) as usize;
                let mut heard = w == WAIT_TIMEOUT;
                if i < n {
                    dirty[i] = true;
                    quiet = Instant::now();
                    heard = unsafe { FindNextChangeNotification(handles[i]) }.is_ok();
                }
                // A folder that went away answers every wait at once: not a busy loop.
                if !heard {
                    std::thread::sleep(Duration::from_millis(1000));
                }
            }
            for h in handles {
                unsafe { _ = FindCloseChangeNotification(h) };
            }
        })
        .ok();
}

/// The folders as last read (those read so far).
pub fn trees() -> Vec<Arc<Tree>> {
    STATE.lock().unwrap_or_else(|e| e.into_inner()).trees.iter().flatten().cloned().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder of invented files, read as the dock reads one.
    fn fixture() -> (std::path::PathBuf, Tree) {
        let d = std::env::temp_dir().join(format!("Z LAG Dock-crawl-{}", std::process::id()));
        _ = std::fs::remove_dir_all(&d);
        for (p, text) in [
            ("Informe final 2024.txt", "Ventas del trimestre: 1.234 unidades"),
            ("juegos\\MiJuego\\MiJuego.exe", "\0MZ binary"),
            ("juegos\\notas.md", "Contraseña del router en el cajón"),
            ("node_modules\\pkg\\index.js", "informe"),
            ("fotos\\vacaciones.jpg", ""),
            ("codigo\\main.rs", "fn main() { println!(\"Hola Mundo\"); }"),
        ] {
            let f = d.join(p);
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(&f, text).unwrap();
        }
        let t = scan(d.to_str().unwrap(), &Opts { folders: Vec::new(), exclude: vec!["node_modules".into(), "*.jpg".into()], hidden: false });
        (d, t)
    }

    #[test]
    fn reads_searches_and_greps() {
        let (d, t) = fixture();
        let trees = [Arc::new(t)];
        let names = |q: &str| names(&trees, q, 10).into_iter().map(|h| h.name).collect::<Vec<_>>();
        // excluded by name and by pattern
        assert!(names("index").is_empty() && names("vacaciones").is_empty());
        assert_eq!(names("informe"), ["Informe final 2024.txt"]);
        assert_eq!(names("2024 fin"), ["Informe final 2024.txt"]);
        let mut j = names("mijuego");
        j.sort();
        assert_eq!(j, ["MiJuego", "MiJuego.exe"]);
        let exe = names("mijuego.exe");
        assert_eq!(exe.first().map(String::as_str), Some("MiJuego.exe"));
        // paths are rebuilt from the folders up
        let h = &super::names(&trees, "notas", 1)[0];
        assert_eq!(h.path, d.join("juegos\\notas.md").to_str().unwrap());
        // "ma" is under 3 letters: a word's start only ("main.rs"), not inside "informe final"
        assert_eq!(names("ma"), ["main.rs"]);
        // content: any case, text files only, not excluded ones
        let grep = |q: &str| content(&trees, q, 10, 1 << 20, &|| false, &mut |_| {}).into_iter().map(|h| h.name).collect::<Vec<_>>();
        assert_eq!(grep("HOLA mundo"), ["main.rs"]);
        assert_eq!(grep("trimestre"), ["Informe final 2024.txt"]);
        assert_eq!(grep("contraseña"), ["notas.md"]);
        assert!(grep("binary").is_empty() && grep("informe").is_empty());
        // told to stop: nothing more
        assert!(content(&trees, "mundo", 10, 1 << 20, &|| true, &mut |_| {}).is_empty());
        _ = std::fs::remove_dir_all(&d);
    }

    /// A watched folder: read at once, and a file made in it afterwards found ~2 s later
    /// without asking (the only test that uses the global state).
    #[test]
    fn watched_folders_keep_up() {
        let d = std::env::temp_dir().join(format!("Z LAG Dock-watch-{}", std::process::id()));
        _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("sub")).unwrap();
        std::fs::write(d.join("sub\\antes.txt"), "").unwrap();
        configure(Opts { folders: vec![d.to_string_lossy().into_owned()], exclude: Vec::new(), hidden: false });
        let wait = |name: &str| (0..60).any(|_| { std::thread::sleep(Duration::from_millis(100)); names(&trees(), name, 5).iter().any(|h| h.name == name) });
        assert!(wait("antes.txt"), "first read");
        std::fs::write(d.join("sub\\despues.txt"), "").unwrap();
        assert!(wait("despues.txt"), "change seen");
        configure(Opts::default());
        assert!(trees().is_empty());
        _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn globs() {
        assert!(glob("*.tmp", "a.tmp") && glob("node_modules", "node_modules") && glob("a*b*c", "axxbyyc"));
        assert!(!glob("*.tmp", "a.tmpx") && !glob("a*b", "ba") && !glob("ab*ab", "ab"));
        assert!(excluded(&["c:\\users\\x\\tmp".into()], "y", "c:\\users\\x\\tmp\\y") && !excluded(&["c:\\users\\x\\tmp".into()], "tmp2", "c:\\users\\x\\tmp2"));
    }
}

/// Speed on a real folder (`ZLAGDOCK_CRAWL=C:\some\folder cargo test --release -p zlagdock-core
/// crawl::bench -- --ignored --nocapture`; the user profile by default).
#[cfg(test)]
#[test]
#[ignore]
fn bench() {
    let root = std::env::var("ZLAGDOCK_CRAWL").unwrap_or_else(|_| std::env::var("USERPROFILE").unwrap());
    let o = Opts { folders: Vec::new(), exclude: DEFAULT_EXCLUDE.iter().map(|s| s.to_string()).collect(), hidden: false };
    let t0 = Instant::now();
    let t = Arc::new(scan(&root, &o));
    println!("scan {root}: {} entries, {} KB names, {:?}", t.len(), (t.names.len() + t.folded.len()) / 1024, t0.elapsed());
    let trees = [t];
    for q in ["de", "info", "readme", "main rs", "zzzqqq"] {
        let t0 = Instant::now();
        let r = names(&trees, q, 30);
        println!("names {q:?}: {} hits {:?} first {:?}", r.len(), t0.elapsed(), r.first().map(|h| &h.path));
    }
    for q in ["fn main", "password", "zzzqqqxx"] {
        let t0 = Instant::now();
        let r = content(&trees, q, 30, 2 << 20, &|| false, &mut |_| {});
        println!("content {q:?}: {} hits {:?}", r.len(), t0.elapsed());
    }
}
