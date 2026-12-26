//! Making another account the one Claude Code or Codex uses on this PC ([`switch`]), so in the
//! terminal, VS Code and whatever runs them: its sign-in and the usual folder's change places.
//! Never a copy: refresh tokens rotate, and one sign-in in two folders ends with one signed out.
//! Settings, history and projects stay where they are.
//!
//! Both sides are kept first in a file of ours ([`journal`]), and the usual folder's tokens go in
//! last, in one rename that uses up a mark left beside them. So a switch that fails is put back at
//! once, and one cut short (Z LAG Dock killed) the next time anybody asks for that provider
//! ([`settle`]): with the mark still there it wasn't finished, without it it was.
//!
//! The apps' own locks are held meanwhile: one renewing its token finishes before, or finds the
//! other account's after and leaves it alone. Nothing here says a token, in errors either.
use super::{CACHE, Provider, claude, codex, login, named, own, source};
use crate::settings;
use serde::de::IgnoredAny;
use serde_json::{Deserializer, Value, json};
use std::fs::{self, File};
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Why an account couldn't be put in use. What there was stays.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stuck {
    /// Its sign-in is over (or gone): it would leave the app signed out.
    Expired,
    /// The app keeps its sign-in in Credential Manager, not in a file.
    Keyring,
    Failed,
}

/// A file with a sign-in (or part of one): the usual folder's and the account's own.
pub(super) struct Part {
    pub usual: PathBuf,
    pub own: PathBuf,
    /// Its keys that are the account's; none: all of it is.
    pub keys: &'static [&'static str],
}

pub(super) struct Places {
    /// The tokens' file first.
    pub parts: Vec<Part>,
    /// Lock files, ours or the app's.
    pub locks: Vec<PathBuf>,
    /// Claude Code's locks: folders, there while they're held; dead when this old.
    pub dirs: Vec<(PathBuf, Duration)>,
    /// The environment variables the app takes over its sign-in.
    pub env: &'static [&'static str],
}

/// What a file has of an account: the JSON of each of its [`Part::keys`], as it's written there.
type Kept = Vec<Option<String>>;

/// Provider `id` is one whose account can be switched.
pub fn switches(id: &str) -> bool {
    source(id).is_some_and(|s| [claude::SOURCE.id, codex::SOURCE.id].contains(&s.id))
}

/// Account `id` (an [`own`] one) is the one its app uses from now on; the one it used takes its
/// place. Some: an environment variable the app takes over any account. Blocks (it may renew the
/// sign-in first): on a worker thread.
pub fn switch(id: &str) -> Result<Option<&'static str>, Stuck> {
    let s = source(id).filter(|_| own(id) && switches(id)).ok_or(Stuck::Failed)?;
    // A sign-in under way would end on top of the account that came.
    let busy = |i: &str| login::step(i).is_some_and(|s| !matches!(s, login::Step::Done | login::Step::Failed(_)));
    if busy(s.id) || busy(id) || !settle(s.id) {
        return Err(Stuck::Failed);
    }
    let p = if s.id == claude::SOURCE.id { claude::ready(id)? } else { codex::ready(id)? };
    hold(&p).and_then(|_held| swap(&p.parts, &journal(s.id), id)).map_err(|_| Stuck::Failed)?;
    trade(s.id, id);
    _ = mark(&stamp());
    Ok(p.env.iter().copied().find(|v| login::env_var(v).is_some()))
}

/// Written on each switch: the other process follows it (`settings::watch`).
pub(crate) fn stamp() -> PathBuf {
    settings::dir().join("accounts.stamp")
}

/// Not empty: Windows leaves the date of an empty file written empty again as it was, and only the
/// first switch would be noticed.
fn mark(p: &Path) -> io::Result<()> {
    fs::write(p, "1")
}

/// When an account was last switched, here or in the other process (it only means something
/// compared with another).
pub fn switched() -> Option<std::time::SystemTime> {
    fs::metadata(stamp()).and_then(|m| m.modified()).ok()
}

/// What was known of accounts `a` and `b` goes with them (not why one had no numbers: that may
/// have been its place).
fn trade(a: &str, b: &str) {
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(c) = cache.as_mut() else { return };
    let was = [(b, c.remove(a)), (a, c.remove(b))];
    for (id, (at, p)) in was.into_iter().filter_map(|(id, e)| Some((id, e.filter(|e| e.1.error.is_none())?))) {
        let name = named(source(id).map_or("", |s| s.name), id);
        c.insert(id.into(), (at, Provider { source: id.into(), name, ..p }));
    }
}

