//! The command widget (options/command.json): the output of a command or script of the user's on
//! the bar, as Waybar's custom modules or SwiftBar do. Its view is ui/widgets/command.slint.
//!
//! - The card: its icon (optional) and the first non-empty line of what the command writes to
//!   stdout, trimmed and cut to `maxChars`. Nothing written: the icon alone (the panel and "Run
//!   now" stay in reach), or without the icon no room at all. A failure
//!   (exit code other than 0, past the timeout, couldn't start) adds a red mark and keeps the last
//!   good text. A click runs it again (or opens a program or link, or nothing).
//! - stdout may be one JSON object instead (Waybar's format, the small part of it):
//!   `{"text": "main ✓ 3", "tooltip": "3 commits ahead", "color": "#3fb950"}`: `text` on the card,
//!   `tooltip` in the panel (else `text`), `color` (#rrggbb) for the card's text. Anything else in
//!   it is ignored; stdout that isn't such an object is plain text.
//! - The panel: the last lines of the output (stderr when it failed), when it last ran and how it
//!   ended, and "Run now"; each part can be hidden (`hover`).
//!
//! Running: on one worker thread per widget, made on the first run (`worker`), one run at a time
//! (`busy`): never two of the same widget at once. No console window (`CREATE_NO_WINDOW`); the
//! process goes into a job object, so the timeout (or the widget going away) ends it with everything
//! it started; once it exits, whatever it left running ends too (it would hold the output's pipes
//! open), and the job is killed when closed, so Z LAG Dock exiting or crashing mid-run ends it as well.
//! The result comes back through an `Inbox`. Timed by `next_wake`: at start, then every
//! `interval` seconds after the last run ended (0: only at start, on a click and "Run now"), only
//! while a dock is seen; a command being typed in the editor runs once it settles (`SETTLE`).
//!
//! Safety: settings can come from elsewhere (a template, a backup, an imported setup). A command
//! only runs once it was confirmed on this PC: `trust` in its options is a signature of its shell
//! and command with a secret kept in Windows' Credential Manager ([`secret`]), which never goes into
//! settings.json, state.json or a backup. Typing the command in the editor confirms it (the
//! editor signs it, popups/quick/command.rs); one that arrives from a file shows "Not allowed yet"
//! until "Allow" (its panel or its editor).
use super::cols::wide;
use super::schema::Schema;
use super::{Inbox, PopView, WIn, Widget, data, text_w};
use crate::lang::{is_es, tr};
use crate::platform::Button;
use crate::ui::WData;
use zlagdock_core::secrets::{secret_get, secret_set};
use zlagdock_core::settings::{Settings, WidgetInstance};
use serde_json::Value;
use std::io::Read;
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::process::{Command as Proc, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, LazyLock, Mutex, OnceLock};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Globalization::{MULTI_BYTE_TO_WIDE_CHAR_FLAGS, MultiByteToWideChar};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_BASIC_LIMIT_INFORMATION, JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation, SetInformationJobObject, TerminateJobObject,
};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Threading::{CREATE_NO_WINDOW, WaitForSingleObject};
use windows::core::PCWSTR;

/// This type's options (Settings' editors check against the same file).
static OPTS: LazyLock<Schema> = LazyLock::new(|| Schema::parse(include_str!("options/command.json")));

/// This type's icon (SVG path commands, 24×24): its menu, Settings' gallery, the editors and its
/// card.
pub const ICON: &str = "M3.5 5h17v14h-17z M7 9.5l3 2.5-3 2.5 M12.5 15h4.5";

/// This type's options.json (the quick editor checks its edits against it).
pub(crate) fn schema() -> &'static Schema {
    &OPTS
}

/// The editor's "Refresh" items, seconds (0: only at start and on demand). ui/quick/command.slint
/// lists them too (`intervals`, and its items' labels): keep both in step (a test checks).
pub(crate) const INTERVALS: [u32; 8] = [0, 5, 10, 30, 60, 300, 900, 3600];
/// The editor's "Time limit" items, seconds; ui/quick/command.slint's `timeouts` and labels too.
pub(crate) const TIMEOUTS: [u32; 5] = [5, 10, 30, 60, 300];

/// A command that changed (typed in the editor) runs this long after the last change.
const SETTLE: Duration = Duration::from_millis(1500);
/// What's kept of stdout and of stderr, bytes (the rest is read and dropped: the pipe never fills).
const CAP: usize = 64 * 1024;
/// The panel's output: its last lines, each cut to this many characters.
const LINES: usize = 12;
const LINE_CHARS: usize = 300;
/// The panel (logical px): output in Consolas 11 px (its advance, 0.55 em), in a box padded `BOX_PAD`.
const MONO_W: f32 = 6.05;
const MONO_H: f32 = 15.0;
const BOX_PAD: f32 = 6.0;
const MSG_PX: f32 = 12.0;
const MSG_H: f32 = 16.0;
const BTN_H: f32 = 30.0;
const GAP: f32 = 10.0;
const POP_MIN: f32 = 240.0;
const POP_MAX: f32 = 360.0;
/// The width of a panel that only says something (no command, not allowed yet).
const NOTE_W: f32 = 280.0;
/// The command shown when it waits for "Allow": at most this many lines.
const ALLOW_LINES: usize = 6;
/// The secret's name in Credential Manager (zlagdock_core::secrets: "Z LAG Dock:command-trust").
const KEY: &str = "command-trust";

pub fn new(_inst: &WidgetInstance) -> Option<Box<dyn Widget>> {
    Some(Box::new(CommandW::blank()))
}

/// Settings' preview: an invented output ("main ✓ 3", a repository's branch and the commits ahead),
/// whatever command is saved, its panel's lines in the UI's language ([`demo_out`], set by
/// `configure`). Nothing runs, no thread starts and the Credential Manager isn't read.
pub fn demo(_inst: &WidgetInstance) -> Box<dyn Widget> {
    let mut w = CommandW::blank();
    w.demo = true;
    w.trusted = true;
    w.end = Some(End::Ok);
    w.at = Some("12:40".into());
    Box::new(w)
}

