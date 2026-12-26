//! Start's app search: what a typed query finds and in which order. Pure (no Win32, no I/O), built
//! once per app list and run on every keystroke (~200 apps: well under a millisecond).
//!
//! An app is found by its name and by keywords it carries: its program file's name ("code" for
//! Visual Studio Code, "cmd" for "Símbolo del sistema"), the words of its id (the package's English
//! name: "WindowsCalculator" for "Calculadora") and a few well-known aliases ("vscode", "calc").
//! Each query word has to be found, the best way it can: the whole name, its start, a word's start
//! (its words run together too: "wifi" for "Wi-Fi"), the initials ("vsc"), anywhere, the letters in
//! order with their word starts ("vscode"), or one typo away ("visaul"). Ties go to what the user
//! picked before for that query, then to the most used, then A–Z. Scoring after fzf's (bonuses
//! for word starts and runs, a small cost per gap).

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Lowercase, accents off: "Música" is found with "musica". Latin scripts (Latin-1 and Extended-A
/// letters); other characters are only lowercased.
pub fn fold(s: &str) -> String {
    // Most names are ASCII: one vectorised pass (crawl.rs folds a million of them).
    if s.is_ascii() {
        return s.to_ascii_lowercase();
    }
    s.chars().flat_map(char::to_lowercase).map(fold_char).collect()
}

fn fold_char(c: char) -> char {
    match c {
        'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' | 'ā' | 'ă' | 'ą' => 'a',
        'é' | 'è' | 'ê' | 'ë' | 'ē' | 'ė' | 'ę' | 'ě' => 'e',
        'í' | 'ì' | 'î' | 'ï' | 'ī' | 'į' | 'ı' => 'i',
        'ó' | 'ò' | 'ô' | 'ö' | 'õ' | 'ø' | 'ō' | 'ő' => 'o',
        'ú' | 'ù' | 'û' | 'ü' | 'ū' | 'ů' | 'ű' | 'ų' => 'u',
        'ý' | 'ÿ' => 'y',
        'ñ' | 'ń' | 'ň' => 'n',
        'ç' | 'ć' | 'č' => 'c',
        'ś' | 'š' | 'ş' => 's',
        'ź' | 'ż' | 'ž' => 'z',
        'ł' => 'l',
        'đ' | 'ď' => 'd',
        'ř' => 'r',
        'ť' => 't',
        'ğ' => 'g',
        c => c,
    }
}

/// Text to match: folded characters, which of them start a word (after a separator, at a
/// lower→upper change, between letters and digits), the words and the initials.
#[derive(Debug, Clone)]
struct Field {
    text: Vec<char>,
    start: Vec<bool>,
    /// Each word's first and one-past-last index in `text`.
    words: Vec<(usize, usize)>,
    initials: Vec<char>,
}

impl Field {
    fn new(s: &str) -> Field {
        let orig: Vec<char> = s.chars().collect();
        let (mut text, mut start) = (Vec::with_capacity(orig.len()), Vec::with_capacity(orig.len()));
        for (i, &c) in orig.iter().enumerate() {
            let prev = i.checked_sub(1).map(|j| orig[j]);
            let next = orig.get(i + 1).copied();
            let starts = c.is_alphanumeric()
                && match prev {
                    None => true,
                    Some(p) if !p.is_alphanumeric() => true,
                    // "visualStudio", "MSEdge" (the E: an upper one before a lower one, after an upper one)
                    Some(p) if p.is_lowercase() && c.is_uppercase() => true,
                    Some(p) if p.is_uppercase() && c.is_uppercase() && next.is_some_and(char::is_lowercase) => true,
                    // "Office16", "7zip"
                    Some(p) => p.is_alphabetic() != c.is_alphabetic(),
                };
            for (k, l) in c.to_lowercase().enumerate() {
                text.push(fold_char(l));
                start.push(starts && k == 0);
            }
        }
        let mut words = Vec::new();
        let mut i = 0;
        while i < text.len() {
            if start[i] {
                let mut e = i + 1;
                while e < text.len() && text[e].is_alphanumeric() && !start[e] {
                    e += 1;
                }
                words.push((i, e));
                i = e;
            } else {
                i += 1;
            }
        }
        let initials = words.iter().map(|&(s, _)| text[s]).collect();
        Field { text, start, words, initials }
    }
}

/// One app: its name, its keywords and its aliases.
#[derive(Debug, Clone)]
struct Entry {
    name: Field,
    keys: Vec<Field>,
    alias: Vec<Field>,
    /// The phrases a setting is also found by (`Index::with_phrases`), folded, a line each; empty
    /// for an app.
    phrases: String,
}

/// Starting fresh for a query: what the shared buffers of `fuzzy` hold.
#[derive(Default)]
struct Scratch {
    prev: Vec<i32>,
    cur: Vec<i32>,
}

const NONE: i32 = i32::MIN / 4;
/// A word's start or better (`score`); below `WEAK`, scattered letters or a typo.
pub const STRONG: i32 = 700;
const WEAK: i32 = 450;

/// A query word in an entry's phrases (folded, a line each): a whole phrase, a phrase's start or
/// a word's start in one. Nothing looser: a setting carries dozens of them, and letters scattered
/// over those find everything. All below a word's start in the name, which shows, and close to
/// each other: which of its phrases has the word says little about the setting.
fn phrase_score(t: &str, phrases: &str) -> i32 {
    if t.is_empty() || phrases.len() < t.len() {
        return 0;
    }
    let b = phrases.as_bytes();
    let mut best = 0;
    for (i, _) in phrases.match_indices(t) {
        let before = if i == 0 { b'\n' } else { b[i - 1] };
        let after = b.get(i + t.len()).copied().unwrap_or(b'\n');
        let s = match before {
            b'\n' if after == b'\n' => 730,
            b'\n' => 720,
            // After a letter or a digit (a byte of a letter beyond ASCII too): inside a word.
            c if c.is_ascii_alphanumeric() || c >= 0x80 => continue,
            _ => 710,
        };
        best = best.max(s);
        if best == 730 {
            break;
        }
    }
    best
}

/// Score of query word `t` in `f`, 0 when it isn't there.
fn score(t: &[char], f: &Field, sc: &mut Scratch) -> i32 {
    let (txt, n, m) = (&f.text, f.text.len(), t.len());
    if m == 0 || m > n + 1 {
        return 0;
    }
    if txt.as_slice() == t {
        return 1000;
    }
    if txt.starts_with(t) {
        return 900 + (60 * m / n.max(1)) as i32;
    }
    let mut best = 0;
    for (wi, &(s, e)) in f.words.iter().enumerate() {
        if txt[s..].starts_with(t) {
            let whole = e - s == m;
            best = best.max(800 - 6 * wi.min(6) as i32 + if whole { 40 } else { 0 });
        } else if glued(t, &txt[s..]) {
            best = best.max(790 - 6 * wi.min(6) as i32);
        }
    }
    if m >= 2 && f.initials.starts_with(t) {
        best = best.max(if f.initials.len() == m { 790 } else { 740 });
    }
    if best > 0 {
        return best;
    }
    // Two letters inside words find too much ("mo": most names); from three on they mean something.
    if m >= 3 && txt.windows(m).any(|w| w == t) {
        return 500;
    }
    if m >= 2 {
        let fz = fuzzy(t, f, sc);
        if fz > 0 {
            return fz;
        }
    }
    if m >= 5 && typo(t, f) {
        return 300;
    }
    0
}

/// `t` is how `txt` starts with what separates its words left out: "wifi" for "Wi-Fi", "7zip"
/// for "7-Zip", "controlpanel" for "Control Panel".
fn glued(t: &[char], txt: &[char]) -> bool {
    let mut i = 0;
    for &c in txt {
        if i == t.len() {
            break;
        }
        if c == t[i] {
            i += 1;
        } else if c.is_alphanumeric() {
            return false;
        }
    }
    i == t.len()
}

/// The letters of `t` in order in `f`, each one at a word's start or right after the one before
/// (words' starts and runs: "vscode" in "Visual Studio Code", "wpsh" in "Windows PowerShell"),
/// never a lone letter in the middle of a word, which finds anything. Of the ways to place it, the
/// one with the fewest, longest runs and the least skipped (fzf's bonuses: word start, run, a gap's
/// cost), by dynamic programming. Scaled to 100–450 so any match of the kinds above beats it.
fn fuzzy(t: &[char], f: &Field, sc: &mut Scratch) -> i32 {
    const WORD: i32 = 30;
    const RUN: i32 = 18;
    let (txt, n, m) = (&f.text, f.text.len(), t.len());
    sc.prev.clear();
    sc.prev.resize(n, NONE);
    sc.cur.clear();
    sc.cur.resize(n, NONE);
    for j in 0..n {
        if txt[j] == t[0] && f.start[j] {
            sc.prev[j] = WORD + if j == 0 { 5 } else { 0 };
        }
    }
    for i in 1..m {
        // best of prev[k] + k for k < j - 1: a jump's cost is the letters skipped, (j - 1 - k)
        let mut far = NONE;
        for j in 0..n {
            sc.cur[j] = NONE;
            if j >= 2 && sc.prev[j - 2] > NONE {
                far = far.max(sc.prev[j - 2] + (j - 2) as i32);
            }
            if txt[j] != t[i] {
                continue;
            }
            let mut v = NONE;
            if j >= 1 && sc.prev[j - 1] > NONE {
                v = sc.prev[j - 1] + RUN + if f.start[j] { WORD } else { 0 };
            }
            if f.start[j] && far > NONE {
                v = v.max(far - (j as i32 - 1) + WORD - 3);
            }
            sc.cur[j] = v;
        }
        std::mem::swap(&mut sc.prev, &mut sc.cur);
    }
    let raw = sc.prev.iter().copied().max().unwrap_or(NONE);
    if raw <= 0 {
        return 0;
    }
    let top = WORD * m as i32 + RUN * (m as i32 - 1);
    100 + 350 * raw.min(top) / top
}

/// One typo away from a word's start (two for longer words): a letter wrong, missing, extra or two
/// swapped; never the first letter.
fn typo(t: &[char], f: &Field) -> bool {
    let k = if t.len() >= 8 { 2 } else { 1 };
    f.words.iter().any(|&(s, _)| {
        let rest = &f.text[s..];
        rest[0] == t[0] && (t.len() - k..=t.len() + k).any(|l| l <= rest.len() && distance(t, &rest[..l]) <= k)
    })
}

/// Damerau–Levenshtein (optimal string alignment) distance.
fn distance(a: &[char], b: &[char]) -> usize {
    let (n, m) = (a.len(), b.len());
    let mut d = vec![vec![0usize; m + 1]; n + 1];
    for (i, row) in d.iter_mut().enumerate() {
        row[0] = i;
    }
    for j in 0..=m {
        d[0][j] = j;
    }
    for i in 1..=n {
        for j in 1..=m {
            let cost = (a[i - 1] != b[j - 1]) as usize;
            let mut v = (d[i - 1][j] + 1).min(d[i][j - 1] + 1).min(d[i - 1][j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                v = v.min(d[i - 2][j - 2] + 1);
            }
            d[i][j] = v;
        }
    }
    d[n][m]
}

/// Well-known other names, by what the app runs: a whole part of its id (`WindowsCalculator` of
/// `Microsoft.WindowsCalculator_...!App`) or its program file's name (`code` of `Code.exe`),
/// folded. What people type for them, in English and Spanish.
const ALIASES: &[(&str, &str)] = &[
    ("code", "vscode vs code"),
    ("visualstudiocode", "vscode vs code"),
    ("devenv", "vs visual studio"),
    ("immersivecontrolpanel", "settings ajustes configuracion"),
    ("windowscalculator", "calc calculator calculadora"),
    ("windowsterminal", "wt terminal console consola"),
    ("wt", "wt terminal console consola"),
    ("screensketch", "snipping tool snip screenshot captura recortes"),
    ("snippingtool", "snipping tool snip screenshot captura recortes"),
    ("msedge", "edge browser navegador"),
    ("chrome", "google chrome browser navegador"),
    ("firefox", "mozilla browser navegador"),
    ("cmd", "command prompt cmd terminal consola"),
    ("powershell", "ps pwsh terminal"),
    ("pwsh", "ps powershell terminal"),
    ("taskmgr", "task manager administrador de tareas"),
    ("controlpanel", "control panel panel de control"),
    ("windowsstore", "store tienda microsoft store"),
    ("mspaint", "paint"),
    ("notepad", "notepad bloc de notas"),
    ("windowsnotepad", "notepad bloc de notas"),
    ("explorer", "file explorer explorador de archivos files"),
    ("regedit", "registry registro"),
    ("winword", "word"),
    ("powerpnt", "powerpoint"),
    ("mstsc", "remote desktop rdp escritorio remoto"),
    ("devmgmt", "device manager administrador de dispositivos"),
    ("compmgmt", "computer management"),
    ("msconfig", "system configuration"),
    ("magnify", "magnifier lupa"),
    ("osk", "on screen keyboard teclado en pantalla"),
    ("msinfo32", "system information informacion del sistema"),
    ("windowscamera", "camera camara"),
    ("photos", "photos fotos"),
    ("zunevideo", "movies tv peliculas"),
    ("zunemusic", "music media player musica"),
];

/// Programs that run other things (a shortcut to a script, a console, a snap-in): their name says
/// nothing about the app the shortcut is.
const HOSTS: &[&str] = &["cmd", "powershell", "pwsh", "mmc", "rundll32", "wscript", "cscript", "java", "javaw", "python", "pythonw", "py", "pyw", "msiexec", "conhost", "wsl", "bash", "node", "explorer", "update", "control"];

/// Program-file folders that say nothing about the app.
const NOISE: &[&str] = &["system32", "syswow64", "application", "bin", "app", "root", "programs", "program files", "program files (x86)", "windows", "windowsapps", "x64", "x86", "current", "cmd", "scripts", "tools", "lib", "frontend"];

/// Id words that say nothing about the app.
const ID_NOISE: &[&str] = &["com", "org", "net", "exe", "app", "autogenerated"];

/// The keywords of an app, and its aliases: its id's words (a package's name, an AppUserModelID,
/// a program path's file), its program file's name and folder (`target`, the shortcut's; may be
/// empty) unless it's a host, and the aliases of those.
fn keywords(name: &str, key: &str, target: &str) -> (Vec<String>, Vec<String>) {
    fn add(out: &mut Vec<String>, name: &str, s: &str) {
        let s = s.trim();
        if !s.is_empty() && !s.eq_ignore_ascii_case(name) && !out.iter().any(|o| o.eq_ignore_ascii_case(s)) {
            out.push(s.to_string());
        }
    }
    fn file(p: &str) -> &str {
        p.rsplit(['\\', '/']).next().unwrap_or(p)
    }
    fn stem(p: &str) -> &str {
        let f = file(p);
        f.rsplit_once('.').map_or(f, |(s, _)| s)
    }
    let id = key.strip_prefix("shell:AppsFolder\\").unwrap_or(key);
    let (mut out, mut alias) = (Vec::new(), Vec::new());
    // What the aliases are looked up by.
    let mut parts: Vec<String> = Vec::new();
    if id.contains('\\') || id.contains('/') {
        // `{known folder}\cmd.exe`, a path
        add(&mut out, name, stem(id));
        parts.push(fold(stem(id)));
    } else {
        // `Family_publisher!App`, `Microsoft.VisualStudioCode`, `MSEdge`
        let family = id.split('!').next().unwrap_or(id).split('_').next().unwrap_or(id);
        let words: Vec<&str> = family
            .split('.')
            .filter(|p| !p.is_empty() && !p.starts_with('{') && !ID_NOISE.contains(&p.to_ascii_lowercase().as_str()) && !p.chars().all(|c| c.is_ascii_digit()))
            .collect();
        add(&mut out, name, &words.join(" "));
        parts.extend(words.iter().map(|w| fold(w)));
    }
    let target = target.trim();
    let program = stem(target);
    if !target.is_empty() && !target.starts_with("::") && !HOSTS.contains(&fold(program).as_str()) {
        add(&mut out, name, program);
        parts.push(fold(program));
        if let Some((d, _)) = target.rsplit_once(['\\', '/']) {
            let dir = file(d);
            if !NOISE.contains(&dir.to_lowercase().as_str()) && !dir.contains(':') {
                add(&mut out, name, dir);
            }
        }
    }
    for (w, a) in ALIASES {
        if parts.iter().any(|p| p == w) {
            add(&mut alias, name, a);
        }
    }
    (out, alias)
}

/// The apps as they are searched: built when the list changes, kept for every keystroke.
#[derive(Default)]
pub struct Index {
    entries: Vec<Entry>,
}

impl Index {
    /// `apps`: (name, key, shortcut target or ""), in the list's order (A–Z): what `search`'s
    /// indexes point into.
    pub fn new<'a>(apps: impl IntoIterator<Item = (&'a str, &'a str, &'a str)>) -> Index {
        let entries = apps
            .into_iter()
            .map(|(n, k, t)| {
                let (keys, alias) = keywords(n, k, t);
                let fields = |v: Vec<String>| -> Vec<Field> { v.iter().map(|s| Field::new(s)).collect() };
                Entry { name: Field::new(n), keys: fields(keys), alias: fields(alias), phrases: String::new() }
            })
            .collect();
        Index { entries }
    }

    /// Things that aren't apps (Windows' settings): (name, the phrases they're also found by, a
    /// line each), in their list's order. The phrases are kept as one folded text, not a `Field`
    /// each: a thousand settings carry some fifteen thousand of them.
    pub fn with_phrases<'a>(items: impl IntoIterator<Item = (&'a str, &'a str)>) -> Index {
        let entries = items
            .into_iter()
            .map(|(n, w)| {
                let name = fold(n);
                let mut phrases = String::with_capacity(w.len());
                for p in w.lines().map(|p| fold(p.trim())).filter(|p| !p.is_empty() && *p != name) {
                    if !phrases.is_empty() {
                        phrases.push('\n');
                    }
                    phrases.push_str(&p);
                }
                Entry { name: Field::new(n), keys: Vec::new(), alias: Vec::new(), phrases }
            })
            .collect();
        Index { entries }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The apps matching `q`, best first: indexes into the list given to `new`. `boost(i)` adds to a
    /// match's score (what the user picked for this query before, the most used); an empty query
    /// is every app, in order.
    pub fn search(&self, q: &str, boost: impl Fn(usize) -> i32) -> Vec<usize> {
        self.search_scored(q, boost).into_iter().map(|(i, _)| i).collect()
    }

    /// `search`, each match with how well it matches (`STRONG`: a word typed, not just letters
    /// of it), without its boost; 0 for every one when the query is empty.
    pub fn search_scored(&self, q: &str, boost: impl Fn(usize) -> i32) -> Vec<(usize, i32)> {
        let q = fold(q);
        let tokens: Vec<Token> = q.split_whitespace().map(Token::new).collect();
        if tokens.is_empty() {
            return (0..self.entries.len()).map(|i| (i, 0)).collect();
        }
        let joined = Token::new(&q.split_whitespace().collect::<String>());
        let phrase = Token::new(&q.split_whitespace().collect::<Vec<_>>().join(" "));
        let mut sc = Scratch::default();
        let mut hits: Vec<(i32, i32, usize)> = Vec::new();
        for (i, e) in self.entries.iter().enumerate() {
            let s = entry_score(e, &tokens, &joined, &phrase, &mut sc);
            if s > 0 {
                hits.push((s, s + boost(i), i));
            }
        }
        // With something that really matches (a word typed), scattered letters and typos are
        // noise: "code" doesn't want "COpias DE seguridad", "paint" doesn't want "Point".
        if hits.iter().any(|h| h.0 >= STRONG) {
            hits.retain(|h| h.0 >= WEAK);
        }
        // Best first; equal ones keep the list's order (A–Z).
        hits.sort_by(|a, b| b.1.cmp(&a.1).then(a.2.cmp(&b.2)));
        hits.into_iter().map(|(s, _, i)| (i, s)).collect()
    }
}

