//! Codex: the account's usage API with the sign-in Codex keeps, else the limits its CLI writes in
//! its session logs (stale if only the Codex app is used: it writes none).
use super::switch::{Part, Places, Stuck};
use super::*;

pub static SOURCE: Source = Source {
    id: "codex_local",
    name: "Codex",
    plan: true,
    color: 0x10a37f,
    colored: false,
    logo: "M22.2819 9.8211a5.9847 5.9847 0 0 0-.5157-4.9108 6.0462 6.0462 0 0 0-6.5098-2.9A6.0651 6.0651 0 0 0 4.9807 4.1818a5.9847 5.9847 0 0 0-3.9977 2.9 6.0462 6.0462 0 0 0 .7427 7.0966 5.98 5.98 0 0 0 .511 4.9107 6.051 6.051 0 0 0 6.5146 2.9001A5.9847 5.9847 0 0 0 13.2599 24a6.0557 6.0557 0 0 0 5.7718-4.2058 5.9894 5.9894 0 0 0 3.9977-2.9001 6.0557 6.0557 0 0 0-.7475-7.0729zm-9.022 12.6081a4.4755 4.4755 0 0 1-2.8764-1.0408l.1419-.0804 4.7783-2.7582a.7948.7948 0 0 0 .3927-.6813v-6.7369l2.02 1.1686a.071.071 0 0 1 .038.052v5.5826a4.504 4.504 0 0 1-4.4945 4.4944zm-9.6607-4.1254a4.4708 4.4708 0 0 1-.5346-3.0137l.142.0852 4.783 2.7582a.7712.7712 0 0 0 .7806 0l5.8428-3.3685v2.3324a.0804.0804 0 0 1-.0332.0615L9.74 19.9502a4.4992 4.4992 0 0 1-6.1408-1.6464zM2.3408 7.8956a4.485 4.485 0 0 1 2.3655-1.9728V11.6a.7664.7664 0 0 0 .3879.6765l5.8144 3.3543-2.0201 1.1685a.0757.0757 0 0 1-.071 0l-4.8303-2.7865A4.504 4.504 0 0 1 2.3408 7.872zm16.5963 3.8558L13.1038 8.364 15.1192 7.2a.0757.0757 0 0 1 .071 0l4.8303 2.7913a4.4944 4.4944 0 0 1-.6765 8.1042v-5.6772a.79.79 0 0 0-.407-.667zm2.0107-3.0231l-.142-.0852-4.7735-2.7818a.7759.7759 0 0 0-.7854 0L9.409 9.2297V6.8974a.0662.0662 0 0 1 .0284-.0615l4.8303-2.7866a4.4992 4.4992 0 0 1 6.6802 4.66zM8.3065 12.863l-2.02-1.1638a.0804.0804 0 0 1-.038-.0567V6.0742a4.4992 4.4992 0 0 1 7.3757-3.4537l-.142.0805L8.704 5.459a.7948.7948 0 0 0-.3927.6813zm1.0976-2.3654l2.602-1.4998 2.6069 1.4998v2.9994l-2.5974 1.4997-2.6067-1.4997Z",
    auth: Auth::Cli(&CLI),
    every: 60,
    fetch,
    account,
};

static CLI: login::Cli = login::Cli {
    app: "Codex CLI",
    exe: "codex",
    winget: "OpenAI.Codex",
    login: &["login"],
    logout: &["logout"],
    home: ("CODEX_HOME", ".codex"),
    env: &[],
    hosts: &["auth.openai.com"],
    opens: true,
    paste: false,
};

fn fetch(id: &str) -> Got {
    api(id).or_else(|e| if own(id) { Err(e) } else { log().map_err(|_| e) })
}

fn file(id: &str) -> PathBuf {
    CLI.home(id).join("auth.json")
}

fn account(id: &str) -> Option<String> {
    let c = jwt_claims(json_file(&file(id))?["tokens"]["id_token"].as_str()?)?;
    who(c["email"].as_str(), c["https://api.openai.com/auth"]["chatgpt_plan_type"].as_str())
}