/// The preview's output, in Spanish or not.
fn demo_out(es: bool) -> Out {
    let t = tr(es);
    Out { text: "main ✓ 3".into(), lines: vec![t("Branch main, 3 commits ahead of origin", "Rama main, 3 commits por delante de origin").into(), t("Nothing to commit", "Nada para hacer commit").into()], color: None }
}

/// How the command is run (`shell`).
#[derive(Clone, Copy, PartialEq, Debug)]
enum Shell {
    /// cmd.exe /C.
    Cmd,
    PowerShell,
    /// The program itself (the default: see `parse`): the first word (or the "quoted" path) with
    /// the rest as its arguments.
    Direct,
}

/// What a click on the card does (`click`).
#[derive(Clone, Copy, PartialEq, Debug)]
enum Click {
    Run,
    Nothing,
    /// Open `open` (a program, a file, a link or an ms-settings: page).
    Open,
}

/// Options (options/command.json): the card's at the top level, the panel's in `hover`.
#[derive(Clone, PartialEq, Debug)]
struct Opts {
    /// As saved (what `trust` signs); run trimmed.
    command: String,
    shell: Shell,
    /// `shell` as saved ("cmd", "powershell", "direct"): what `trust` signs.
    shell_key: String,
    trust: String,
    /// Seconds; 0: only at start and on demand.
    interval: u32,
    timeout: u32,
    icon: bool,
    max_chars: usize,
    click: Click,
    open: String,
    output: bool,
    status: bool,
    run: bool,
}

fn parse(v: &Value) -> Opts {
    let o = OPTS.read(v);
    let h = o.obj("hover");
    Opts {
        command: o.str("command").to_owned(),
        // The program directly by default: no hidden cmd.exe every few seconds, a pattern
        // antivirus heuristics dislike.
        shell: match o.str("shell") {
            "cmd" => Shell::Cmd,
            "powershell" => Shell::PowerShell,
            _ => Shell::Direct,
        },
        shell_key: o.str("shell").to_owned(),
        trust: o.str("trust").to_owned(),
        interval: o.num64("interval") as u32,
        timeout: o.num64("timeout").max(1.0) as u32,
        icon: o.flag("icon"),
        max_chars: o.num64("maxChars").max(1.0) as usize,
        click: match o.pick("click") {
            1 => Click::Nothing,
            2 => Click::Open,
            _ => Click::Run,
        },
        open: o.str("open").trim().to_owned(),
        output: h.flag("output"),
        status: h.flag("status"),
        run: h.flag("run"),
    }
}

// ---- Confirmation on this PC ----

/// Command `command` run by `shell` (options.json's value) may run here: `trust` is its signature
/// with this PC's secret, or there's nothing to run. Never creates the secret.
pub(crate) fn trusted(shell: &str, command: &str, trust: &str) -> bool {
    command.trim().is_empty() || secret(false).is_some_and(|k| trust == sign(k, shell, command))
}

/// The `trust` that confirms `command` run by `shell` on this PC (the secret made the first time).
/// None: Credential Manager can't keep the secret.
pub(crate) fn confirm(shell: &str, command: &str) -> Option<String> {
    secret(true).map(|k| sign(k, shell, command))
}

/// This PC's secret for the signatures, from Credential Manager ("Z LAG Dock:command-trust"); `make`:
/// create it when there's none. Kept once read (it never changes).
fn secret(make: bool) -> Option<(u64, u64)> {
    static CACHE: OnceLock<(u64, u64)> = OnceLock::new();
    if let Some(k) = CACHE.get() {
        return Some(*k);
    }
    let read = || secret_get(KEY).as_deref().and_then(unhex);
    let k = match read() {
        Some(k) => k,
        None if make => {
            let (a, b) = fresh();
            if let Err(e) = secret_set(KEY.into(), Some(format!("{a:016x}{b:016x}"))) {
                eprintln!("command widget: can't keep its secret: {e}");
                return None;
            }
            // Read back: another process (Settings, the bar) may have made one at the same moment.
            read()?
        }
        None => return None,
    };
    Some(*CACHE.get_or_init(|| k))
}

/// 32 hex digits → the two keys.
fn unhex(s: &str) -> Option<(u64, u64)> {
    let s = s.trim();
    if s.len() != 32 || !s.is_ascii() {
        return None;
    }
    Some((u64::from_str_radix(&s[..16], 16).ok()?, u64::from_str_radix(&s[16..], 16).ok()?))
}

/// 128 random bits: std's `RandomState` keys come from the OS's secure generator.
fn fresh() -> (u64, u64) {
    use std::hash::{BuildHasher, Hasher};
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let one = |salt: u64| {
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u64(salt);
        h.write_u128(t);
        h.write_u32(std::process::id());
        h.finish()
    };
    (one(1), one(2))
}

/// The signature: SipHash-2-4 keyed with the secret over the shell and the command (each with its
/// length first, so no two pairs read the same), 16 hex digits.
fn sign(k: (u64, u64), shell: &str, command: &str) -> String {
    let mut b = Vec::with_capacity(32 + shell.len() + command.len());
    for part in [b"Z LAG Dock-command".as_slice(), shell.as_bytes(), command.as_bytes()] {
        b.extend_from_slice(&(part.len() as u64).to_le_bytes());
        b.extend_from_slice(part);
    }
    format!("{:016x}", sip(k, &b))
}

/// SipHash-2-4 with key `k` (std's `SipHasher`: deprecated only in favour of `DefaultHasher`,
/// whose algorithm may change; this one is fixed, so a signature stays valid across versions).
#[allow(deprecated)]
fn sip(k: (u64, u64), b: &[u8]) -> u64 {
    use std::hash::Hasher;
    let mut h = std::hash::SipHasher::new_with_keys(k.0, k.1);
    h.write(b);
    h.finish()
}

// ---- Running ----

struct Job {
    seq: u64,
    shell: Shell,
    command: String,
    timeout: Duration,
}

/// How a run ended.
#[derive(Clone, PartialEq, Debug)]
enum End {
    Ok,
    /// Its exit code, not 0.
    Code(i32),
    /// Past the time limit: ended, with what it started.
    Timeout,
    /// It couldn't start (the OS's message).
    Fail(String),
}

