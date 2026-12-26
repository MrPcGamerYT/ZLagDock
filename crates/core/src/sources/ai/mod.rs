//! AI usage for the dock widget: what's left of a plan, or an API's spend or balance. A file per
//! provider, each with its `Source` (name, logo, colour, how it signs in) and how it's asked; this
//! one has the list ([`SOURCES`]), what they share and the cache. Signing in with a provider's own
//! command-line app, installing it if it's missing, is login.rs.
//!
//! A new provider: its file (`SOURCE` and `fetch`), `mod` it here and add it to `SOURCES`. The
//! dock and Settings read everything else from there.
//!
//! Accounts: a provider can be listed again for another one, as `<id>#2`, `<id>#3`... ([`source`]
//! finds it all the same). The first uses the sign-in its app keeps on this PC; the others ([`own`])
//! have a folder of their own that only Z LAG Dock uses, or a key of their own. switch.rs makes another
//! one the first.
//!
//! Rules: a sign-in another app keeps is only read, never refreshed (refresh tokens rotate: doing
//! it behind its back would sign it out; [`renew`] is for [`own`] ones); no browser cookies; a pasted key lives in Windows'
//! Credential Manager.
use crate::secrets::{cred_read, secret_get};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub mod login;
pub mod switch;

mod amp;
mod anthropic;
mod antigravity;
mod atlascloud;
mod chutes;
mod claude;
mod cline;
mod codex;
mod commandcode;
mod copilot;
mod cursor;
mod deepgram;
mod deepinfra;
mod deepseek;
mod devpass;
mod elevenlabs;
mod factory;
mod fal;
mod gemini;
mod grok;
mod huggingface;
mod jetbrains;
mod kilo;
mod kimi;
mod kiro;
mod linkup;
mod minimax;
mod moonshot;
mod neuralwatt;
mod openai;
mod opencode;
mod openrouter;
mod poe;
mod synthetic;
mod tavily;
mod venice;
mod vercel;
mod warp;
mod windsurf;
mod zai;
mod zed;
mod zenmux;

/// Every provider, in the order Settings offers them: plans and apps, then APIs, the best known
/// first. An `id` is stored in the user's settings: never rename one without a migration.
pub static SOURCES: &[&Source] = &[
    &claude::SOURCE,
    &claude::LOCAL,
    &codex::SOURCE,
    &cursor::SOURCE,
    &copilot::SOURCE,
    &antigravity::SOURCE,
    &gemini::SOURCE,
    &grok::SOURCE,
    &windsurf::SOURCE,
    &zed::SOURCE,
    &jetbrains::SOURCE,
    &kiro::SOURCE,
    &opencode::SOURCE,
    &zai::SOURCE,
    &zai::CHINA,
    &kimi::SOURCE,
    &minimax::SOURCE,
    &minimax::CHINA,
    &amp::SOURCE,
    &factory::SOURCE,
    &kilo::SOURCE,
    &cline::SOURCE,
    &warp::SOURCE,
    &synthetic::SOURCE,
    &chutes::SOURCE,
    &commandcode::SOURCE,
    &devpass::SOURCE,
    &zenmux::SOURCE,
    &neuralwatt::SOURCE,
    &anthropic::SOURCE,
    &openai::SOURCE,
    &openrouter::SOURCE,
    &deepseek::SOURCE,
    &moonshot::SOURCE,
    &moonshot::CHINA,
    &huggingface::SOURCE,
    &vercel::SOURCE,
    &elevenlabs::SOURCE,
    &deepgram::SOURCE,
    &fal::SOURCE,
    &deepinfra::SOURCE,
    &venice::SOURCE,
    &poe::SOURCE,
    &tavily::SOURCE,
    &linkup::SOURCE,
    &atlascloud::SOURCE,
];