/// Where both sides are kept while provider `base` switches.
fn journal(base: &str) -> PathBuf {
    settings::dir().join("accounts").join(format!("{base}.switch"))
}

/// Put right a switch of provider `base` that was cut short. False: it couldn't be yet, and its
/// accounts' files aren't to be trusted.
pub(super) fn settle(base: &str) -> bool {
    let file = journal(base);
    if !file.exists() {
        return true;
    }
    let id = super::json_file(&file).and_then(|v| Some(v["id"].as_str()?.to_owned()));
    let Some(id) = id.filter(|i| own(i) && source(i).is_some_and(|s| s.id == base)) else { return !file.exists() };
    let p = if base == claude::SOURCE.id { claude::places_of(&id) } else { codex::places_of(&id) };
    hold(&p).and_then(|_held| recover(&p.parts, &file)).is_ok()
}

fn swap(parts: &[Part], journal: &Path, id: &str) -> io::Result<()> {
    let [main, rest @ ..] = parts else { return Ok(()) };
    let usual = parts.iter().map(|p| read(&p.usual, p.keys)).collect::<io::Result<Vec<_>>>()?;
    let own = parts.iter().map(|p| read(&p.own, p.keys)).collect::<io::Result<Vec<_>>>()?;
    write(journal, &json!({ "id": id, "usual": usual, "own": own }).to_string())?;
    let done = File::create(temp(&main.usual)).and_then(|_| {
        for (p, k) in parts.iter().zip(&usual) {
            put(&p.own, p.keys, k)?;
        }
        for (p, k) in rest.iter().zip(&own[1..]) {
            put(&p.usual, p.keys, k)?;
        }
        put(&main.usual, main.keys, &own[0])
    });
    if done.is_err() {
        back(parts, &usual, &own)?; // else its journal stays, for `settle`
    }
    _ = fs::remove_file(journal);
    done
}

/// A switch cut short, put back; one that only had its journal left, over.
fn recover(parts: &[Part], journal: &Path) -> io::Result<()> {
    let text = match fs::read_to_string(journal) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()), // the other process did it
        t => t?,
    };
    if temp(&parts[0].usual).exists() {
        let v: Value = serde_json::from_str(&text).map_err(|_| broken())?;
        let side = |k: &str| serde_json::from_value::<Vec<Kept>>(v[k].clone()).ok().filter(|s| s.len() == parts.len()).ok_or_else(broken);
        back(parts, &side("usual")?, &side("own")?)?;
    }
    fs::remove_file(journal)
}

/// Each side as it was. The usual folder's tokens were still to be changed.
fn back(parts: &[Part], usual: &[Kept], own: &[Kept]) -> io::Result<()> {
    let mut done = Ok(());
    for (i, p) in parts.iter().enumerate() {
        done = done.and(put(&p.own, p.keys, &own[i]));
        // Not over what its app may have written there since.
        if i > 0 {
            done = done.and(read(&p.usual, p.keys).and_then(|now| if now == own[i] { put(&p.usual, p.keys, &usual[i]) } else { Ok(()) }));
        }
    }
    done?;
    // The mark last: until then it's still to be put back.
    for f in parts.iter().flat_map(|p| [&p.own, &p.usual]).rev() {
        _ = fs::remove_file(temp(f));
    }
    if temp(&parts[0].usual).exists() { Err(io::Error::other("the mark stays")) } else { Ok(()) }
}

// ---- The files. ----

fn broken() -> io::Error {
    io::Error::new(ErrorKind::InvalidData, "not the JSON it should be")
}

/// The file itself, when `p` is a link to it (a rename would replace the link).
fn real(p: &Path) -> PathBuf {
    fs::canonicalize(p).unwrap_or_else(|_| p.into())
}

/// Where what goes in `p` is written first.
fn temp(p: &Path) -> PathBuf {
    after(&real(p), ".Z LAG Dock")
}

/// `p` with `end` after its name.
pub(super) fn after(p: &Path, end: &str) -> PathBuf {
    let mut s = p.as_os_str().to_owned();
    s.push(end);
    s.into()
}

/// All of `p`, at once. (Failed: its temporary file stays, `back` clears it.)
fn write(p: &Path, text: &str) -> io::Result<()> {
    let new = temp(p);
    let mut f = File::create(&new)?;
    f.write_all(text.as_bytes())?;
    f.sync_all()?;
    drop(f);
    fs::rename(new, real(p))
}