/// A finished run: stdout, stderr (decoded), how it ended.
struct Ran {
    seq: u64,
    out: String,
    err: String,
    end: End,
}

/// The run in progress, shared with the widget so it can end it: its job object (raw handle), and
/// the newest `seq` given up on (runs up to it are ended).
#[derive(Default)]
struct Live {
    job: Mutex<Option<isize>>,
    gone: AtomicU64,
}

impl Live {
    /// End the run in progress if its `seq` is `upto` or older (and any such run about to start).
    fn cancel(&self, upto: u64) {
        self.gone.fetch_max(upto, Ordering::SeqCst);
        // Under the lock: the worker can't close the handle meanwhile.
        let job = self.job.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(h) = *job {
            unsafe { _ = TerminateJobObject(HANDLE(h as *mut _), 1) };
        }
    }
}

/// Ends when the widget (its Sender) is dropped.
fn worker(rx: Receiver<Job>, inbox: Inbox<Ran>, live: Arc<Live>) {
    let (comspec, ps) = programs();
    while let Ok(job) = rx.recv() {
        let (out, err, end) = run(&job, &live, &comspec, &ps);
        inbox.put(Ran { seq: job.seq, out, err, end });
    }
}

/// cmd.exe (%ComSpec%) and Windows PowerShell, by their full paths (not looked up in PATH).
fn programs() -> (String, String) {
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    let comspec = std::env::var("ComSpec").ok().filter(|c| !c.trim().is_empty()).unwrap_or_else(|| format!(r"{root}\System32\cmd.exe"));
    (comspec, format!(r"{root}\System32\WindowsPowerShell\v1.0\powershell.exe"))
}

/// The program and its argument line (passed as is, `raw_arg`) that run `cmd` with `shell`. None:
/// nothing to run.
fn line(shell: Shell, cmd: &str, comspec: &str, ps: &str) -> Option<(String, String)> {
    let cmd = cmd.trim();
    if cmd.is_empty() {
        return None;
    }
    Some(match shell {
        // /D: without cmd's AutoRun commands. /S /C "…": cmd drops the outer quotes and runs the
        // rest exactly as typed, its own quotes included.
        Shell::Cmd => (comspec.to_owned(), format!("/D /S /C \"{cmd}\"")),
        // One argument as Windows splits a command line: PowerShell gets the command as typed.
        Shell::PowerShell => (ps.to_owned(), format!("-NoProfile -NonInteractive -Command {}", quote(cmd))),
        Shell::Direct => {
            let (prog, rest) = split_program(cmd);
            if prog.is_empty() {
                return None;
            }
            (prog.to_owned(), rest.to_owned())
        }
    })
}

/// The program (its first word, or a "quoted path") and the rest of the line.
fn split_program(cmd: &str) -> (&str, &str) {
    if let Some(r) = cmd.strip_prefix('"') {
        return match r.find('"') {
            Some(i) => (&r[..i], r[i + 1..].trim_start()),
            None => (r, ""),
        };
    }
    match cmd.find(char::is_whitespace) {
        Some(i) => (&cmd[..i], cmd[i..].trim_start()),
        None => (cmd, ""),
    }
}

/// `s` as one argument of a Windows command line (CommandLineToArgvW's rules): in quotes, a quote
/// escaped, the backslashes before a quote (or the closing one) doubled.
fn quote(s: &str) -> String {
    let mut q = String::with_capacity(s.len() + 2);
    q.push('"');
    let mut slashes = 0usize;
    for c in s.chars() {
        if c == '\\' {
            slashes += 1;
            continue;
        }
        let n = if c == '"' { slashes * 2 + 1 } else { slashes };
        q.extend(std::iter::repeat_n('\\', n));
        q.push(c);
        slashes = 0;
    }
    q.extend(std::iter::repeat_n('\\', slashes * 2));
    q.push('"');
    q
}

/// One run: (stdout, stderr, how it ended). In the user's folder, no console, stdin empty.
fn run(job: &Job, live: &Live, comspec: &str, ps: &str) -> (String, String, End) {
    let Some((prog, args)) = line(job.shell, &job.command, comspec, ps) else { return (String::new(), String::new(), End::Fail("empty command".into())) };
    let mut c = Proc::new(&prog);
    if !args.is_empty() {
        c.raw_arg(&args);
    }
    c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).creation_flags(CREATE_NO_WINDOW.0);
    if let Some(home) = std::env::var_os("USERPROFILE") {
        c.current_dir(home);
    }
    let mut child = match c.spawn() {
        Ok(ch) => ch,
        Err(e) => return (String::new(), String::new(), End::Fail(e.to_string())),
    };
    let ph = HANDLE(child.as_raw_handle());
    // Its job: ending it ends what the command started too (a shell's children). Killed when its
    // last handle closes: Z LAG Dock exiting (or crashing) mid-run doesn't leave the command running.
    let job_h = unsafe { CreateJobObjectW(None, PCWSTR::null()) }.ok();
    if let Some(j) = job_h {
        let lim = JOBOBJECT_EXTENDED_LIMIT_INFORMATION {
            BasicLimitInformation: JOBOBJECT_BASIC_LIMIT_INFORMATION { LimitFlags: JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, ..Default::default() },
            ..Default::default()
        };
        let size = std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32;
        unsafe { _ = SetInformationJobObject(j, JobObjectExtendedLimitInformation, std::ptr::from_ref(&lim).cast(), size) };
    }
    let jh = job_h.filter(|&j| unsafe { AssignProcessToJobObject(j, ph) }.is_ok());
    if let Some(j) = jh {
        *live.job.lock().unwrap_or_else(|e| e.into_inner()) = Some(j.0 as isize);
    }
    let out = Reader::start(child.stdout.take());
    let err = Reader::start(child.stderr.take());
    // Given up on before its job was known (`Live::cancel`): ended at once.
    let gone = job.seq <= live.gone.load(Ordering::SeqCst);
    let ms = u32::try_from(job.timeout.as_millis()).unwrap_or(u32::MAX - 1);
    let exited = !gone && unsafe { WaitForSingleObject(ph, ms) } == WAIT_OBJECT_0;
    // Ended (or over): its job too, with whatever it left running, which would otherwise hold the
    // output's pipes open (and their reader threads alive).
    match jh {
        Some(j) => unsafe {
            _ = TerminateJobObject(j, 1);
        },
        None if !exited => {
            _ = child.kill();
        }
        None => {}
    }
    let code = child.wait().ok().and_then(|s| s.code());
    *live.job.lock().unwrap_or_else(|e| e.into_inner()) = None;
    if let Some(j) = job_h {
        unsafe { _ = CloseHandle(j) };
    }
    let (o, e) = (decode(&out.finish()), decode(&err.finish()));
    let end = match (exited, code) {
        (false, _) => End::Timeout,
        (true, Some(0)) => End::Ok,
        (true, c) => End::Code(c.unwrap_or(-1)),
    };
    (o, e, end)
}