/// An account of Z LAG Dock's own, renewed as Codex does its.
fn renewed(v: &mut Value) -> Option<()> {
    let r = refresh("https://auth.openai.com/oauth/token", "app_EMoamEEZ73f0CkXaXp7hrann", v["tokens"]["refresh_token"].as_str()?)?;
    r["access_token"].as_str()?;
    for k in ["id_token", "access_token", "refresh_token"] {
        if r[k].is_string() {
            v["tokens"][k] = r[k].clone();
        }
    }
    v["last_refresh"] = Value::from(rfc3339(now_ms()));
    Some(())
}

/// Its access token is over.
fn stale(auth: &Value) -> bool {
    let c = auth["tokens"]["access_token"].as_str().and_then(jwt_claims);
    c.and_then(|c| c["exp"].as_f64()).is_some_and(|e| e * 1000.0 < now_ms() + 60_000.0)
}

/// It's signed in some other way than with a plan (an API key): there's nothing to ask.
fn by_key(auth: &Value) -> bool {
    ["OPENAI_API_KEY", "personal_access_token", "agent_identity"].iter().any(|k| !auth[k].is_null())
}

/// Account `id` ready to be the one Codex uses: renewed if it had to be.
pub(super) fn ready(id: &str) -> Result<Places, Stuck> {
    if std::fs::read_to_string(CLI.home(SOURCE.id).join("config.toml")).is_ok_and(|t| elsewhere(&t)) {
        return Err(Stuck::Keyring);
    }
    let auth = renew(&file(id), stale, renewed).map_err(|_| Stuck::Expired)?;
    let on = auth["tokens"]["access_token"].is_string() || by_key(&auth);
    if on { Ok(places_of(id)) } else { Err(Stuck::Expired) }
}

pub(super) fn places_of(id: &str) -> Places {
    places(&CLI.home(SOURCE.id), &CLI.home(id))
}

/// auth.json is all the account's. Its lock is Codex's own (and `renew`'s): the account's first,
/// it may be renewing.
pub(super) fn places(usual: &Path, own: &Path) -> Places {
    Places {
        parts: vec![Part { usual: usual.join("auth.json"), own: own.join("auth.json"), keys: &[] }],
        locks: vec![own.join("auth.lock"), usual.join("auth.lock")],
        dirs: vec![],
        // Not OPENAI_API_KEY: Codex only offers it when signing in.
        env: &["CODEX_ACCESS_TOKEN", "CODEX_API_KEY"],
    }
}

/// Its config.toml has the sign-in kept somewhere other than auth.json (which it is by default).
fn elsewhere(config: &str) -> bool {
    // Up to the first table: it's one of the options outside them.
    let mut top = config.lines().map(str::trim).take_while(|l| !l.starts_with('[')).filter_map(|l| l.split_once('='));
    top.any(|(k, v)| k.trim() == "cli_auth_credentials_store" && !v.trim().trim_start_matches(['"', '\'']).starts_with("file"))
}

fn api(id: &str) -> Got {
    let mut auth = json_file(&file(id)).ok_or(Fail::SignedOut)?;
    if own(id) && stale(&auth) {
        auth = renew(&file(id), stale, renewed)?;
    }
    let token = format!("Bearer {}", auth["tokens"]["access_token"].as_str().ok_or(if by_key(&auth) { Fail::Empty } else { Fail::SignedOut })?);
    let mut headers = vec![("Authorization", token.as_str())];
    if let Some(id) = auth["tokens"]["account_id"].as_str() {
        headers.push(("ChatGPT-Account-Id", id));
    }
    some(meters(&get("https://chatgpt.com/backend-api/wham/usage", &headers)?, now_ms()).into_iter().map(Some))
}