pub struct Source {
    /// Its key in the settings, and its secret's name in Credential Manager.
    pub id: &'static str,
    pub name: &'static str,
    /// A plan or an app's quota; else an API's spend or balance.
    pub plan: bool,
    /// Its meters' colour (0xRRGGBB) when they take the provider's.
    pub color: u32,
    /// Its logo is drawn in `color` (else in the text's).
    pub colored: bool,
    /// Its logo: one SVG path, 24 × 24, even-odd.
    pub logo: &'static str,
    pub auth: Auth,
    /// Asked at most once in these seconds, however many docks poll (0: always).
    pub every: u64,
    /// Its numbers, for this account (its id as listed).
    pub fetch: fn(&str) -> Got,
    /// Who that account is ("jane@example.com · Pro", the end of its key), if it's known without
    /// asking anybody.
    pub account: fn(&str) -> Option<String>,
}

impl Source {
    /// It can be listed again, for another account.
    pub fn many(&self) -> bool {
        !matches!(self.auth, Auth::App(_))
    }
}

/// How a provider is signed in to.
pub enum Auth {
    /// In its app, which keeps the sign-in on this PC.
    App(&'static str),
    /// With its command-line app: from Z LAG Dock too (login.rs).
    Cli(&'static login::Cli),
    /// With GitHub's code (login.rs): the token goes to Credential Manager.
    GitHub,
    /// With a key pasted in the widget's settings; the page where it's made.
    Key(&'static str),
}

#[derive(Clone)]
pub struct Meter {
    pub id: String,
    pub label: String,
    /// 0-100, only when the source reports a real limit.
    pub percent: Option<f64>,
    pub value: Option<f64>,
    /// What `value` counts: "usd", "cny", "tokens"; none: credits.
    pub unit: Option<&'static str>,
    /// Unix ms.
    pub resets: Option<f64>,
}

#[derive(Clone)]
pub struct Provider {
    pub source: String,
    pub name: String,
    pub account: Option<String>,
    pub meters: Vec<Meter>,
    pub error: Option<Fail>,
}

/// Why a provider has no numbers (the dock says it in the user's language).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fail {
    /// Its app isn't signed in on this PC (or isn't there).
    SignedOut,
    /// Its app has to renew the sign-in.
    Expired,
    /// No key pasted yet.
    NoKey,
    /// The key (or the sign-in) was turned down.
    Rejected,
    Http(u16),
    Offline,
    Unexpected,
    /// It answered, with no limits nor spend: no such plan.
    Empty,
}

pub type Got = Result<Vec<Meter>, Fail>;

/// The provider with this id, whichever of its accounts it is.
pub fn source(id: &str) -> Option<&'static Source> {
    let base = match id.split_once('#') {
        // Written one way only: it names a folder.
        Some((b, n)) if n.parse::<u8>().is_ok_and(|v| v > 1 && v.to_string() == n) => b,
        Some(_) => return None,
        None => id,
    };
    SOURCES.iter().copied().find(|s| s.id == base && (base == id || s.many()))
}

/// An account after the first: its sign-in is Z LAG Dock's alone.
pub fn own(id: &str) -> bool {
    id.contains('#')
}

/// `name` as account `id`'s: "Claude", "Claude 2".
pub fn named(name: &str, id: &str) -> String {
    id.split_once('#').map_or(name.into(), |(_, n)| format!("{name} {n}"))
}

/// The id to list provider `s` with, once more: the first none of `listed` has.
pub fn next_id(s: &Source, listed: &[&str]) -> String {
    let mut ids = std::iter::once(s.id.to_owned()).chain((2..=u8::MAX).map(|n| format!("{}#{n}", s.id)));
    ids.find(|i| !listed.contains(&i.as_str())).unwrap_or_default()
}

/// Where an [`own`] account's sign-in is kept.
fn folder(id: &str) -> PathBuf {
    crate::settings::dir().join("accounts").join(id.replace('#', "-"))
}

static CACHE: Mutex<Option<HashMap<String, (Instant, Provider)>>> = Mutex::new(None);

/// A key was saved or removed: ask that source again on the next poll.
pub fn forget(source: &str) {
    if let Some(c) = CACHE.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        c.remove(source);
    }
}