/// A pipe read to its end on its own thread (a full pipe would block the command), up to `CAP`.
struct Reader {
    buf: Arc<Mutex<Vec<u8>>>,
    done: Receiver<()>,
}

impl Reader {
    fn start<R: Read + Send + 'static>(pipe: Option<R>) -> Reader {
        let buf = Arc::new(Mutex::new(Vec::new()));
        let (tx, done) = channel();
        if let Some(mut p) = pipe {
            let b = buf.clone();
            std::thread::spawn(move || {
                let mut chunk = [0u8; 4096];
                while let Ok(n @ 1..) = p.read(&mut chunk) {
                    let mut b = b.lock().unwrap_or_else(|e| e.into_inner());
                    let room = CAP.saturating_sub(b.len());
                    b.extend_from_slice(&chunk[..n.min(room)]);
                }
                _ = tx.send(());
            });
        }
        Reader { buf, done }
    }

    /// What it read. A program the command left running in the background may hold the pipe open:
    /// it isn't waited for past a moment.
    fn finish(self) -> Vec<u8> {
        _ = self.done.recv_timeout(Duration::from_millis(300));
        std::mem::take(&mut *self.buf.lock().unwrap_or_else(|e| e.into_inner()))
    }
}

/// Output as text: UTF-8 (a BOM dropped), else the console's code page (cmd's and Windows
/// PowerShell's own output when nothing asks for UTF-8).
fn decode(b: &[u8]) -> String {
    const BOM: &[u8] = &[0xEF, 0xBB, 0xBF];
    let b = b.strip_prefix(BOM).unwrap_or(b);
    if let Ok(s) = std::str::from_utf8(b) {
        return s.to_owned();
    }
    oem(b).unwrap_or_else(|| String::from_utf8_lossy(b).into_owned())
}

fn oem(b: &[u8]) -> Option<String> {
    const CP_OEMCP: u32 = 1;
    let none = MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0);
    let n = unsafe { MultiByteToWideChar(CP_OEMCP, none, b, None) };
    if n <= 0 {
        return None;
    }
    let mut w = vec![0u16; n as usize];
    let n = unsafe { MultiByteToWideChar(CP_OEMCP, none, b, Some(w.as_mut_slice())) };
    (n > 0).then(|| String::from_utf16_lossy(&w[..n as usize]))
}

// ---- Output ----

/// What a successful run shows: the card's text (its first line, not cut yet), the panel's lines,
/// the text's colour (0xRRGGBB).
#[derive(Clone, PartialEq, Debug, Default)]
struct Out {
    text: String,
    lines: Vec<String>,
    color: Option<u32>,
}

/// stdout as shown: a JSON object with a `text` (see the module's comment), else plain text.
fn parse_out(stdout: &str) -> Out {
    let clean = strip_ansi(stdout);
    let t = clean.trim();
    if t.starts_with('{')
        && let Ok(Value::Object(m)) = serde_json::from_str::<Value>(t)
        && let Some(text) = m.get("text").and_then(Value::as_str)
    {
        let tip = m.get("tooltip").and_then(Value::as_str).filter(|s| !s.trim().is_empty()).unwrap_or(text);
        let color = m.get("color").and_then(Value::as_str).and_then(|c| super::util::hex_rgb(c.trim()));
        return Out { text: first_line(text), lines: lines(tip), color };
    }
    Out { text: first_line(t), lines: lines(&clean), color: None }
}

/// Terminal colour codes (ESC [ … letter) and other escapes out.
fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if c != '\x1b' {
            out.push(c);
            continue;
        }
        if it.peek() == Some(&'[') {
            it.next();
            for c in it.by_ref() {
                if ('@'..='~').contains(&c) {
                    break;
                }
            }
        } else {
            it.next();
        }
    }
    out
}

/// A line as drawn: tabs as spaces, no control characters, no trailing spaces.
fn clean_line(l: &str) -> String {
    let mut s = String::with_capacity(l.len());
    for c in l.chars() {
        match c {
            '\t' => s.push_str("    "),
            c if c.is_control() => {}
            c => s.push(c),
        }
    }
    s.trim_end().to_owned()
}

/// The first line with something in it, trimmed.
fn first_line(s: &str) -> String {
    s.lines().map(|l| clean_line(l).trim().to_owned()).find(|l| !l.is_empty()).unwrap_or_default()
}

/// The panel's lines: the last `LINES` (no empty ones at either end), each at most `LINE_CHARS`.
fn lines(s: &str) -> Vec<String> {
    let mut v: Vec<String> = s.lines().map(|l| cut(&clean_line(l), LINE_CHARS)).collect();
    while v.last().is_some_and(String::is_empty) {
        v.pop();
    }
    let start = v.iter().position(|l| !l.is_empty()).unwrap_or(v.len());
    let start = start.max(v.len().saturating_sub(LINES));
    v.split_off(start)
}

/// `s` at most `max` characters, the last one "…" when cut.
fn cut(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_owned();
    }
    let head: String = s.chars().take(max.saturating_sub(1)).collect();
    format!("{}…", head.trim_end())
}