fn text_of(p: &Path) -> io::Result<Option<String>> {
    match fs::read_to_string(p) {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        t => t.map(Some),
    }
}

fn read(p: &Path, keys: &[&str]) -> io::Result<Kept> {
    let text = text_of(p)?;
    if keys.is_empty() {
        return Ok(vec![text]);
    }
    let Some(t) = text else { return Ok(vec![None; keys.len()]) };
    let all = members(&t).ok_or_else(broken)?;
    Ok(keys.iter().map(|k| all.iter().rfind(|m| m.key == *k).map(|m| t[m.value..m.end].to_owned())).collect())
}

/// `kept` in `p`, the rest of it as it is now.
fn put(p: &Path, keys: &[&str], kept: &Kept) -> io::Result<()> {
    let text = if keys.is_empty() {
        match &kept[0] {
            Some(t) => t.clone(),
            None => return fs::remove_file(p).or_else(|e| if e.kind() == ErrorKind::NotFound { Ok(()) } else { Err(e) }),
        }
    } else {
        let mut t = text_of(p)?.unwrap_or_else(|| "{}".into());
        for (k, v) in keys.iter().zip(kept) {
            t = with(&t, k, v.as_deref()).ok_or_else(broken)?;
        }
        t
    };
    write(p, &text)
}

struct Member {
    key: String,
    /// Where it starts, its value does, and both end.
    at: usize,
    value: usize,
    end: usize,
}

/// The members of JSON object `t`. By their place in the text and not through a `Value`, which
/// would sort the keys and round the big numbers of a file that isn't ours.
fn members(t: &str) -> Option<Vec<Member>> {
    serde_json::from_str::<IgnoredAny>(t).ok()?;
    let skip = |i: usize| t.len() - t[i..].trim_start().len();
    let mut i = skip(0);
    if !t[i..].starts_with('{') {
        return None;
    }
    let mut out = vec![];
    loop {
        // Past the `{` or the comma (after the last one's value, `i` is at the `}`).
        i = skip(i + 1);
        if t[i..].starts_with('}') {
            return Some(out);
        }
        let mut k = Deserializer::from_str(&t[i..]).into_iter::<String>();
        let (key, at) = (k.next()?.ok()?, i);
        let value = skip(skip(i + k.byte_offset()) + 1);
        let mut v = Deserializer::from_str(&t[value..]).into_iter::<IgnoredAny>();
        v.next()?.ok()?;
        let end = value + v.byte_offset();
        out.push(Member { key, at, value, end });
        i = skip(end);
        if t[i..].starts_with('}') {
            return Some(out);
        }
    }
}

/// JSON object `t` with `value` in `key` (None: without it), and every other byte as it was.
fn with(t: &str, key: &str, value: Option<&str>) -> Option<String> {
    let all = members(t)?;
    let (cut, new) = match (all.iter().rposition(|m| m.key == key), value) {
        (Some(i), Some(v)) => (all[i].value..all[i].end, v.to_owned()),
        // With the comma before it, or the one after if it's the first.
        (Some(0), None) => (all[0].at..all.get(1).map_or(all[0].end, |n| n.at), String::new()),
        (Some(i), None) => (all[i - 1].end..all[i].end, String::new()),
        (None, Some(v)) => {
            let at = all.last().map_or(t.find('{')? + 1, |m| m.end);
            (at..at, format!("{}\n  {}: {v}", if all.is_empty() { "" } else { "," }, json!(key)))
        }
        (None, None) => return Some(t.into()),
    };
    Some(format!("{}{new}{}", &t[..cut.start], &t[cut.end..]))
}

// ---- The locks. ----

/// The most Claude Code's locks are waited for: it holds them while it renews a token. Under the
/// 10 s after which it takes the shortest-lived of them for dead: nobody takes ours meanwhile.
const WAIT: Duration = Duration::from_secs(9);

/// One of Claude Code's locks, held.
struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        _ = fs::remove_dir(&self.0);
    }
}