/// Every source at once, each on its thread. Blocks on the network: call it from a worker thread.
pub fn ai_usage(sources: Vec<String>) -> Vec<Provider> {
    std::thread::scope(|s| {
        let asked: Vec<_> = sources.iter().map(|id| (id, s.spawn(move || one(id)))).collect();
        asked.into_iter().map(|(id, h)| h.join().unwrap_or_else(|_| answer(id, Err(Fail::Unexpected)))).collect()
    })
}

fn answer(id: &str, r: Got) -> Provider {
    let (meters, error) = match r {
        Ok(m) => (m, None),
        Err(e) => (vec![], Some(e)),
    };
    let s = source(id);
    Provider { source: id.into(), name: named(s.map_or("Unknown", |s| s.name), id), account: s.and_then(|s| (s.account)(id)), meters, error }
}

fn one(id: &str) -> Provider {
    let Some(src) = source(id) else { return answer(id, Err(Fail::SignedOut)) };
    // Cut short, and another program is in the way of putting it back: in a moment.
    if switch::switches(id) && !switch::settle(src.id) {
        return answer(id, Err(Fail::Offline));
    }
    let who = (src.account)(id);
    if let Some((at, p)) = CACHE.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default().get(id)
        && at.elapsed() < Duration::from_secs(src.every)
        // Signed in to another account meanwhile (here, in its app or in Settings): asked at once.
        && p.account == who
    {
        return p.clone();
    }
    let r = (src.fetch)(id).map_err(|e| match (e, &src.auth) {
        // Another app's token turned down: that app renews it.
        (Fail::Rejected, Auth::App(_) | Auth::Cli(_) | Auth::GitHub) => Fail::Expired,
        (e, _) => e,
    });
    // What only this PC says (signed out, no key) isn't kept: it shows as soon as it changes. What
    // the network says is, errors too: a 429 backs off as well.
    let keep = !matches!(r, Err(Fail::SignedOut | Fail::NoKey));
    let p = answer(id, r);
    // Switched while it was being asked: those are the other account's numbers.
    if switch::switches(id) && p.account != who {
        return one(id);
    }
    if keep && src.every > 0 {
        CACHE.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default().insert(id.into(), (Instant::now(), p.clone()));
    }
    p
}

// ---- Meters. ----

fn pct(id: &str, label: &str, percent: f64, resets: Option<f64>) -> Meter {
    Meter { id: id.into(), label: label.into(), percent: Some(percent.clamp(0.0, 100.0)), value: None, unit: None, resets }
}

fn amount(id: &str, label: &str, value: f64, unit: Option<&'static str>) -> Meter {
    Meter { id: id.into(), label: label.into(), percent: None, value: Some(value), unit, resets: None }
}

// The usual windows and amounts: the dock knows their ids (their names in each language, and the
// length of their period, for the pace).

fn hours5(percent: f64, resets: Option<f64>) -> Meter {
    pct("five_hour", "5h", percent, resets)
}

fn week(percent: f64, resets: Option<f64>) -> Meter {
    pct("seven_day", "Weekly", percent, resets)
}

fn month(percent: f64, resets: Option<f64>) -> Meter {
    pct("month", "Month", percent, resets)
}

/// Money left.
fn balance(value: f64, unit: &'static str) -> Meter {
    amount("balance", "Balance", value, Some(unit))
}

/// Money spent since the month began.
fn spent(usd: f64) -> Meter {
    amount("cost_month", "This month", usd, Some("usd"))
}

/// The meters there are, or that there are none.
fn some(meters: impl IntoIterator<Item = Option<Meter>>) -> Got {
    let v: Vec<Meter> = meters.into_iter().flatten().collect();
    if v.is_empty() { Err(Fail::Empty) } else { Ok(v) }
}

