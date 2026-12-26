//! Signing in to a provider from Z LAG Dock: with its own command-line app ([`Cli`]: installed with
//! winget if it's missing, its sign-in page opened in the browser and, when that page answers with
//! a code, the code handed back to it); or with GitHub's device
//! code (copilot.rs). The app keeps its sign-in: in its usual folder the first account's, which is
//! the terminal's too; in a folder of Z LAG Dock's any other's ([`Cli::home`]). And signing out.
//!
//! One of these per account at a time, on its own thread; it goes on if the editor that started it
//! closes (picking the browser closes the bar's). The editor asks for its [`Step`] while there's one.
use super::{Auth, copilot, folder, own};
use crate::secrets::secret_set;
use std::collections::HashMap;
use std::ffi::OsString;
use std::io::{Read, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::System::Registry::{HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
use windows::Win32::System::Threading::CREATE_NO_WINDOW;
use windows::core::{HSTRING, PCWSTR, w};

/// A provider's command-line app.
pub struct Cli {
    pub app: &'static str,
    /// Its command.
    pub exe: &'static str,
    pub(super) winget: &'static str,
    /// The arguments that sign in.
    pub(super) login: &'static [&'static str],
    /// The ones that sign out.
    pub(super) logout: &'static [&'static str],
    /// Its folder: the variable that says it, and its name in the user's when that isn't set.
    pub(super) home: (&'static str, &'static str),
    /// What it's always run with. Antigravity's says where its sign-in is: without it, it takes the
    /// one in Credential Manager, maybe another account's, and writes that over Z LAG Dock's.
    pub(super) env: &'static [(&'static str, &'static str)],
    /// The sites its sign-in page may be on: no other link it prints is opened.
    pub(super) hosts: &'static [&'static str],
    /// It opens the browser itself (else Z LAG Dock does, with the link it prints).
    pub(super) opens: bool,
    /// Its page may answer with a code to paste back.
    pub(super) paste: bool,
}

impl Cli {
    pub fn installed(&self) -> bool {
        find(self.exe).is_some()
    }

    /// The folder where account `id`'s sign-in is.
    pub(super) fn home(&self, id: &str) -> PathBuf {
        if own(id) { folder(id) } else { super::home_of(self.home.0, self.home.1) }
    }

    /// Its command `exe`, for account `id`.
    fn command(&self, exe: PathBuf, id: &str) -> Command {
        let mut c = quiet(exe);
        c.envs(self.env.iter().copied());
        if own(id) {
            let dir = folder(id);
            _ = std::fs::create_dir_all(&dir);
            c.env(self.home.0, dir);
        }
        c
    }

    /// What it prints for account `id` with `args`, when it ends well within `most`. None too if
    /// it isn't installed.
    pub(super) fn ask(&self, id: &str, args: &[&str], most: Duration) -> Option<String> {
        ask(self.command(find(self.exe)?, id).args(args), most)
    }

    /// The same with `dir` as its home: whatever it does there, the account's sign-in isn't touched.
    pub(super) fn ask_in(&self, dir: &Path, args: &[&str], most: Duration) -> Option<String> {
        ask(self.command(find(self.exe)?, "").env(self.home.0, dir).env("HOME", dir).current_dir(dir).args(args), most)
    }