fn hold(p: &Places) -> io::Result<(Vec<File>, Vec<Dir>)> {
    for f in p.locks.iter().chain(p.dirs.iter().map(|d| &d.0)) {
        fs::create_dir_all(f.parent().unwrap_or(f))?;
    }
    let mut files = vec![];
    for f in &p.locks {
        let f = File::options().create(true).truncate(false).write(true).open(f)?;
        f.lock()?;
        files.push(f);
    }
    let until = Instant::now() + WAIT;
    let mut dirs = vec![];
    for (d, dead) in &p.dirs {
        while let Err(e) = fs::create_dir(d) {
            if Instant::now() > until {
                return Err(e);
            }
            if fs::metadata(d).and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|a| a > *dead)) {
                _ = fs::remove_dir(d);
            } else {
                std::thread::sleep(Duration::from_millis(100));
            }
        }
        dirs.push(Dir(d.clone()));
    }
    Ok((files, dirs))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::windows::fs::OpenOptionsExt;

    /// A folder of the test's own, gone with it.
    struct Pc(PathBuf);

    impl Drop for Pc {
        fn drop(&mut self) {
            _ = fs::remove_dir_all(&self.0);
        }
    }

    impl Pc {
        fn new(name: &str) -> Pc {
            let dir = std::env::temp_dir().join(format!("Z LAG Dock-switch-{name}-{}", std::process::id()));
            _ = fs::remove_dir_all(&dir);
            for d in ["usual", "own"] {
                fs::create_dir_all(dir.join(d)).unwrap();
            }
            Pc(dir)
        }

        /// Jane in the usual folder, John in Z LAG Dock's.
        fn claude(name: &str) -> (Pc, Places) {
            let pc = Pc::new(name);
            let p = claude::places(&pc.0.join("usual"), pc.0.join("usual.json"), &pc.0.join("own"));
            fs::write(&p.parts[0].usual, r#"{"mcpOAuth":{"z":1,"a":2},"claudeAiOauth":{"accessToken":"jane-1","expiresAt":1}}"#).unwrap();
            fs::write(&p.parts[0].own, r#"{"claudeAiOauth":{"accessToken":"john-1"}, "trustedDeviceToken": "john-pc"}"#).unwrap();
            fs::write(&p.parts[1].usual, STATE).unwrap();
            fs::write(&p.parts[1].own, r#"{"oauthAccount": {"emailAddress": "john@example.com"}, "numStartups": 1}"#).unwrap();
            (pc, p)
        }

        fn codex(name: &str) -> (Pc, Places) {
            let pc = Pc::new(name);
            let p = codex::places(&pc.0.join("usual"), &pc.0.join("own"));
            fs::write(&p.parts[0].usual, r#"{"tokens": {"access_token": "jane-1"}}"#).unwrap();
            fs::write(&p.parts[0].own, r#"{"tokens": {"access_token": "john-1"}}"#).unwrap();
            (pc, p)
        }

        fn journal(&self) -> PathBuf {
            self.0.join("x.switch")
        }

        fn swap(&self, p: &Places) -> io::Result<()> {
            swap(&p.parts, &self.journal(), "x#2")
        }

        /// Every file there is, by its name, with what it says.
        fn all(&self) -> Vec<(PathBuf, String)> {
            let mut out = vec![];
            for d in ["", "usual", "own"] {
                for f in fs::read_dir(self.0.join(d)).unwrap().flatten().filter(|f| f.path().is_file()) {
                    out.push((f.path(), fs::read_to_string(f.path()).unwrap()));
                }
            }
            out.sort();
            out
        }
    }

    /// The same files saying the same (a key taken out and put back may be at another place).
    fn same(now: &[(PathBuf, String)], was: &[(PathBuf, String)]) {
        let json = |v: &[(PathBuf, String)]| v.iter().map(|(f, t)| (f.clone(), serde_json::from_str::<Value>(t).unwrap())).collect::<Vec<_>>();
        assert_eq!(json(now), json(was));
    }

    // Keys out of order, a number no float holds: another program's file.
    const STATE: &str = "{\n  \"z\": 12345678901234567890123,\n  \"oauthAccount\": {\n    \"emailAddress\": \"jane@example.com\"\n  },\n  \"projects\": { \"b\": {}, \"a\": \"}\\\"\" }\n}\n";

    #[test]
    fn they_change_places_and_nothing_else_does() {
        let (pc, p) = Pc::claude("both");
        let was = pc.all();
        pc.swap(&p).unwrap();
        assert_eq!(fs::read_to_string(&p.parts[1].usual).unwrap(), STATE.replace("{\n    \"emailAddress\": \"jane@example.com\"\n  }", r#"{"emailAddress": "john@example.com"}"#));
        let usual = super::super::json_file(&p.parts[0].usual).unwrap();
        assert_eq!(usual, json!({"mcpOAuth": {"z": 1, "a": 2}, "claudeAiOauth": {"accessToken": "john-1"}, "trustedDeviceToken": "john-pc"}));
        assert_eq!(super::super::json_file(&p.parts[0].own).unwrap(), json!({"claudeAiOauth": {"accessToken": "jane-1", "expiresAt": 1}}));
        assert_eq!(super::super::json_file(&p.parts[1].own).unwrap(), json!({"oauthAccount": {"emailAddress": "jane@example.com"}, "numStartups": 1}));
        // And back: to the byte, with nothing left over.
        pc.swap(&p).unwrap();
        assert_eq!(fs::read_to_string(&p.parts[1].usual).unwrap(), STATE);
        same(&pc.all(), &was);
    }

    #[test]
    fn codex_moves_whole() {
        let (pc, p) = Pc::codex("codex");
        let was = pc.all();
        pc.swap(&p).unwrap();
        let now = pc.all();
        assert_eq!((&now[0].1, &now[1].1, now.len()), (&was[1].1, &was[0].1, 2));
        pc.swap(&p).unwrap();
        assert_eq!(pc.all(), was);
    }

    /// Nobody signed in to the app: it is now, and the account's place is left empty.
    #[test]
    fn an_empty_usual_folder_is_filled() {
        let (pc, p) = Pc::codex("empty-codex");
        fs::remove_file(&p.parts[0].usual).unwrap();
        pc.swap(&p).unwrap();
        assert!(!p.parts[0].own.exists() && fs::read_to_string(&p.parts[0].usual).unwrap().contains("john-1"));
        let (pc, p) = Pc::claude("empty-claude");
        for x in &p.parts {
            fs::remove_file(&x.usual).unwrap();
        }
        pc.swap(&p).unwrap();
        assert_eq!(super::super::json_file(&p.parts[1].usual).unwrap(), json!({"oauthAccount": {"emailAddress": "john@example.com"}}));
        assert_eq!(read(&p.parts[0].own, p.parts[0].keys).unwrap(), [None, None, None]);
    }

    /// Each file in turn can't be replaced (another program has it open): all as it was.
    #[test]
    fn a_failure_at_any_step_changes_nothing() {
        for (pc, p) in [Pc::claude("fail"), Pc::codex("fail-codex")] {
            let was = pc.all();
            for (f, usual) in p.parts.iter().flat_map(|x| [(&x.own, false), (&x.usual, true)]) {
                let busy = File::options().read(true).share_mode(1).open(f).unwrap(); // FILE_SHARE_READ
                assert!(pc.swap(&p).is_err(), "{f:?}");
                // At once; the account's own, when the one in the way lets it.
                assert_eq!(pc.journal().exists(), !usual, "{f:?}");
                drop(busy);
                recover(&p.parts, &pc.journal()).unwrap();
                same(&pc.all(), &was);
            }
            // One that isn't JSON is left alone.
            if p.parts.len() > 1 {
                fs::write(&p.parts[1].usual, "{\"half").unwrap();
                let was = pc.all();
                assert!(pc.swap(&p).is_err());
                assert_eq!(pc.all(), was);
            }
        }
    }

    /// Z LAG Dock killed after each of its steps.
    #[test]
    fn one_cut_short_is_put_back() {
        for steps in 0..=3 {
            let (pc, p) = Pc::claude(&format!("cut-{steps}"));
            let was = pc.all();
            let side = |f: fn(&Part) -> &PathBuf| p.parts.iter().map(|x| read(f(x), x.keys).unwrap()).collect::<Vec<_>>();
            let (usual, own) = (side(|x| &x.usual), side(|x| &x.own));
            write(&pc.journal(), &json!({"id": "x#2", "usual": usual, "own": own}).to_string()).unwrap();
            fs::write(temp(&p.parts[0].usual), "").unwrap();
            let todo = [(&p.parts[0].own, 0, &usual[0]), (&p.parts[1].own, 1, &usual[1]), (&p.parts[1].usual, 1, &own[1])];
            for (f, i, k) in &todo[..steps] {
                put(f, p.parts[*i].keys, k).unwrap();
            }
            // Claude Code renewed its token meanwhile: the new one stays.
            let text = fs::read_to_string(&p.parts[0].usual).unwrap();
            fs::write(&p.parts[0].usual, text.replace("jane-1", "jane-2")).unwrap();
            recover(&p.parts, &pc.journal()).unwrap();
            same(&pc.all(), &was.into_iter().map(|(f, t)| (f, t.replace("jane-1", "jane-2"))).collect::<Vec<_>>());
        }
        // Killed once it was done: it stays done.
        let (pc, p) = Pc::claude("cut-done");
        pc.swap(&p).unwrap();
        let done = pc.all();
        fs::write(pc.journal(), "{}").unwrap();
        recover(&p.parts, &pc.journal()).unwrap();
        assert_eq!(pc.all(), done);
    }

    #[test]
    fn keys_by_their_place() {
        let set = |t: &str, k: &str, v: Option<&str>| with(t, k, v).unwrap();
        assert_eq!(set(r#"{ "a": 1 , "b" : [2, "}"], "c": null }"#, "b", Some("3")), r#"{ "a": 1 , "b" : 3, "c": null }"#);
        assert_eq!(set(r#"{"a": 1, "b": 2}"#, "a", None), r#"{"b": 2}"#);
        assert_eq!(set(r#"{"a": 1, "b": 2}"#, "b", None), r#"{"a": 1}"#);
        assert_eq!(set(r#"{"a": 1}"#, "a", None), "{}");
        assert_eq!(set("{}", "a", Some("1")), "{\n  \"a\": 1}");
        // Only at the top, whatever its value has inside.
        assert_eq!(set(r#"{"x": {"a": 1}}"#, "a", None), r#"{"x": {"a": 1}}"#);
        assert!(members("[1]").is_none() && members("{\"a\": 1").is_none() && members("").is_none());
    }

    #[test]
    fn claude_codes_locks_are_waited_for() {
        let (pc, p) = Pc::claude("locks");
        let lock = pc.0.join("usual").join(".oauth_refresh.lock");
        fs::create_dir(&lock).unwrap();
        let free = std::thread::spawn({
            let lock = lock.clone();
            move || {
                std::thread::sleep(Duration::from_millis(300));
                fs::remove_dir(lock).unwrap();
            }
        });
        let t = Instant::now();
        let held = hold(&p).unwrap();
        assert!(t.elapsed() >= Duration::from_millis(250) && p.dirs.iter().all(|d| d.0.is_dir()));
        free.join().unwrap();
        drop(held);
        assert!(p.dirs.iter().all(|d| !d.0.exists()));
        // One whose program died with it.
        fs::create_dir(&lock).unwrap();
        let dead = Places { dirs: vec![(lock.clone(), Duration::ZERO)], ..p };
        std::thread::sleep(Duration::from_millis(20));
        drop(hold(&dead).unwrap());
        assert!(!lock.exists());
    }

    #[test]
    fn every_switch_is_noticed() {
        let pc = Pc::new("mark");
        let at = || {
            std::thread::sleep(Duration::from_millis(50));
            mark(&pc.journal()).unwrap();
            fs::metadata(pc.journal()).unwrap().modified().unwrap()
        };
        let (a, b, c) = (at(), at(), at());
        assert!(a < b && b < c);
    }

    #[test]
    fn only_claude_code_and_codex() {
        let on: Vec<&str> = super::super::SOURCES.iter().map(|s| s.id).filter(|s| switches(s)).collect();
        assert_eq!(on, ["claude_cli", "codex_local"]);
        assert!(switches("claude_cli#2") && !switches("antigravity#2") && !switches("gone"));
        // The first is the one in use already; the others have nothing to switch.
        assert_eq!((switch("claude_cli"), switch("antigravity#2")), (Err(Stuck::Failed), Err(Stuck::Failed)));
    }

    #[test]
    fn what_was_known_goes_with_each() {
        let known = |id: &str, who: &str, error| Provider { source: id.into(), name: id.into(), account: Some(who.into()), meters: vec![], error };
        let put = |p: Provider| _ = CACHE.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default().insert(p.source.clone(), (Instant::now(), p));
        let get = |id: &str| CACHE.lock().unwrap_or_else(|e| e.into_inner()).as_ref().unwrap().get(id).map(|e| (e.1.source.clone(), e.1.name.clone(), e.1.account.clone().unwrap()));
        put(known("codex_local", "jane@example.com", None));
        put(known("codex_local#2", "john@example.com", None));
        trade("codex_local", "codex_local#2");
        assert_eq!(get("codex_local"), Some(("codex_local".into(), "Codex".into(), "john@example.com".into())));
        assert_eq!(get("codex_local#2"), Some(("codex_local#2".into(), "Codex 2".into(), "jane@example.com".into())));
        // Why one had none isn't: here it may be renewed.
        put(known("codex_local", "john@example.com", Some(super::super::Fail::Expired)));
        trade("codex_local", "codex_local#2");
        assert!(get("codex_local#2").is_none() && get("codex_local").is_some());
    }
}