/// `used` of `limit` in percent; none without a limit.
fn share(used: Option<f64>, limit: Option<f64>) -> Option<f64> {
    let l = limit.filter(|l| *l > 0.0)?;
    Some(used? / l * 100.0)
}

/// A JSON number, or a string that is one.
fn num(v: &Value) -> Option<f64> {
    v.as_f64().or_else(|| v.as_str()?.trim().parse().ok()).filter(|n| n.is_finite())
}

/// A moment, in unix ms: RFC 3339 or epoch, in seconds or ms. An epoch of 0 is none.
fn when(v: &Value) -> Option<f64> {
    if let Some(t) = v.as_str().and_then(parse_time) {
        return Some(t);
    }
    num(v).filter(|n| *n > 0.0).map(|n| if n < 1e11 { n * 1000.0 } else { n })
}

// ---- The network. ----

/// Nobody waits for a provider that doesn't answer.
static AGENT: LazyLock<ureq::Agent> = LazyLock::new(|| ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(20))).build().into());

type Headers<'a> = &'a [(&'a str, &'a str)];

fn read(r: Result<ureq::http::Response<ureq::Body>, ureq::Error>) -> Result<Value, Fail> {
    r.map_err(|e| match e {
        ureq::Error::StatusCode(401 | 403) => Fail::Rejected,
        ureq::Error::StatusCode(c) => Fail::Http(c),
        _ => Fail::Offline,
    })?
    .body_mut()
    .read_json()
    .map_err(|_| Fail::Unexpected)
}

/// Z LAG Dock says who it is, unless the API only answers its own app (`headers` has a User-Agent).
fn agent(headers: Headers) -> Option<(&'static str, &'static str)> {
    (!headers.iter().any(|h| h.0 == "User-Agent")).then_some(("User-Agent", "Z LAG Dock"))
}

fn get(url: &str, headers: Headers) -> Result<Value, Fail> {
    let mut r = AGENT.get(url).header("Accept", "application/json");
    for (k, v) in headers.iter().copied().chain(agent(headers)) {
        r = r.header(k, v);
    }
    read(r.call())
}

fn post(url: &str, headers: Headers, body: &Value) -> Result<Value, Fail> {
    let mut r = AGENT.post(url).header("Accept", "application/json");
    for (k, v) in headers.iter().copied().chain(agent(headers)) {
        r = r.header(k, v);
    }
    // As bytes: `send_json` would add its own Content-Type to one of `headers`.
    if !headers.iter().any(|h| h.0 == "Content-Type") {
        r = r.header("Content-Type", "application/json");
    }
    read(r.send(body.to_string().as_bytes()))
}

/// GET with "Authorization: Bearer".
fn bearer(url: &str, token: &str) -> Result<Value, Fail> {
    get(url, &[("Authorization", &format!("Bearer {token}"))])
}

// ---- This PC. ----

/// The key pasted for source `id`.
fn key(id: &str) -> Result<String, Fail> {
    secret_get(id).ok_or(Fail::NoKey)
}

/// Which key it is: its last 4 characters, as the pages that make them show it.
fn key_end(id: &str) -> Option<String> {
    tail(&secret_get(id)?)
}

/// None of a short one: 4 would be a good part of it.
fn tail(key: &str) -> Option<String> {
    let n = key.chars().count();
    (n >= 16).then(|| format!("…{}", key.chars().skip(n - 4).collect::<String>()))
}

/// Nobody it can name.
fn none(_id: &str) -> Option<String> {
    None
}

/// "jane@example.com · Pro".
fn who(name: Option<&str>, plan: Option<&str>) -> Option<String> {
    let name = name.filter(|n| !n.is_empty())?;
    let Some(p) = plan.filter(|p| !p.is_empty()) else { return Some(name.into()) };
    let mut c = p.chars();
    Some(format!("{name} · {}{}", c.next()?.to_uppercase(), c.as_str()))
}