/// `text` in lines of at most `per` characters (its own lines kept), at most `max` of them: the
/// last one ends in "…" when more would follow.
fn chunks(text: &str, per: usize, max: usize) -> Vec<String> {
    let per = per.max(1);
    let mut v: Vec<String> = Vec::new();
    for l in text.lines().map(clean_line) {
        let cs: Vec<char> = l.chars().collect();
        if cs.is_empty() {
            v.push(String::new());
        }
        for c in cs.chunks(per) {
            v.push(c.iter().collect());
        }
    }
    while v.last().is_some_and(String::is_empty) {
        v.pop();
    }
    if v.len() > max {
        v.truncate(max);
        if let Some(l) = v.last_mut() {
            *l = format!("{}…", l.chars().take(per.saturating_sub(1)).collect::<String>());
        }
    }
    v
}

/// The editor's item for `v` among `presets` (the nearest).
pub(crate) fn preset(v: f64, presets: &[u32]) -> usize {
    presets.iter().enumerate().min_by(|a, b| (f64::from(*a.1) - v).abs().total_cmp(&(f64::from(*b.1) - v).abs())).map_or(0, |(i, _)| i)
}

/// "10 s", "5 min".
fn secs(n: u32) -> String {
    if n >= 60 && n % 60 == 0 { format!("{} min", n / 60) } else { format!("{n} s") }
}

/// The card's x positions from its parts' widths (0: not there): the text's x, the mark's x and
/// the width it needs. 6 px padding, the icon, 6 px, the text, 4 px, the mark, 6 px.
fn card_layout(icon: f32, text: f32, mark: f32) -> (f32, f32, f32) {
    let mut x = 6.0;
    let mut end = 6.0;
    if icon > 0.0 {
        end = x + icon;
        x = end + 6.0;
    }
    let tx = x;
    if text > 0.0 {
        end = x + text;
        x = end + 4.0;
    }
    let mx = x;
    if mark > 0.0 {
        end = x + mark;
    }
    (tx, mx, end + 6.0)
}

/// Lines `text` takes in a box `w` wide at `px` (broken between words, as Slint's word-wrap; a
/// little narrower, so it never takes more than counted).
fn wrapped(text: &str, px: f32, w: f32) -> usize {
    let mut n = 1;
    let mut cur = String::new();
    for word in text.split_whitespace() {
        let next = if cur.is_empty() { word.to_owned() } else { format!("{cur} {word}") };
        if cur.is_empty() || text_w(&next, px, 400) <= w - 4.0 {
            cur = next;
        } else {
            n += 1;
            cur = word.to_owned();
        }
    }
    n
}

fn button_w(label: &str) -> f32 {
    (text_w(label, MSG_PX, 400) + 32.0).max(96.0)
}

// ---- The widget ----

struct CommandW {
    o: Opts,
    id: String,
    lang: String,
    es: bool,
    /// The bar's widget size (`scale`) and the card's text size.
    k: f32,
    fs: f32,
    configured: bool,
    /// Its command may run here ([`trusted`]).
    trusted: bool,
    seen: bool,
    /// Settings' preview ([`demo`]): never runs.
    demo: bool,
    /// Bumped when the command (or its confirmation) changes: older results are dropped.
    seq: u64,
    /// The `seq` of the run with the worker.
    busy: Option<u64>,
    /// The next run (None: none planned).
    due: Option<Instant>,
    /// When the last run ended.
    ran: Option<Instant>,
    /// The last successful run's output (kept through failures, runs in progress and a command
    /// being edited: the bar doesn't jump), and the `seq` it came from.
    good: Option<Out>,
    good_seq: u64,
    /// How the last run ended, the panel's lines from it, its local time.
    end: Option<End>,
    lines: Vec<String>,
    at: Option<String>,
    tx: Option<Sender<Job>>,
    inbox: Inbox<Ran>,
    live: Arc<Live>,
    view: WData,
}

impl CommandW {
    fn blank() -> CommandW {
        CommandW {
            o: parse(&Value::Null),
            id: String::new(),
            lang: String::new(),
            es: false,
            k: 24.0,
            fs: 12.0,
            configured: false,
            trusted: false,
            seen: false,
            demo: false,
            seq: 1,
            busy: None,
            due: None,
            ran: None,
            good: None,
            good_seq: 0,
            end: None,
            lines: Vec::new(),
            at: None,
            tx: None,
            inbox: Inbox::new(),
            live: Arc::new(Live::default()),
            view: data(0.0, &[], &[]),
        }
    }

    fn empty(&self) -> bool {
        !self.demo && self.o.command.trim().is_empty()
    }

    /// Hand a run to the worker (made the first time). False: not now (one is running, nothing to
    /// run, not allowed, the preview).
    fn start(&mut self) -> bool {
        if self.demo || self.busy.is_some() || !self.trusted || self.empty() {
            return false;
        }
        if self.tx.is_none() {
            let (tx, rx) = channel();
            let (ib, live) = (self.inbox.clone(), self.live.clone());
            std::thread::spawn(move || worker(rx, ib, live));
            self.tx = Some(tx);
        }
        let job = Job { seq: self.seq, shell: self.o.shell, command: self.o.command.trim().to_owned(), timeout: Duration::from_secs(self.o.timeout.into()) };
        if self.tx.as_ref().is_some_and(|tx| tx.send(job).is_ok()) {
            self.busy = Some(self.seq);
            self.due = None;
            true
        } else {
            self.tx = None; // its thread is gone: a new one next time
            false
        }
    }

    /// A run of the current command ended.
    fn finish(&mut self, r: Ran) {
        let now = unsafe { GetLocalTime() };
        self.at = Some(super::clock::stamp(&self.lang, &now));
        let out = parse_out(&r.out);
        self.lines = match &r.end {
            End::Ok => out.lines.clone(),
            End::Fail(e) => vec![e.clone()],
            // Its errors, else what it wrote.
            _ => {
                let e = lines(&strip_ansi(&r.err));
                if e.is_empty() { out.lines.clone() } else { e }
            }
        };
        if r.end == End::Ok {
            (self.good, self.good_seq) = (Some(out), self.seq);
        } else if self.good_seq != self.seq {
            self.good = None; // another command's: its failure shows as such
        }
        self.end = Some(r.end);
        self.ran = Some(Instant::now());
        self.due = (self.o.interval > 0).then(|| Instant::now() + Duration::from_secs(self.o.interval.into()));
        self.build();
    }