/// A word of the query (or its words together), folded: as characters for the names, as text
/// for the phrases.
struct Token {
    chars: Vec<char>,
    text: String,
}

impl Token {
    fn new(s: &str) -> Token {
        Token { chars: s.chars().collect(), text: s.to_string() }
    }
}

/// A query word in an app: the best of its name's score, its aliases' (as good: they're names
/// people use), its keywords' (a little less: the name it shows wins a tie) and its phrases'.
fn word_score(e: &Entry, t: &Token, sc: &mut Scratch) -> i32 {
    let name = score(&t.chars, &e.name, sc);
    let alias = e.alias.iter().map(|k| score(&t.chars, k, sc)).max().unwrap_or(0);
    let keys = e.keys.iter().map(|k| score(&t.chars, k, sc)).max().unwrap_or(0) * 9 / 10;
    name.max(alias).max(keys).max(phrase_score(&t.text, &e.phrases))
}

fn entry_score(e: &Entry, tokens: &[Token], joined: &Token, phrase: &Token, sc: &mut Scratch) -> i32 {
    // Every word found (in any order), averaged; the phrase as typed in the name counts extra.
    let mut sum = 0;
    let mut all = true;
    for t in tokens {
        let s = word_score(e, t, sc);
        if s == 0 {
            all = false;
            break;
        }
        sum += s;
    }
    let mut best = if all { sum / tokens.len() as i32 } else { 0 };
    if all && tokens.len() > 1 {
        let (name, typed) = (&e.name.text, &phrase.chars);
        if name.starts_with(typed) {
            best += 100;
        } else if name.windows(typed.len()).any(|w| w == typed.as_slice()) {
            best += 50;
        } else if phrase_score(&phrase.text, &e.phrases) > 0 {
            best += 40; // one of its phrases, as typed ("ahorro de bateria")
        }
    }
    // Typed apart what is one word ("vs code" for "VSCode", "power shell"): the words together.
    if tokens.len() > 1 {
        best = best.max(word_score(e, joined, sc));
    }
    best
}