    /// The same as a terminal runs it, without `env`: for the sign-in it keeps by itself.
    pub(super) fn ask_plain(&self, args: &[&str], most: Duration) -> Option<String> {
        ask(quiet(find(self.exe)?).args(args), most)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    Installing,
    Starting,
    /// Its page is in the browser. `link`: to open it (again), "" if it's unknown; `code`: what to
    /// type there; `paste`: it may give a code for [`paste`].
    Browser { link: String, code: String, paste: bool },
    /// The code was handed over.
    Checking,
    /// Signing out.
    Leaving,
    Done,
    Failed(Why),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Why {
    /// winget couldn't install it.
    Install,
    /// Nobody finished it in time.
    Late,
    /// The code pasted isn't its page's (an earlier page's, or used already).
    Code,
    /// What it said last.
    Said(String),
    /// It's still signed in, after signing out.
    Stays,
}

struct Run {
    /// Which sign-in this is: an older one's thread finds another here, and stops.
    turn: u64,
    step: Step,
    stdin: Option<ChildStdin>,
}

static RUNS: Mutex<Option<HashMap<String, Run>>> = Mutex::new(None);
static TURNS: AtomicU64 = AtomicU64::new(1);

const LOOK: Duration = Duration::from_millis(200);
const INSTALL_FOR: Duration = Duration::from_secs(600);
const SIGN_IN_FOR: Duration = Duration::from_secs(300);

/// The sign-in to `source` under way (or how it ended, until [`clear`]).
pub fn step(source: &str) -> Option<Step> {
    RUNS.lock().unwrap_or_else(|e| e.into_inner()).as_ref()?.get(source).map(|r| r.step.clone())
}

/// Forget it: cancels what's under way (its thread ends what it started).
pub fn clear(source: &str) {
    if let Some(m) = RUNS.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        m.remove(source);
    }
}

/// Start signing in to `source` (nothing, if it isn't one that can be from here).
pub fn start(source: &str) {
    match super::source(source).map(|s| &s.auth) {
        Some(Auth::Cli(cli)) => run(source, Step::Starting, move |t| with_cli(t, cli)),
        Some(Auth::GitHub) => run(source, Step::Starting, with_github),
        _ => {}
    }
}

/// Sign out of `source` (as [`start`]).
pub fn leave(source: &str) {
    let Some(src) = super::source(source) else { return };
    match src.auth {
        Auth::Cli(cli) => run(source, Step::Leaving, move |t| {
            _ = cli.ask(&t.source, cli.logout, Duration::from_secs(30));
            if own(&t.source) {
                _ = std::fs::remove_dir_all(folder(&t.source));
            } else if !cli.env.is_empty() {
                _ = cli.ask_plain(cli.logout, Duration::from_secs(30));
            }
            // What counts is that it's gone.
            Some(if (src.account)(&t.source).is_none() { Step::Done } else { Step::Failed(Why::Stays) })
        }),
        Auth::GitHub => run(source, Step::Leaving, |t| Some(secret_set(t.source.clone(), None).map_or(Step::Failed(Why::Stays), |()| Step::Done))),
        _ => {}
    }
}

fn run(source: &str, first: Step, work: impl FnOnce(&Turn) -> Option<Step> + Send + 'static) {
    let turn = Turn { source: source.into(), turn: TURNS.fetch_add(1, Ordering::Relaxed) };
    RUNS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default().insert(source.into(), Run { turn: turn.turn, step: first, stdin: None });
    std::thread::spawn(move || {
        if let Some(end) = work(&turn) {
            if end == Step::Done {
                super::forget(&turn.source);
            }
            turn.show(end);
        }
    });
}

/// The code its page gave, to the app that waits for it.
pub fn paste(source: &str, code: &str) {
    let mut runs = RUNS.lock().unwrap_or_else(|e| e.into_inner());
    let Some(r) = runs.as_mut().and_then(|m| m.get_mut(source)) else { return };
    // One line, whatever was pasted.
    let code: String = code.chars().filter(|c| !c.is_control()).collect();
    if let Some(i) = r.stdin.as_mut()
        && writeln!(i, "{}", code.trim()).and_then(|()| i.flush()).is_ok()
    {
        r.step = Step::Checking;
    }
}

/// A sign-in's own thread's hold on its [`Run`].
struct Turn {
    source: String,
    turn: u64,
}

impl Turn {
    /// Its run, unless it was cancelled (or started again).
    fn with<T>(&self, f: impl FnOnce(&mut Run) -> T) -> Option<T> {
        let mut runs = RUNS.lock().unwrap_or_else(|e| e.into_inner());
        runs.as_mut()?.get_mut(&self.source).filter(|r| r.turn == self.turn).map(f)
    }

    fn show(&self, step: Step) -> bool {
        self.with(|r| r.step = step).is_some()
    }

    fn on(&self) -> bool {
        self.with(|_| ()).is_some()
    }