    /// Settings' "Allow" from the panel: the shown command confirmed in settings.json (configure
    /// then runs it).
    fn allow(&self) {
        if self.demo {
            return;
        }
        let (shell, command) = (self.o.shell_key.clone(), self.o.command.clone());
        let Some(tag) = confirm(&shell, &command) else { return };
        let id = self.id.clone();
        let r = zlagdock_core::settings::update(|s| {
            let Some(w) = s.widgets.iter_mut().find(|w| w.id == id) else { return };
            // Only what the panel showed: a command edited since isn't confirmed by this click.
            let now = OPTS.read(&w.opts);
            if now.str("shell") != shell || now.str("command") != command {
                return;
            }
            match w.opts.as_object_mut() {
                Some(m) => {
                    m.insert("trust".into(), Value::from(tag));
                }
                None => w.opts = serde_json::json!({ "trust": tag }),
            }
        });
        if let Err(e) = r {
            eprintln!("settings.json: {e}");
        }
    }

    /// The card: (text, placeholder (dim), failure mark, colour).
    fn card(&self) -> (String, bool, bool, Option<u32>) {
        let t = tr(self.es);
        if self.empty() {
            return (t("No command", "Sin comando").to_owned(), true, false, None);
        }
        if !self.trusted {
            return (t("Not allowed yet", "Sin confirmar").to_owned(), true, true, None);
        }
        let failed = self.end.as_ref().is_some_and(|e| *e != End::Ok);
        match &self.good {
            Some(o) => (cut(&o.text, self.o.max_chars), false, failed, o.color),
            None if failed => (t("Error", "Error").to_owned(), false, true, None),
            // Its first run is on its way.
            None => ("…".to_owned(), true, false, None),
        }
    }

    fn build(&mut self) {
        let (text, dim, mark, color) = self.card();
        let sz = if self.o.icon { super::glyph_px(self.k) } else { 0.0 };
        let tw = if text.is_empty() { 0.0 } else { text_w(&text, self.fs, 600) };
        let mk = if mark { (self.fs * 0.85).round() } else { 0.0 };
        let (tx, mx, w) = card_layout(sz, tw, mk);
        // Nothing written (and nothing wrong): the icon alone, else no card.
        let w = if text.is_empty() && !mark && sz <= 0.0 { 0.0 } else { w };
        let c = color.unwrap_or(0);
        let rgb = [((c >> 16) & 0xff) as f32, ((c >> 8) & 0xff) as f32, (c & 0xff) as f32];
        let n = [sz, tx, self.fs, tw, f32::from(u8::from(dim)), f32::from(u8::from(color.is_some())), rgb[0], rgb[1], rgb[2], mk, mx];
        self.view = data(w, &[text.as_str()], &n);
    }

    /// The panel's status line.
    fn status(&self) -> String {
        let t = tr(self.es);
        if self.busy.is_some() {
            return t("Running…", "Ejecutando…").into();
        }
        let (Some(end), Some(at)) = (&self.end, &self.at) else { return t("Not run yet", "Aún no se ha ejecutado").into() };
        let how = match end {
            End::Ok => t("no errors", "sin errores").to_owned(),
            End::Code(c) => t("ended with code {c}", "terminó con el código {c}").replace("{c}", &c.to_string()),
            End::Timeout => t("stopped: it took longer than {s}", "se detuvo: tardó más de {s}").replace("{s}", &secs(self.o.timeout)),
            End::Fail(_) => t("couldn't start", "no se pudo iniciar").to_owned(),
        };
        t("Last run: {t}, {how}", "Última ejecución: {t}, {how}").replace("{t}", at).replace("{how}", &how)
    }

    /// A panel that only says `msg`.
    fn note_pop(msg: &str) -> PopView {
        let mh = wrapped(msg, MSG_PX, NOTE_W) as f32 * MSG_H;
        let n = [1.0, mh, -1.0, 0.0, -1.0, 0.0, -1.0, 0.0, 0.0];
        PopView { d: data(NOTE_W, &[msg, "", ""], &n), w: NOTE_W, h: mh }
    }

    /// Its command came from a file: what it is, and "Allow".
    fn allow_pop(&self) -> PopView {
        let t = tr(self.es);
        let msg = t(
            "This command wasn't written on this PC (it came with a template, a backup or imported settings), so it won't run until you allow it. Check it first:",
            "Este comando no se escribió en este equipo (llegó con una plantilla, una copia de seguridad o una configuración importada), así que no se ejecutará hasta que lo permitas. Revísalo antes:",
        );
        let w = NOTE_W;
        let mh = wrapped(msg, MSG_PX, w) as f32 * MSG_H;
        let per = ((w - 2.0 * BOX_PAD) / MONO_W).floor() as usize;
        let cmd = chunks(self.o.command.trim(), per, ALLOW_LINES);
        let ly = mh + GAP;
        let by = ly + cmd.len() as f32 * MONO_H + 2.0 * BOX_PAD + GAP;
        let btn = t("Allow", "Permitir");
        let mut s: Vec<&str> = vec![msg, "", btn];
        s.extend(cmd.iter().map(String::as_str));
        let n = [2.0, mh, ly, cmd.len() as f32, -1.0, 0.0, by, 1.0, button_w(btn)];
        PopView { d: data(w, &s, &n), w, h: by + BTN_H }
    }
}

