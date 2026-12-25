//! The lines Start's lists show (pins, most used, All Programs) and what its worker reads for them.
use super::*;

/// A classic list row while not searching: a program, or an All Programs folder (`key`: its
/// path of names; `folder`: whether it's expanded).
#[derive(Clone, Debug)]
pub(super) struct Line {
    pub(super) name: String,
    pub(super) key: String,
    pub(super) depth: usize,
    pub(super) folder: Option<bool>,
    /// A line under it (the last pin).
    pub(super) sep: bool,
    /// Windows 10's letter heading (not a stop).
    pub(super) head: bool,
}

pub(super) fn line(p: &Prog) -> Line {
    Line { name: p.name.clone(), key: p.key.clone(), depth: 0, folder: None, sep: false, head: false }
}

/// The home list: the pins, then the frequent programs that aren't pinned, as many as fit.
pub(super) fn home(pins: &[Prog], freq: &[Prog]) -> Vec<Line> {
    let mut v: Vec<Line> = pins.iter().map(line).collect();
    v.extend(freq.iter().filter(|f| !pins.iter().any(|p| p.key.eq_ignore_ascii_case(&f.key))).map(line));
    v.truncate(ROWS);
    let np = pins.len().min(v.len());
    if np > 0 && np < v.len() {
        v[np - 1].sep = true;
    }
    v
}

/// Windows 10's / 11's list, as theirs: the Start Menu's top level (programs and folders mixed)
/// A–Z under its letter ("#" for the rest); an expanded folder's programs under it, 1 deeper.
/// Over them, the apps added lately under `heading` (Windows 10's "Recently added").
pub(super) fn lettered(tree: &[Node], open: &HashSet<String>, recent: &[Prog], heading: &str) -> Vec<Line> {
    let mut top: Vec<(String, &Node)> = tree.iter().map(|n| (fold(n.name()), n)).collect();
    top.sort_by(|a, b| a.0.cmp(&b.0));
    let mut out: Vec<Line> = Vec::new();
    if !recent.is_empty() {
        out.push(Line { name: heading.to_string(), key: String::new(), depth: 0, folder: None, sep: false, head: true });
        out.extend(recent.iter().map(line));
    }
    let mut cur = None;
    for (folded, n) in top {
        let l = folded.chars().next().filter(char::is_ascii_alphabetic).map_or('#', |c| c.to_ascii_uppercase());
        if cur != Some(l) {
            cur = Some(l);
            out.push(Line { name: l.to_string(), key: String::new(), depth: 0, folder: None, sep: false, head: true });
        }
        flat(std::slice::from_ref(n), "", 0, open, &mut out);
    }
    out
}

/// All Programs, flattened: the expanded folders' contents under them, 1 deeper.
pub(super) fn flat(nodes: &[Node], path: &str, depth: usize, open: &HashSet<String>, out: &mut Vec<Line>) {
    for n in nodes {
        match n {
            Node::Item(p) => out.push(Line { depth, ..line(p) }),
            Node::Folder { name, kids } => {
                let key = format!("{path}\\{name}");
                let is = open.contains(&key);
                out.push(Line { name: name.clone(), key: key.clone(), depth, folder: Some(is), sep: false, head: false });
                if is {
                    flat(kids, &key, depth + 1, open, out);
                }
            }
        }
    }
}

/// The folder a file is in, to tell apart those of the same name: its last two names.
pub(super) fn folder_of(path: &str) -> String {
    let mut up: Vec<&str> = path.rsplit('\\').skip(1).take(2).filter(|s| !s.is_empty()).collect();
    up.reverse();
    up.join(" › ")
}

pub(super) struct Data {
    pub(super) pins: Vec<Prog>,
    pub(super) freq: Vec<Prog>,
    /// None: unchanged since the last open.
    pub(super) tree: Option<Vec<Node>>,
    pub(super) pic: Option<(u32, u32, Vec<u8>)>,
    pub(super) name: String,
    pub(super) sizes: BTreeMap<String, String>,
    pub(super) picks: Picks,
    pub(super) recent: Vec<Prog>,
    pub(super) files: Vec<Recent>,
}

/// The worker's last reads, for the next open: the Apps folder while `stamp`
/// (startdata::apps_stamp) holds, the most used while `used` (startdata::used_stamp) does.
pub(super) struct Cache {
    pub(super) stamp: u64,
    pub(super) used: Option<u64>,
    pub(super) all: Vec<(String, String)>,
    /// Each of `all`'s shortcut target ("" for none), for the search.
    pub(super) targets: Vec<String>,
    pub(super) freq: Vec<Prog>,
    /// How many most used programs `freq` holds (Windows 8.1's Apps view sorts by them: more).
    pub(super) n: usize,
}
pub(super) static CACHE: Mutex<Option<Cache>> = Mutex::new(None);

/// The worker's fresh list (and its search index, built there: nothing for the UI thread) and
/// classic data, picked up by `frame`.
pub(super) static LIST: Mutex<Option<(Vec<(String, String)>, Index)>> = Mutex::new(None);
pub(super) static DATA: Mutex<Option<Data>> = Mutex::new(None);