/// The claims of a JWT (unverified: only to read who the user's own token is of).
fn jwt_claims(token: &str) -> Option<Value> {
    use base64::Engine;
    let b = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(token.split('.').nth(1)?.trim_end_matches('=')).ok()?;
    serde_json::from_slice(&b).ok()
}

/// The sign-in in `file` of an [`own`] account, renewed if it's `stale`: `change` puts in it what
/// the token endpoint said. One process at a time (the dock and Settings both ask): what it
/// renews with changes each time, and two at once would sign it out.
fn renew(file: &Path, stale: impl Fn(&Value) -> bool, change: impl FnOnce(&mut Value) -> Option<()>) -> Result<Value, Fail> {
    let lock = std::fs::File::create(file.with_extension("lock")).map_err(|_| Fail::SignedOut)?;
    lock.lock().map_err(|_| Fail::Unexpected)?;
    let mut v = json_file(file).ok_or(Fail::SignedOut)?;
    if stale(&v) {
        change(&mut v).ok_or(Fail::Expired)?;
        let new = file.with_extension("new");
        std::fs::write(&new, v.to_string()).and_then(|()| std::fs::rename(&new, file)).map_err(|_| Fail::Unexpected)?;
    }
    Ok(v)
}

/// A token endpoint's answer to a refresh token.
fn refresh(url: &str, client: &str, token: &str) -> Option<Value> {
    read(AGENT.post(url).header("Accept", "application/json").header("User-Agent", "Z LAG Dock").send_form([("grant_type", "refresh_token"), ("refresh_token", token), ("client_id", client)])).ok()
}

/// When a token that lasts `expires_in` seconds from now ends, in unix ms.
fn ends(answer: &Value) -> f64 {
    now_ms() + num(&answer["expires_in"]).unwrap_or(3600.0) * 1000.0
}

fn json_file(path: &Path) -> Option<Value> {
    serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()
}

fn home() -> PathBuf {
    std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_default()
}

fn appdata() -> PathBuf {
    std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_default()
}

/// The folder in environment variable `var`, else `~/<or>`.
fn home_of(var: &str, or: &str) -> PathBuf {
    std::env::var_os(var).map(PathBuf::from).unwrap_or_else(|| home().join(or))
}

/// One value of a VS Code-style `ItemTable` (Cursor's and Windsurf's state.vscdb), read-only, with
/// the SQLite that ships with Windows (winsqlite3.dll): no bundled database library for one query.
fn vscdb_get(db: &Path, key: &str) -> Option<String> {
    use std::ffi::{CString, c_char, c_int, c_void};
    #[link(name = "winsqlite3", kind = "raw-dylib")]
    unsafe extern "system" {
        fn sqlite3_open_v2(file: *const c_char, db: *mut *mut c_void, flags: c_int, vfs: *const c_char) -> c_int;
        fn sqlite3_prepare_v2(db: *mut c_void, sql: *const c_char, n: c_int, st: *mut *mut c_void, tail: *mut *const c_char) -> c_int;
        fn sqlite3_bind_text(st: *mut c_void, i: c_int, s: *const c_char, n: c_int, free: isize) -> c_int;
        fn sqlite3_step(st: *mut c_void) -> c_int;
        fn sqlite3_column_text(st: *mut c_void, i: c_int) -> *const u8;
        fn sqlite3_column_bytes(st: *mut c_void, i: c_int) -> c_int;
        fn sqlite3_finalize(st: *mut c_void) -> c_int;
        fn sqlite3_close(db: *mut c_void) -> c_int;
    }
    const READONLY: c_int = 1;
    const ROW: c_int = 100;
    const TRANSIENT: isize = -1;
    let file = CString::new(db.to_str()?).ok()?;
    let sql = CString::new("SELECT value FROM ItemTable WHERE key = ?1 LIMIT 1").ok()?;
    let k = CString::new(key).ok()?;
    unsafe {
        let mut h = std::ptr::null_mut();
        if sqlite3_open_v2(file.as_ptr(), &mut h, READONLY, std::ptr::null()) != 0 {
            sqlite3_close(h);
            return None;
        }
        let mut st = std::ptr::null_mut();
        let mut out = None;
        if sqlite3_prepare_v2(h, sql.as_ptr(), -1, &mut st, std::ptr::null_mut()) == 0 {
            sqlite3_bind_text(st, 1, k.as_ptr(), -1, TRANSIENT);
            if sqlite3_step(st) == ROW {
                let (p, n) = (sqlite3_column_text(st, 0), sqlite3_column_bytes(st, 0));
                if !p.is_null() {
                    out = String::from_utf8(std::slice::from_raw_parts(p, n as usize).to_vec()).ok();
                }
            }
            sqlite3_finalize(st);
        }
        sqlite3_close(h);
        out
    }
}