impl Widget for CommandW {
    fn configure(&mut self, inst: &WidgetInstance, s: &Settings) {
        let o = parse(&inst.opts);
        self.id = inst.id.clone();
        self.es = is_es(&s.lang);
        self.lang = s.lang.clone();
        self.k = super::scale(s);
        self.fs = super::text_px(self.k);
        let first = !self.configured;
        self.configured = true;
        let trusted = self.demo || trusted(&o.shell_key, &o.command, &o.trust);
        let typed = (o.shell, o.command.trim()) != (self.o.shell, self.o.command.trim());
        let other_interval = o.interval != self.o.interval;
        let flipped = trusted != self.trusted;
        self.o = o;
        self.trusted = trusted;
        if self.demo {
            let out = demo_out(self.es);
            self.lines = out.lines.clone();
            self.good = Some(out);
            self.build();
            return;
        }
        if first || typed || flipped {
            if !first {
                // What ran (or runs) was another command: dropped, and ended if still running. Its
                // text stays on the bar until the new one's comes.
                self.live.cancel(self.seq);
                self.seq += 1;
                (self.end, self.at, self.ran) = (None, None, None);
                self.lines.clear();
            }
            // At start at once; a command being typed once it settles; one just allowed at once.
            let wait = if typed && !first { SETTLE } else { Duration::ZERO };
            self.due = (self.trusted && !self.empty()).then(|| Instant::now() + wait);
        } else if other_interval && self.busy.is_none() && self.end.is_some() {
            self.due = (self.o.interval > 0).then(|| self.ran.unwrap_or_else(Instant::now) + Duration::from_secs(self.o.interval.into()));
        }
        self.build();
    }

    fn view(&self) -> WData {
        self.view.clone()
    }

    fn seen(&mut self, on: bool) {
        // Hidden docks: nothing new starts (a run in progress ends on its own); seen again, what came
        // due meanwhile runs.
        self.seen = on;
    }

    fn next_wake(&self) -> Option<Instant> {
        let run = if self.seen && self.busy.is_none() && self.trusted && !self.demo { self.due } else { None };
        [self.inbox.due(), run].into_iter().flatten().min()
    }

    fn on_wake(&mut self) -> bool {
        let mut changed = false;
        if let Some(r) = self.inbox.take() {
            if self.busy == Some(r.seq) {
                self.busy = None;
            }
            if r.seq == self.seq {
                self.finish(r);
            }
            changed = true; // the panel's "Running…" goes
        }
        if self.seen && self.busy.is_none() && self.due.is_some_and(|d| d <= Instant::now()) {
            if self.start() {
                changed = true;
            } else {
                self.due = None; // nothing to run: never due again until something changes
            }
        }
        changed
    }

    fn input(&mut self, ev: WIn) -> bool {
        if let WIn::Up(Button::Left, ..) = ev {
            match self.o.click {
                Click::Run => return self.start(),
                Click::Open if !self.o.open.is_empty() => zlagdock_core::shell::apps::launch(self.o.open.clone()),
                _ => {}
            }
        }
        false
    }

    fn pop(&self, _room: &super::Room) -> Option<PopView> {
        let o = &self.o;
        if !o.output && !o.status && !o.run {
            return None;
        }
        let t = tr(self.es);
        if self.empty() {
            return Some(Self::note_pop(t("No command yet: write one in the widget's settings.", "Aún no hay ningún comando: escríbelo en la configuración del widget.")));
        }
        if !self.trusted {
            return Some(self.allow_pop());
        }
        let running = self.busy.is_some();
        let lines: &[String] = if o.output { &self.lines } else { &[] };
        let status = if o.status { self.status() } else { String::new() };
        let btn = t("Run now", "Ejecutar ahora");
        let mono = lines.iter().map(|l| l.chars().count()).max().unwrap_or(0) as f32 * MONO_W + 2.0 * BOX_PAD;
        let sw = if o.status { text_w(&status, MSG_PX, 400) } else { 0.0 };
        let w = wide(mono.max(sw).clamp(POP_MIN, POP_MAX));
        let mut y = 0.0;
        let mut sec = |on: bool, h: f32| -> f32 {
            if !on {
                return -1.0;
            }
            let at = y;
            y += h + GAP;
            at
        };
        let ly = sec(!lines.is_empty(), lines.len() as f32 * MONO_H + 2.0 * BOX_PAD);
        let sy = sec(o.status, MSG_H);
        let by = sec(o.run, BTN_H);
        let h = y - GAP;
        if h <= 0.0 {
            return None;
        }
        let failed = !running && self.end.as_ref().is_some_and(|e| *e != End::Ok);
        let mut s: Vec<&str> = vec!["", status.as_str(), btn];
        s.extend(lines.iter().map(String::as_str));
        let n = [0.0, 0.0, ly, lines.len() as f32, sy, f32::from(u8::from(failed)), by, f32::from(u8::from(!running)), button_w(btn)];
        Some(PopView { d: data(w, &s, &n), w, h })
    }

    fn pop_action(&mut self, id: &str, _v: f32) -> bool {
        match id {
            "run" => self.start(),
            "allow" => {
                self.allow();
                false
            }
            _ => false,
        }
    }
}