/// "5h", "Weekly"... for a window of `minutes`.
fn window_label(minutes: i64) -> String {
    match minutes {
        0 => "Limit".into(),
        m if m >= 10_000 => "Weekly".into(),
        m if m % 60 == 0 => format!("{}h", m / 60),
        m => format!("{m}min"),
    }
}

/// `rate_limit.primary_window` (5 h) and `secondary_window` (the week).
fn meters(body: &Value, now: f64) -> Vec<Meter> {
    [("primary", "primary_window"), ("secondary", "secondary_window")]
        .iter()
        .filter_map(|&(id, k)| {
            let w = &body["rate_limit"][k];
            let used = w["used_percent"].as_f64()?;
            let label = window_label(w["limit_window_seconds"].as_f64().unwrap_or(0.0) as i64 / 60);
            let resets = when(&w["reset_at"]).or_else(|| w["reset_after_seconds"].as_f64().map(|s| now + s * 1000.0));
            Some(pct(id, &label, used, resets))
        })
        .collect()
}

fn newest_jsonl(dir: &Path, best: &mut Option<(SystemTime, PathBuf)>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            newest_jsonl(&p, best);
        } else if p.extension().is_some_and(|x| x == "jsonl")
            && let Ok(t) = e.metadata().and_then(|m| m.modified())
            && best.as_ref().is_none_or(|(b, _)| t > *b)
        {
            *best = Some((t, p));
        }
    }
}

fn log() -> Got {
    let mut best = None;
    newest_jsonl(&CLI.home(SOURCE.id).join("sessions"), &mut best);
    let text = std::fs::read_to_string(best.ok_or(Fail::SignedOut)?.1).map_err(|_| Fail::SignedOut)?;
    // The last token_count event carries the latest rate limits.
    let (rec, rl) = text
        .lines()
        .rev()
        .find_map(|l| {
            if !l.contains("rate_limits") {
                return None;
            }
            let v: Value = serde_json::from_str(l).ok()?;
            let rl = v["payload"]["rate_limits"].clone();
            rl.is_object().then_some((v, rl))
        })
        .ok_or(Fail::Empty)?;
    let seen = rec["timestamp"].as_str().and_then(parse_time).unwrap_or_else(now_ms);
    some(["primary", "secondary"].map(|k| {
        let w = &rl[k];
        let used = w["used_percent"].as_f64()?;
        let label = window_label(w["window_minutes"].as_f64().unwrap_or(0.0) as i64);
        let resets = when(&w["resets_at"]).or_else(|| w["resets_in_seconds"].as_f64().map(|s| seen + s * 1000.0));
        // The log is older than the window: it has renewed since, unused (the next reset is unknown).
        if resets.is_some_and(|r| r <= now_ms()) {
            return Some(pct(k, &label, 0.0, None));
        }
        Some(pct(k, &label, used, resets))
    }))
}

#[test]
fn usage_api() {
    let body = json!({"rate_limit": {
        "primary_window": {"used_percent": 0, "limit_window_seconds": 18000, "reset_after_seconds": 18000, "reset_at": 1797638729},
        "secondary_window": {"used_percent": 100, "limit_window_seconds": 604800, "reset_after_seconds": 108256}
    }});
    let m = meters(&body, 1000.0);
    assert_eq!((m[0].label.as_str(), m[0].percent, m[0].resets), ("5h", Some(0.0), Some(1797638729000.0)));
    assert_eq!((m[1].label.as_str(), m[1].percent, m[1].resets), ("Weekly", Some(100.0), Some(1000.0 + 108256000.0)));
}

#[test]
fn where_the_sign_in_is() {
    assert!(!elsewhere("") && !elsewhere("model = \"x\"\ncli_auth_credentials_store = 'file' # the default\n"));
    assert!(elsewhere("cli_auth_credentials_store=\"keyring\"") && elsewhere("  cli_auth_credentials_store = \"auto\"\n[tui]\n"));
    assert!(!elsewhere("[x]\ncli_auth_credentials_store = \"keyring\"\n"));
}