// ---- Time. ----

const DAY: f64 = 86_400_000.0;

fn now_ms() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as f64).unwrap_or(0.0)
}

/// RFC 3339 → unix ms (the reset times; no date crate for one parse). A bare date is its midnight.
fn parse_time(s: &str) -> Option<f64> {
    let n = |a: usize, b: usize| s.get(a..b)?.parse::<i64>().ok();
    let (y, mo, d) = (n(0, 4)?, n(5, 7)?, n(8, 10)?);
    let (h, mi, se) = if s.len() == 10 { (0, 0, 0) } else { (n(11, 13)?, n(14, 16)?, n(17, 19)?) };
    // Days from civil (Howard Hinnant).
    let y2 = if mo <= 2 { y - 1 } else { y };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let doy = (153 * (mo + if mo > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    let mut ms = ((days * 86400 + h * 3600 + mi * 60 + se) * 1000) as f64;
    // Offset: "Z" or ±hh:mm after optional fractional seconds.
    let rest = s.get(19..).unwrap_or("");
    let rest = rest.trim_start_matches(|c: char| c == '.' || c.is_ascii_digit());
    if let (Some(sign), Some(oh), Some(om)) = (
        rest.chars().next().filter(|c| *c == '+' || *c == '-'),
        rest.get(1..3).and_then(|v| v.parse::<i64>().ok()),
        rest.get(4..6).and_then(|v| v.parse::<i64>().ok()),
    ) {
        let off = ((oh * 60 + om) * 60_000) as f64;
        ms += if sign == '+' { -off } else { off };
    }
    Some(ms)
}

/// Unix ms → (year, month, day) in UTC (civil from days, Howard Hinnant).
fn civil(ms: f64) -> (i64, i64, i64) {
    let z = (ms / DAY).floor() as i64 + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + (m <= 2) as i64, m, doy - (153 * mp + 2) / 5 + 1)
}

/// Unix ms → RFC 3339 UTC.
fn rfc3339(ms: f64) -> String {
    let (y, m, d) = civil(ms);
    let r = ((ms / 1000.0) as i64).rem_euclid(86400);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", r / 3600, r % 3600 / 60, r % 60)
}

/// First instant of the current UTC month, as unix ms.
fn month_start(now: f64) -> f64 {
    let (y, m, _) = civil(now);
    parse_time(&format!("{y:04}-{m:02}-01T00:00:00Z")).unwrap_or(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// (id, percent or value; -1: none) of each meter, rounded: what the providers' tests compare.
    pub(super) fn brief(r: Got) -> Vec<(String, f64)> {
        r.unwrap().into_iter().map(|m| (m.id, (m.percent.or(m.value).unwrap_or(-1.0) * 100.0).round() / 100.0)).collect()
    }

    pub(super) fn is(r: Got, want: &[(&str, f64)]) {
        assert_eq!(brief(r), want.iter().map(|(a, b)| (a.to_string(), *b)).collect::<Vec<_>>());
    }

    #[test]
    fn the_list_is_sound() {
        for (i, s) in SOURCES.iter().enumerate() {
            assert!(SOURCES[..i].iter().all(|o| o.id != s.id), "{} twice", s.id);
            assert!(s.logo.starts_with(['M', 'm']) && s.color <= 0xffffff, "{}", s.id);
            if let Auth::Key(page) = s.auth {
                assert!(page.starts_with("https://"), "{}", s.id);
            }
        }
        // Plans first, in one block, as Settings groups them.
        assert!(SOURCES.is_sorted_by_key(|s| !s.plan));
        // Saved in people's settings.
        for id in ["claude_cli", "claude_local", "codex_local", "cursor", "antigravity", "anthropic_admin", "openai_admin"] {
            assert!(source(id).is_some(), "{id}");
        }
        assert_eq!(ai_usage(vec!["gone".into()])[0].error, Some(Fail::SignedOut));
    }

    #[test]
    fn accounts_after_the_first() {
        assert!(source("codex_local#2").is_some_and(|s| s.id == "codex_local"));
        // Not a number of ours (it names a folder), nor of a provider with one sign-in.
        for id in ["codex_local#1", "codex_local#02", "codex_local#+2", "codex_local#2/..", "codex_local#", "cursor#2"] {
            assert!(source(id).is_none(), "{id}");
        }
        assert_eq!((named("Codex", "codex_local"), named("Codex", "codex_local#3")), ("Codex".into(), "Codex 3".into()));
        let s = source("codex_local").unwrap();
        assert_eq!((next_id(s, &[]), next_id(s, &["codex_local", "codex_local#3"])), ("codex_local".into(), "codex_local#2".into()));
        assert_eq!((tail("sk-0123456789abcdef"), tail("short")), (Some("…cdef".into()), None));
        assert_eq!(who(Some("jane@example.com"), Some("pro")).as_deref(), Some("jane@example.com · Pro"));
        assert_eq!((who(None, Some("pro")), who(Some("jane"), None)), (None, Some("jane".into())));
    }

    #[test]
    fn renewed_once_and_kept() {
        let dir = std::env::temp_dir().join(format!("Z LAG Dock-renew-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("auth.json");
        std::fs::write(&file, r#"{"token": "old", "other": 1}"#).unwrap();
        let old = |v: &Value| v["token"] == "old";
        // Turned down: what there was stays.
        assert_eq!(renew(&file, old, |_| None).err(), Some(Fail::Expired));
        assert_eq!(json_file(&file).unwrap()["token"], "old");
        renew(&file, old, |v| Some(v["token"] = json!("new"))).unwrap();
        assert_eq!(json_file(&file).unwrap(), json!({"token": "new", "other": 1}));
        assert!(renew(&file, old, |_| unreachable!()).is_ok());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn times() {
        assert_eq!(parse_time("1970-01-01T00:00:00Z"), Some(0.0));
        assert_eq!(parse_time("2026-11-27T15:30:00.123456+01:00"), Some(1795789800000.0));
        assert_eq!(parse_time("1970-01-02"), Some(DAY));
        assert_eq!((when(&json!(1797638729)), when(&json!("1797638729000")), when(&json!(0)), when(&json!(null))), (Some(1797638729000.0), Some(1797638729000.0), None, None));
        let now = parse_time("2026-11-27T15:30:00Z").unwrap();
        assert_eq!((rfc3339(month_start(now)), rfc3339(now)), ("2026-11-01T00:00:00Z".into(), "2026-11-27T15:30:00Z".into()));
    }

    #[test]
    fn windows_own_sqlite_answers() {
        // No such file: None, not a crash.
        assert_eq!(vscdb_get(Path::new(r"C:\no\such.vscdb"), "k"), None);
    }
}