impl Drop for CommandW {
    /// Its run ends with it; its worker ends when `tx` goes.
    fn drop(&mut self) {
        self.live.cancel(u64::MAX);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn schema_defaults() {
        let o = parse(&Value::Null);
        assert_eq!((o.command.as_str(), o.shell, o.interval, o.timeout, o.max_chars, o.click), ("", Shell::Direct, 30, 10, 40, Click::Run));
        assert!(o.icon && o.output && o.status && o.run && o.trust.is_empty() && o.open.is_empty());
        let o = parse(&json!({ "shell": "direct", "click": "custom", "open": " https://example.com ", "interval": -3, "maxChars": 1000 }));
        assert_eq!((o.shell, o.click, o.open.as_str(), o.interval, o.max_chars), (Shell::Direct, Click::Open, "https://example.com", 0, 120));
    }

    #[test]
    fn output() {
        // Plain text: the first line with something in it; the panel's lines without the blank ends.
        let o = parse_out("\r\n  main ✓ 3  \r\nsecond\tline\r\n\r\n");
        assert_eq!(o.text, "main ✓ 3");
        assert_eq!(o.lines, ["  main ✓ 3", "second    line"]);
        assert_eq!(o.color, None);
        // JSON: text, tooltip for the panel, colour.
        let o = parse_out(r##"{"text": "CPU 12%", "tooltip": "core 1: 10%\ncore 2: 14%", "color": "#3FB950", "class": "x"}"##);
        assert_eq!((o.text.as_str(), o.color), ("CPU 12%", Some(0x3fb950)));
        assert_eq!(o.lines, ["core 1: 10%", "core 2: 14%"]);
        // Without a tooltip the panel shows the text; a bad colour is none.
        let o = parse_out(r#"{"text": "up", "color": "green"}"#);
        assert_eq!((o.lines.clone(), o.color), (vec!["up".to_owned()], None));
        // Not an object with a text: plain text.
        assert_eq!(parse_out(r#"{"value": 3}"#).text, r#"{"value": 3}"#);
        assert_eq!(parse_out("{ not json").text, "{ not json");
        // Terminal colours out; nothing written: nothing.
        assert_eq!(parse_out("\x1b[32mok\x1b[0m done").text, "ok done");
        assert_eq!(parse_out("  \r\n \n"), Out::default());
        // Only the last lines.
        let many: String = (1..=20).map(|i| format!("line {i}\n")).collect();
        let l = parse_out(&many).lines;
        assert_eq!((l.len(), l[0].as_str(), l[LINES - 1].as_str()), (LINES, "line 9", "line 20"));
        // Cut with "…".
        assert_eq!(cut("abcdef", 6), "abcdef");
        assert_eq!(cut("abcdefg", 6), "abcde…");
        assert_eq!(cut("ab  cdefg", 4), "ab…");
        assert_eq!(cut("ñandú", 3), "ña…");
    }

    #[test]
    fn command_lines() {
        let (cs, ps) = ("C:\\W\\cmd.exe", "C:\\W\\powershell.exe");
        assert_eq!(line(Shell::Cmd, "  echo \"a b\" & ver ", cs, ps), Some((cs.into(), "/D /S /C \"echo \"a b\" & ver\"".into())));
        assert_eq!(line(Shell::PowerShell, r#"Write-Output "a b""#, cs, ps), Some((ps.into(), r#"-NoProfile -NonInteractive -Command "Write-Output \"a b\"""#.into())));
        assert_eq!(line(Shell::Direct, r#""C:\Program Files\Tool\tool.exe" --x "y z""#, cs, ps), Some((r"C:\Program Files\Tool\tool.exe".into(), r#"--x "y z""#.into())));
        assert_eq!(line(Shell::Direct, "git  status --short", cs, ps), Some(("git".into(), "status --short".into())));
        assert_eq!(line(Shell::Direct, "whoami", cs, ps), Some(("whoami".into(), String::new())));
        assert_eq!(line(Shell::Cmd, "   ", cs, ps), None);
        assert_eq!(line(Shell::Direct, "\"\" x", cs, ps), None);
        // CommandLineToArgvW's rules.
        assert_eq!(quote("plain"), "\"plain\"");
        assert_eq!(quote(r"C:\dir\"), r#""C:\dir\\""#);
        assert_eq!(quote(r#"a\"b"#), r#""a\\\"b""#);
        assert_eq!(quote(r"a\\b"), r#""a\\b""#);
    }

    #[test]
    fn presets_and_layout() {
        assert_eq!((preset(0.0, &INTERVALS), preset(30.0, &INTERVALS), preset(45.0, &INTERVALS), preset(99999.0, &INTERVALS)), (0, 3, 3, 7));
        assert_eq!((preset(10.0, &TIMEOUTS), preset(1.0, &TIMEOUTS)), (1, 0));
        assert_eq!((secs(10), secs(60), secs(300), secs(90)), ("10 s".into(), "1 min".into(), "5 min".into(), "90 s".into()));
        // Icon 12, text 40, mark 10: 6 + 12 + 6 + 40 + 4 + 10 + 6.
        assert_eq!(card_layout(12.0, 40.0, 10.0), (24.0, 68.0, 84.0));
        assert_eq!(card_layout(0.0, 40.0, 0.0), (6.0, 50.0, 52.0));
        assert_eq!(card_layout(12.0, 0.0, 10.0), (24.0, 24.0, 40.0));
        // The command waiting for "Allow", in lines of 5.
        assert_eq!(chunks("abcdefghijkl", 5, 6), ["abcde", "fghij", "kl"]);
        assert_eq!(chunks("abcdefghijkl\nxy", 5, 2), ["abcde", "fghi…"]);
    }

    #[test]
    fn presets_match_the_editor() {
        // The editor's lists (ui/quick/command.slint) hold the same seconds, in the same order.
        let ui = include_str!("../../ui/quick/command.slint");
        let list = |v: &[u32]| v.iter().map(u32::to_string).collect::<Vec<_>>().join(", ");
        assert!(ui.contains(&format!("intervals: [{}];", list(&INTERVALS))));
        assert!(ui.contains(&format!("timeouts: [{}];", list(&TIMEOUTS))));
    }

    #[test]
    fn icon_alone_without_output() {
        let mut w = CommandW::blank();
        (w.trusted, w.end, w.good) = (true, Some(End::Ok), Some(Out::default()));
        w.o.command = "whoami".into();
        w.build();
        // The icon (14 px at the least) with its padding: the panel stays in reach.
        assert_eq!(w.view.w, 26.0);
        w.o.icon = false;
        w.build();
        assert_eq!(w.view.w, 0.0);
    }

    #[test]
    fn signatures() {
        // SipHash-2-4's reference vectors (key 00..0f): the empty message and 00..0e.
        let k = (0x0706050403020100, 0x0f0e0d0c0b0a0908);
        assert_eq!(sip(k, &[]).to_le_bytes(), [0x31, 0x0e, 0x0e, 0xdd, 0x47, 0xdb, 0x6f, 0x72]);
        let m: Vec<u8> = (0..15).collect();
        assert_eq!(sip(k, &m), 0xa129ca6149be45e5);
        // Another shell, command or secret: another signature; the pair can't be shifted.
        let a = sign(k, "cmd", "echo hi");
        assert_eq!(a.len(), 16);
        assert_ne!(a, sign(k, "powershell", "echo hi"));
        assert_ne!(a, sign(k, "cmd", "echo hi "));
        assert_ne!(a, sign((1, 2), "cmd", "echo hi"));
        assert_ne!(sign(k, "cmd", "x"), sign(k, "cmdx", ""));
        assert_eq!(unhex("000000000000000100000000000000ff"), Some((1, 255)));
        assert_eq!((unhex("123"), unhex("zz000000000000000000000000000000")), (None, None));
        // Two secrets made in a row differ.
        assert_ne!(fresh(), fresh());
    }
}