    /// Wait for `child`, doing `each` meanwhile. Err: it was ended, cancelled (None) or late.
    fn wait(&self, child: &mut Child, most: Duration, mut each: impl FnMut()) -> Result<ExitStatus, Option<Step>> {
        let until = Instant::now() + most;
        loop {
            each();
            match child.try_wait() {
                Ok(Some(s)) => return Ok(s),
                Ok(None) if !self.on() => {
                    end(child);
                    return Err(None);
                }
                Ok(None) if Instant::now() < until => std::thread::sleep(LOOK),
                _ => {
                    end(child);
                    return Err(Some(Step::Failed(Why::Late)));
                }
            }
        }
    }
}

/// End it with what it started (a .cmd's node, winget's installer).
fn end(child: &mut Child) {
    _ = quiet("taskkill").args(["/T", "/F", "/PID", &child.id().to_string()]).stdout(Stdio::null()).stderr(Stdio::null()).status();
    _ = child.kill();
    _ = child.wait();
}

/// A command with no console window.
fn quiet(exe: impl AsRef<std::ffi::OsStr>) -> Command {
    let mut c = Command::new(exe);
    c.stdin(Stdio::null()).creation_flags(CREATE_NO_WINDOW.0);
    c
}

/// None: cancelled.
fn with_cli(turn: &Turn, cli: &'static Cli) -> Option<Step> {
    let exe = match find(cli.exe) {
        Some(e) => e,
        None => {
            turn.show(Step::Installing);
            // winget checks the download against its manifest's hash.
            let args = ["install", "--id", cli.winget, "--exact", "--source", "winget", "--silent", "--disable-interactivity", "--accept-package-agreements", "--accept-source-agreements"];
            let Ok(mut child) = quiet("winget").args(args).stdout(Stdio::null()).stderr(Stdio::null()).spawn() else { return Some(Step::Failed(Why::Install)) };
            if let Err(e) = turn.wait(&mut child, INSTALL_FOR, || ()) {
                return e;
            }
            // Its exit code also says "already installed": what counts is whether it's there now.
            let Some(e) = find(cli.exe) else { return Some(Step::Failed(Why::Install)) };
            turn.show(Step::Starting);
            e
        }
    };
    let mut cmd = cli.command(exe, &turn.source);
    cmd.args(cli.login).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => return Some(Step::Failed(Why::Said(e.to_string()))),
    };
    let stdin = child.stdin.take();
    turn.with(|r| r.stdin = stdin);
    let said = Arc::new(Mutex::new(Vec::new()));
    if let Some(o) = child.stdout.take() {
        listen(o, &said);
    }
    if let Some(e) = child.stderr.take() {
        listen(e, &said);
    }
    let text = || plain(&String::from_utf8_lossy(&said.lock().unwrap_or_else(|e| e.into_inner())));
    let mut shown = false;
    let ended = turn.wait(&mut child, SIGN_IN_FOR, || {
        if !shown && let Some(link) = link_in(&text(), cli.hosts) {
            shown = true;
            if !cli.opens {
                open(&link);
            }
            turn.show(Step::Browser { link, code: String::new(), paste: cli.paste });
        }
    });
    match ended {
        Ok(s) if s.success() => Some(Step::Done),
        Ok(_) => {
            std::thread::sleep(LOOK); // its last words, still on their way
            let said = last_line(&text());
            Some(Step::Failed(if said.contains("invalid_grant") { Why::Code } else { Why::Said(said) }))
        }
        Err(e) => e,
    }
}

fn with_github(turn: &Turn) -> Option<Step> {
    let mut c = match copilot::start() {
        Ok(c) => c,
        Err(_) => return Some(Step::Failed(Why::Said(String::new()))),
    };
    turn.show(Step::Browser { link: c.page.clone(), code: c.user.clone(), paste: false });
    loop {
        let next = Instant::now() + Duration::from_secs(c.every);
        while Instant::now() < next {
            if !turn.on() {
                return None;
            }
            std::thread::sleep(LOOK);
        }
        if Instant::now() > c.until {
            return Some(Step::Failed(Why::Late));
        }
        match copilot::poll(&mut c) {
            Ok(None) => {}
            Ok(Some(token)) if turn.on() => {
                return Some(match secret_set(turn.source.clone(), Some(token)) {
                    Ok(()) => Step::Done,
                    Err(e) => Step::Failed(Why::Said(e)),
                });
            }
            Ok(Some(_)) => return None,
            Err(said) => return Some(Step::Failed(Why::Said(said))),
        }
    }
}

/// Open a sign-in page in the browser (only a web page: never something else to run).
pub fn open(link: &str) {
    if link.starts_with("https://") {
        crate::shell::apps::launch(link.into());
    }
}

/// What it prints, as it comes.
fn listen(mut from: impl Read + Send + 'static, to: &Arc<Mutex<Vec<u8>>>) {
    let to = to.clone();
    std::thread::spawn(move || {
        let mut buf = [0u8; 4096];
        while let Ok(n @ 1..) = from.read(&mut buf) {
            to.lock().unwrap_or_else(|e| e.into_inner()).extend_from_slice(&buf[..n]);
        }
    });
}

/// Without a terminal's colours (`ESC [ … letter`).
fn plain(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c == '\u{1b}' {
            it.by_ref().find(|c| c.is_ascii_alphabetic());
        } else {
            out.push(c);
        }
    }
    out
}

/// The first whole link to one of `hosts` (whole: something comes after it).
fn link_in(text: &str, hosts: &[&str]) -> Option<String> {
    text.match_indices("https://").find_map(|(i, _)| {
        let link = &text[i..i + text[i..].find(|c: char| c.is_whitespace() || c.is_control())?];
        let host = link["https://".len()..].split(['/', '?', '#']).next()?;
        hosts.contains(&host).then(|| link.to_owned())
    })
}

/// Its last line that says something (not a link), cut to a line's length.
fn last_line(text: &str) -> String {
    text.lines().rev().map(str::trim).find(|l| !l.is_empty() && !l.contains("https://")).unwrap_or("").chars().take(120).collect()
}