/// What the user picked from the search for each query (folded) and how often: picking an app
/// for a query brings it first for that query, and for what's typed on the way to it.
#[derive(Default, Clone, Debug, Serialize, Deserialize)]
pub struct Picks(pub HashMap<String, HashMap<String, u32>>);

impl Picks {
    /// How many queries are kept: the least picked go first.
    const KEEP: usize = 400;

    pub fn record(&mut self, q: &str, key: &str) {
        let q = fold(q.trim());
        if q.is_empty() {
            return;
        }
        *self.0.entry(q).or_default().entry(key.to_string()).or_insert(0) += 1;
        if self.0.len() > Self::KEEP {
            let mut by: Vec<(u32, String)> = self.0.iter().map(|(q, m)| (m.values().sum(), q.clone())).collect();
            by.sort();
            for (_, q) in by.into_iter().take(self.0.len() - Self::KEEP) {
                self.0.remove(&q);
            }
        }
    }

    /// The bonus of `key` for query `q` (folded): picked for exactly this, or for a longer query
    /// that starts with it (the user is on the way to typing it).
    pub fn bonus(&self, q: &str, key: &str) -> i32 {
        self.for_query(q).get(key).copied().unwrap_or(0)
    }

    /// Every key's `bonus` for query `q` (folded), worked out once for a search: the keys picked
    /// for it. Asked key by key, each match of a search went through every query kept.
    pub fn for_query(&self, q: &str) -> HashMap<&str, i32> {
        let mut out: HashMap<&str, i32> = HashMap::new();
        if q.is_empty() {
            return out;
        }
        for (pq, m) in &self.0 {
            let exact = pq == q;
            if !exact && !pq.starts_with(q) {
                continue;
            }
            for (key, &n) in m {
                let b = if exact { (120 + 60 * n as i32).min(300) } else { (60 + 30 * n as i32).min(150) };
                let e = out.entry(key.as_str()).or_insert(0);
                *e = (*e).max(b);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Invented list in the shapes Windows gives (name, Apps-folder key, shortcut target).
    const APPS: &[(&str, &str, &str)] = &[
        ("Administrador de tareas", "shell:AppsFolder\\Microsoft.AutoGenerated.{39F3B85B-63FB-0256-8A0A-AAC177410D28}", "C:\\WINDOWS\\system32\\taskmgr.exe"),
        ("Bloc de notas", "shell:AppsFolder\\Microsoft.WindowsNotepad_8wekyb3d8bbwe!App", ""),
        ("Calculadora", "shell:AppsFolder\\Microsoft.WindowsCalculator_8wekyb3d8bbwe!App", ""),
        ("Configuración", "shell:AppsFolder\\windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel", ""),
        ("Example Code Studio", "shell:AppsFolder\\com.example.codestudio", "C:\\Users\\u\\AppData\\Local\\Programs\\example\\Example Code Studio.exe"),
        ("Microsoft Edge", "shell:AppsFolder\\MSEdge", "C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe"),
        ("Música", "shell:AppsFolder\\Microsoft.ZuneMusic_8wekyb3d8bbwe!Microsoft.ZuneMusic", ""),
        ("Símbolo del sistema", "shell:AppsFolder\\{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\\cmd.exe", "C:\\WINDOWS\\system32\\cmd.exe"),
        ("Visual Studio 2022", "shell:AppsFolder\\VisualStudio.example", "C:\\Program Files\\Microsoft Visual Studio\\2022\\Community\\Common7\\IDE\\devenv.exe"),
        ("Visual Studio Code", "shell:AppsFolder\\Microsoft.VisualStudioCode", "C:\\Users\\u\\AppData\\Local\\Programs\\Microsoft VS Code\\Code.exe"),
        ("Visual Studio Installer", "shell:AppsFolder\\Microsoft.VisualStudio.Installer", "C:\\Program Files (x86)\\Microsoft Visual Studio\\Installer\\setup.exe"),
        ("Windows PowerShell", "shell:AppsFolder\\{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\\WindowsPowerShell\\v1.0\\powershell.exe", "C:\\WINDOWS\\system32\\WindowsPowerShell\\v1.0\\powershell.exe"),
    ];

    fn idx() -> Index {
        Index::new(APPS.iter().copied())
    }

    fn top(q: &str) -> &'static str {
        let i = idx().search(q, |_| 0);
        i.first().map_or("", |&i| APPS[i].0)
    }

    #[test]
    fn finds_by_initials_letters_and_aliases() {
        for q in ["vsc", "vscode", "vs code", "code", "visual studio code", "visaul studio code"] {
            assert_eq!(top(q), "Visual Studio Code", "{q}");
        }
        assert_eq!(top("cmd"), "Símbolo del sistema");
        assert_eq!(top("calc"), "Calculadora");
        assert_eq!(top("calculator"), "Calculadora");
        assert_eq!(top("settings"), "Configuración");
        assert_eq!(top("notepad"), "Bloc de notas");
        assert_eq!(top("taskmgr"), "Administrador de tareas");
        assert_eq!(top("edge"), "Microsoft Edge");
        assert_eq!(top("musica"), "Música");
        assert_eq!(top("power shell"), "Windows PowerShell");
        assert_eq!(top("devenv"), "Visual Studio 2022");
    }

    #[test]
    fn better_kinds_of_match_first() {
        // a word's start over the middle of one
        let r = idx().search("studio", |_| 0);
        assert!(r.iter().take(4).all(|&i| APPS[i].0.contains("Studio")));
        // one letter: word starts only, nothing from the middle of a word
        let names: Vec<&str> = idx().search("e", |_| 0).into_iter().map(|i| APPS[i].0).collect();
        assert!(names.contains(&"Microsoft Edge") && names.contains(&"Example Code Studio"));
        assert!(!names.contains(&"Símbolo del sistema"), "{names:?}");
        // nothing for junk
        assert!(idx().search("zzqx", |_| 0).is_empty());
        // empty: everything, in order
        assert_eq!(idx().search("  ", |_| 0), (0..APPS.len()).collect::<Vec<_>>());
    }

    #[test]
    fn picks_win_ties_and_prefixes() {
        let mut p = Picks::default();
        p.record("vis", "B");
        assert!(p.bonus("vis", "B") > p.bonus("vi", "B"));
        assert!(p.bonus("vi", "B") > 0);
        assert_eq!(p.bonus("vis", "A"), 0);
        assert_eq!(p.bonus("visx", "B"), 0);
        // "visual studio" picked as the 2022 one: it goes first over Code for that query.
        let i = idx();
        let vs = APPS.iter().position(|a| a.0 == "Visual Studio 2022").unwrap();
        let r = i.search("visual studio", |k| if k == vs { 200 } else { 0 });
        assert_eq!(r[0], vs);
    }

    // Invented settings in the shape Windows gives: a title, the phrases it is also found by.
    const SETTINGS: &[(&str, &str)] = &[
        ("Agregar o quitar programas", "aplicaciones\nprogramas\ndesinstalar\nuninstall"),
        ("Configuración del dispositivo de teclado", "teclados\nconfiguración de escritura\nrepetición de caracteres"),
        ("Teclado", "velocidad del cursor\nkeyboard"),
        ("Ahorro de energía", "baterías\nahorro de batería\nbattery saver settings"),
        ("Configuración de pantalla", "monitor\nresolución\nbrillo"),
        ("Configuración de Wi-Fi", "red inalámbrica\nwireless"),
        ("Modo avión", "wifi\nbluetooth"),
    ];

    fn found(q: &str) -> Vec<&'static str> {
        Index::with_phrases(SETTINGS.iter().copied()).search(q, |_| 0).into_iter().map(|i| SETTINGS[i].0).collect()
    }

    #[test]
    fn settings_found_by_title_and_phrases() {
        assert_eq!(found("agregar o quitar programas")[0], "Agregar o quitar programas");
        assert_eq!(found("quitar prog")[0], "Agregar o quitar programas");
        assert_eq!(found("desinstalar"), ["Agregar o quitar programas"]);
        // The title before a phrase: the one called that, then the one that has the word, then
        // the one only found by a phrase.
        assert_eq!(found("teclado"), ["Teclado", "Configuración del dispositivo de teclado"]);
        assert_eq!(found("keyboard"), ["Teclado"]);
        assert_eq!(found("resolucion"), ["Configuración de pantalla"]);
        assert_eq!(found("ahorro de bateria"), ["Ahorro de energía"]);
        assert_eq!(found("battery saver")[0], "Ahorro de energía");
        // A word's start in a phrase, never its middle nor scattered letters of it.
        assert_eq!(phrase_score("bat", "baterias\nahorro de bateria"), 720);
        assert_eq!(phrase_score("bateria", "baterias\nahorro de bateria"), 720);
        assert_eq!(phrase_score("de", "baterias\nahorro de bateria"), 710);
        assert_eq!(phrase_score("monitor", "monitor\nbrillo"), 730);
        assert_eq!(phrase_score("terias", "baterias\nahorro de bateria"), 0);
        assert!(found("brlo").is_empty() && found("onitor").is_empty());
        // Its name, words run together, before another one's phrase.
        assert_eq!(found("wifi"), ["Configuración de Wi-Fi", "Modo avión"]);
        assert!(glued(&['7', 'z', 'i', 'p'], &['7', '-', 'z', 'i', 'p']) && !glued(&['z', 'p'], &['z', 'i', 'p']));
    }

    #[test]
    fn a_search_gets_its_picks_at_once() {
        let mut p = Picks::default();
        p.record("tec", "A");
        p.record("teclado", "B");
        p.record("teclado", "B");
        let m = p.for_query("tec");
        assert_eq!((m.get("A"), m.get("B")), (Some(&180), Some(&120)));
        assert_eq!(p.for_query("teclado").get("B"), Some(&240));
        assert!(p.for_query("x").is_empty() && p.for_query("").is_empty());
        assert_eq!(p.bonus("tec", "B"), 120);
    }

    #[test]
    fn words_split_where_people_see_them() {
        let f = Field::new("MSEdge visualStudio Office16");
        let w: Vec<String> = f.words.iter().map(|&(s, e)| f.text[s..e].iter().collect()).collect();
        assert_eq!(w, ["ms", "edge", "visual", "studio", "office", "16"]);
        assert_eq!(fold("Música Ñandú"), "musica nandu");
        assert_eq!(distance(&"visaul".chars().collect::<Vec<_>>(), &"visual".chars().collect::<Vec<_>>()), 1);
    }
}