/// Where command `name` is: in the PATH this process got, or the user's as it is now (an install
/// adds to it after Z LAG Dock started).
fn find(name: &str) -> Option<PathBuf> {
    let now = user_path().unwrap_or_default();
    let ours = std::env::var_os("PATH").unwrap_or_default();
    // Claude Code's own installer leaves it out of the PATH.
    let own = super::home().join(r".local\bin");
    let dirs = std::env::split_paths(&ours).chain(std::env::split_paths(&now)).chain([own]);
    dirs.filter(|d| d.is_absolute()).find_map(|d| ["exe", "cmd"].iter().map(|x| d.join(name).with_extension(x)).find(|p| p.is_file()))
}

/// The user's PATH in the registry (its %variables% expanded).
fn user_path() -> Option<OsString> {
    set_in(HKEY_CURRENT_USER, w!("Environment"), "Path")
}

/// Environment variable `name` as a program started now would get it (Z LAG Dock's own are from when it
/// started): the user's, else the PC's.
pub(super) fn env_var(name: &str) -> Option<OsString> {
    let of_pc = w!(r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment");
    set_in(HKEY_CURRENT_USER, w!("Environment"), name).or_else(|| set_in(HKEY_LOCAL_MACHINE, of_pc, name)).filter(|v| !v.is_empty())
}

fn set_in(root: HKEY, at: PCWSTR, name: &str) -> Option<OsString> {
    use std::os::windows::ffi::OsStringExt;
    let name = HSTRING::from(name);
    let read = |buf: Option<*mut core::ffi::c_void>, n: &mut u32| unsafe { RegGetValueW(root, at, &name, RRF_RT_REG_SZ, None, buf, Some(n)) }.ok().ok();
    let mut n = 0u32;
    read(None, &mut n)?;
    let mut buf = vec![0u16; n as usize / 2 + 1];
    n = buf.len() as u32 * 2;
    read(Some(buf.as_mut_ptr().cast()), &mut n)?;
    let end = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
    Some(OsString::from_wide(&buf[..end]))
}

/// What `cmd` prints, when it ends well within `most`.
fn ask(cmd: &mut Command, most: Duration) -> Option<String> {
    let mut child = cmd.stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let said = Arc::new(Mutex::new(Vec::new()));
    listen(child.stdout.take()?, &said);
    let until = Instant::now() + most;
    while Instant::now() < until {
        if let Some(s) = child.try_wait().ok()? {
            std::thread::sleep(LOOK); // the rest of it, still on its way
            return s.success().then(|| String::from_utf8_lossy(&said.lock().unwrap_or_else(|e| e.into_inner())).into_owned());
        }
        std::thread::sleep(LOOK);
    }
    end(&mut child);
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_its_own_whole_link() {
        let hosts = &["accounts.google.com"];
        let said = plain("See https://example.com/help\n\u{1b}[94mhttps://accounts.google.com/o/oauth2/auth?x=1\u{1b}[0m\n");
        assert_eq!(link_in(&said, hosts).as_deref(), Some("https://accounts.google.com/o/oauth2/auth?x=1"));
        // Still being printed; another site that starts the same.
        assert_eq!(link_in("https://accounts.google.com/o/oau", hosts), None);
        assert_eq!(link_in("https://accounts.google.com.evil.io/ ", hosts), None);
        assert_eq!(last_line("one\nlogin cancelled \n\nhttps://x.y/z\n"), "login cancelled");
    }

    #[test]
    fn a_sign_in_ends_when_its_forgotten() {
        let t = Turn { source: "t".into(), turn: 1 };
        RUNS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default().insert("t".into(), Run { turn: 1, step: Step::Starting, stdin: None });
        assert!(t.show(Step::Checking) && step("t") == Some(Step::Checking));
        let mut child = quiet("ping").args(["-n", "30", "127.0.0.1"]).stdout(Stdio::null()).spawn().unwrap();
        clear("t");
        assert_eq!(t.wait(&mut child, Duration::from_secs(20), || ()), Err(None));
        assert!(!t.show(Step::Done) && child.try_wait().unwrap().is_some());
    }

    /// Every run of an app carries its `env`, whatever the account: it says which sign-in it uses.
    #[test]
    fn always_the_same_sign_in() {
        for s in super::super::SOURCES {
            let Auth::Cli(cli) = s.auth else { continue };
            let c = cli.command("x".into(), s.id);
            for (k, v) in cli.env {
                assert!(c.get_envs().any(|e| e == (k.as_ref(), Some(v.as_ref()))), "{} {k}", s.id);
            }
        }
    }

    #[test]
    fn commands_are_found_and_asked() {
        assert!(env_var("Path").is_some() && env_var("NO_SUCH_VARIABLE").is_none());
        assert!(find("no-such-command").is_none() && find("where").is_some_and(|p: PathBuf| p.is_file()));
        assert!(ask(quiet("where").arg("where"), Duration::from_secs(10)).is_some_and(|s| s.contains("where.exe")));
    }
}
