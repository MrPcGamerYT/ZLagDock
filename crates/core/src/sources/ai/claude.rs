//! Claude: the plan's limits, from the account's usage API with the token Claude Code keeps
//! ([`SOURCE`]); and an estimate, tokens counted from Claude Code's logs ([`LOCAL`]).
use super::login::Cli;
use super::switch::{Part, Places, Stuck, after};
use super::*;

const LOGO: &str = "m4.7144 15.9555 4.7174-2.6471.079-.2307-.079-.1275h-.2307l-.7893-.0486-2.6956-.0729-2.3375-.0971-2.2646-.1214-.5707-.1215-.5343-.7042.0546-.3522.4797-.3218.686.0608 1.5179.1032 2.2767.1578 1.6514.0972 2.4468.255h.3886l.0546-.1579-.1336-.0971-.1032-.0972L6.973 9.8356l-2.55-1.6879-1.3356-.9714-.7225-.4918-.3643-.4614-.1578-1.0078.6557-.7225.8803.0607.2246.0607.8925.686 1.9064 1.4754 2.4893 1.8336.3643.3035.1457-.1032.0182-.0728-.164-.2733-1.3539-2.4467-1.445-2.4893-.6435-1.032-.17-.6194c-.0607-.255-.1032-.4674-.1032-.7285L6.287.1335 6.6997 0l.9957.1336.419.3642.6192 1.4147 1.0018 2.2282 1.5543 3.0296.4553.8985.2429.8318.091.255h.1579v-.1457l.1275-1.706.2368-2.0947.2307-2.6957.0789-.7589.3764-.9107.7468-.4918.5828.2793.4797.686-.0668.4433-.2853 1.8517-.5586 2.9021-.3643 1.9429h.2125l.2429-.2429.9835-1.3053 1.6514-2.0643.7286-.8196.85-.9046.5464-.4311h1.0321l.759 1.1293-.34 1.1657-1.0625 1.3478-.8804 1.1414-1.2628 1.7-.7893 1.36.0729.1093.1882-.0183 2.8535-.607 1.5421-.2794 1.8396-.3157.8318.3886.091.3946-.3278.8075-1.967.4857-2.3072.4614-3.4364.8136-.0425.0304.0486.0607 1.5482.1457.6618.0364h1.621l3.0175.2247.7892.522.4736.6376-.079.4857-1.2142.6193-1.6393-.3886-3.825-.9107-1.3113-.3279h-.1822v.1093l1.0929 1.0686 2.0035 1.8092 2.5075 2.3314.1275.5768-.3218.4554-.34-.0486-2.2039-1.6575-.85-.7468-1.9246-1.621h-.1275v.17l.4432.6496 2.3436 3.5214.1214 1.0807-.17.3521-.6071.2125-.6679-.1214-1.3721-1.9246L14.38 17.959l-1.1414-1.9428-.1397.079-.674 7.2552-.3156.3703-.7286.2793-.6071-.4614-.3218-.7468.3218-1.4753.3886-1.9246.3157-1.53.2853-1.9004.17-.6314-.0121-.0425-.1397.0182-1.4328 1.9672-2.1796 2.9446-1.7243 1.8456-.4128.164-.7164-.3704.0667-.6618.4008-.5889 2.386-3.0357 1.4389-1.882.929-1.0868-.0062-.1579h-.0546l-6.3385 4.1164-1.1293.1457-.4857-.4554.0608-.7467.2307-.2429 1.9064-1.3114Z";

pub static SOURCE: Source = Source {
    id: "claude_cli",
    name: "Claude",
    plan: true,
    color: 0xd97757,
    colored: true,
    logo: LOGO,
    auth: Auth::Cli(&CLI),
    every: 300, // its usage API says 429 soon
    fetch,
    account,
};

pub static LOCAL: Source = Source {
    id: "claude_local",
    name: "Claude",
    plan: true,
    color: 0xd97757,
    colored: true,
    logo: LOGO,
    auth: Auth::App("Claude Code"),
    every: 0,
    fetch: local,
    account: none,
};

static CLI: Cli = Cli {
    app: "Claude Code",
    exe: "claude",
    winget: "Anthropic.ClaudeCode",
    login: &["auth", "login"],
    logout: &["auth", "logout"],
    home: ("CLAUDE_CONFIG_DIR", ".claude"),
    env: &[],
    hosts: &["claude.ai", "claude.com", "platform.claude.com", "console.anthropic.com"],
    opens: true,
    paste: true,
};

fn file(id: &str) -> PathBuf {
    CLI.home(id).join(".credentials.json")
}

/// Its state's file, which says whose the sign-in is: the usual folder's is beside it.
fn state(id: &str) -> PathBuf {
    let beside = !own(id) && std::env::var_os("CLAUDE_CONFIG_DIR").is_none();
    if beside { home() } else { CLI.home(id) }.join(".claude.json")
}

fn account(id: &str) -> Option<String> {
    let creds = json_file(&file(id))?;
    creds["claudeAiOauth"]["accessToken"].as_str()?;
    let of = json_file(&state(id))?;
    who(of["oauthAccount"]["emailAddress"].as_str(), creds["claudeAiOauth"]["subscriptionType"].as_str())
}

/// An account of Z LAG Dock's own, renewed as Claude Code does its.
fn renewed(v: &mut Value) -> Option<()> {
    let o = &mut v["claudeAiOauth"];
    let r = refresh("https://platform.claude.com/v1/oauth/token", "9d1c250a-e61b-44d9-88ed-5944d1962f5e", o["refreshToken"].as_str()?)?;
    o["accessToken"] = Value::from(r["access_token"].as_str()?);
    if let Some(t) = r["refresh_token"].as_str() {
        o["refreshToken"] = Value::from(t);
    }
    o["expiresAt"] = Value::from(ends(&r) as i64);
    Some(())
}

fn stale(creds: &Value) -> bool {
    creds["claudeAiOauth"]["expiresAt"].as_f64().is_some_and(|t| t < now_ms())
}

/// It's signed in with an API key of the Console, which has no plan to show.
fn by_key(id: &str) -> bool {
    json_file(&state(id)).is_some_and(|s| s["primaryApiKey"].is_string())
}

/// Account `id` ready to be the one Claude Code uses: renewed if it had to be.
pub(super) fn ready(id: &str) -> Result<Places, Stuck> {
    let creds = renew(&file(id), stale, renewed).map_err(|_| Stuck::Expired)?;
    let on = creds["claudeAiOauth"]["accessToken"].is_string() || by_key(id);
    if on { Ok(places_of(id)) } else { Err(Stuck::Expired) }
}

pub(super) fn places_of(id: &str) -> Places {
    places(&CLI.home(SOURCE.id), state(SOURCE.id), &CLI.home(id))
}

/// The rest of the tokens' file (the MCP servers' sign-ins) and of the state's (projects,
/// settings) is the PC's, not the account's. The locks are the ones Claude Code takes to renew its
/// token (the second, older versions') and to write its state.
pub(super) fn places(usual: &Path, state: PathBuf, own: &Path) -> Places {
    const MINUTE: Duration = Duration::from_secs(60);
    Places {
        dirs: vec![(usual.join(".oauth_refresh.lock"), MINUTE), (after(usual, ".lock"), MINUTE), (after(&state, ".lock"), Duration::from_secs(10))],
        parts: vec![
            Part { usual: usual.join(".credentials.json"), own: own.join(".credentials.json"), keys: &["claudeAiOauth", "organizationUuid", "trustedDeviceToken"] },
            Part { usual: state, own: own.join(".claude.json"), keys: &["oauthAccount", "primaryApiKey"] },
        ],
        locks: vec![own.join(".credentials.lock")], // `renew`'s
        env: &["ANTHROPIC_API_KEY", "ANTHROPIC_AUTH_TOKEN", "CLAUDE_CODE_OAUTH_TOKEN", "ANTHROPIC_PROFILE", "CLAUDE_CODE_USE_BEDROCK", "CLAUDE_CODE_USE_VERTEX", "CLAUDE_CODE_USE_FOUNDRY"],
    }
}

/// Only works while the token Claude Code (the CLI) keeps on disk is fresh: the Claude desktop app
/// keeps its own session encrypted, out of reach.
fn fetch(id: &str) -> Got {
    let out = || if by_key(id) { Fail::Empty } else { Fail::SignedOut };
    let mut creds = json_file(&file(id)).ok_or_else(out)?;
    if stale(&creds) {
        if !own(id) {
            return Err(Fail::Expired);
        }
        creds = renew(&file(id), stale, renewed)?;
    }
    let token = creds["claudeAiOauth"]["accessToken"].as_str().ok_or_else(out)?;
    let auth = format!("Bearer {token}");
    let body = get("https://api.anthropic.com/api/oauth/usage", &[("Authorization", &auth), ("anthropic-beta", "oauth-2025-04-20")])?;
    some(meters(&body).into_iter().map(Some))
}

/// 5h and week first, then each per-model weekly limit the plan reports, Fable first: cards
/// show a provider's first three meters. Those come two ways: old `seven_day_<model>` keys
/// (null when the plan has no such limit, skipped) and the `limits` list, where a
/// `weekly_scoped` entry names its model (`scope.model.display_name`: how Fable comes).
fn meters(body: &Value) -> Vec<Meter> {
    let mut out: Vec<Meter> = [("five_hour", hours5 as fn(f64, Option<f64>) -> Meter), ("seven_day", week)]
        .into_iter()
        .filter_map(|(k, meter)| Some(meter(body[k]["utilization"].as_f64()?, when(&body[k]["resets_at"]))))
        .collect();
    let mut models: Vec<Meter> = body
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(k, w)| {
            let m = k.strip_prefix("seven_day_")?;
            let name = format!("{}{}", m.get(..1)?.to_uppercase(), &m[1..]);
            Some(pct(k, &format!("Weekly {name}"), w["utilization"].as_f64()?, when(&w["resets_at"])))
        })
        .collect();
    for l in body["limits"].as_array().into_iter().flatten().filter(|l| l["kind"] == "weekly_scoped") {
        let scope = &l["scope"];
        let Some(name) = [&scope["model"]["display_name"], &scope["surface"]["display_name"], &scope["surface"]].into_iter().find_map(|v| v.as_str().filter(|s| !s.is_empty())) else {
            continue;
        };
        let id = format!("seven_day_{}", name.to_lowercase().replace(' ', "_"));
        let Some(p) = l["percent_precise"].as_f64().or_else(|| l["percent"].as_f64()) else { continue };
        if !models.iter().any(|m| m.id == id) {
            models.push(pct(&id, &format!("Weekly {name}"), p, when(&l["resets_at"])));
        }
    }
    models.sort_by(|a, b| (!a.id.contains("fable"), &a.id).cmp(&(!b.id.contains("fable"), &b.id)));
    out.extend(models);
    out
}

// ---- Token counts from Claude Code's own session logs (CLI and the desktop app's Code tab). ----

const H: f64 = 3_600_000.0;

/// Parsed usage per log file, re-read only when the file changes: (modified, size, entries).
type Parsed = (SystemTime, u64, Vec<(f64, f64)>);
static LOGS: Mutex<Option<HashMap<PathBuf, Parsed>>> = Mutex::new(None);

/// input + output + cache creation (cache reads aren't counted).
fn tokens(m: &Value) -> Option<f64> {
    let u = &m["usage"];
    let n = |k: &str| u[k].as_f64().unwrap_or(0.0);
    let t = n("input_tokens") + n("output_tokens") + n("cache_creation_input_tokens");
    (t > 0.0).then_some(t)
}

// ponytail: dedupes per file only; a resumed session copied into a new file counts twice.
fn parse_log(path: &Path) -> Vec<(f64, f64)> {
    let Ok(text) = std::fs::read_to_string(path) else { return vec![] };
    let mut seen = std::collections::HashSet::new();
    text.lines()
        .filter(|l| l.contains("\"usage\""))
        .filter_map(|l| {
            let v: Value = serde_json::from_str(l).ok()?;
            let m = &v["message"];
            // A streamed message is logged several times with the same id.
            if !seen.insert(m["id"].as_str()?.to_string()) {
                return None;
            }
            Some((parse_time(v["timestamp"].as_str()?)?, tokens(m)?))
        })
        .collect()
}

/// Tokens in the current 5-hour block and when it ends. A block opens on the hour of its first
/// message and lasts five hours. `all` is sorted by time.
fn current_block(all: &[(f64, f64)], now: f64) -> (f64, Option<f64>) {
    let mut blocks: Vec<(f64, f64)> = vec![]; // (start, total)
    for &(t, w) in all {
        match blocks.last_mut() {
            Some((start, total)) if t < *start + 5.0 * H => *total += w,
            _ => blocks.push(((t / H).floor() * H, w)),
        }
    }
    match blocks.last() {
        Some(&(start, total)) if now < start + 5.0 * H => (total, Some(start + 5.0 * H)),
        _ => (0.0, None),
    }
}

fn local(_id: &str) -> Got {
    let now = now_ms();
    let cutoff = SystemTime::now() - Duration::from_secs(8 * 86400);
    let mut logs = LOGS.lock().unwrap_or_else(|e| e.into_inner());
    let logs = logs.get_or_insert_default();
    let mut files = vec![];
    let mut stack = vec![home().join(".claude/projects")];
    while let Some(dir) = stack.pop() {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let p = e.path();
            let Ok(meta) = e.metadata() else { continue };
            if meta.is_dir() {
                stack.push(p);
            } else if p.extension().is_some_and(|x| x == "jsonl")
                && let Ok(t) = meta.modified()
                && t > cutoff
            {
                files.push((p, t, meta.len()));
            }
        }
    }
    logs.retain(|p, _| files.iter().any(|(f, ..)| f == p));
    for (p, t, len) in files {
        if !logs.get(&p).is_some_and(|(pt, pl, _)| *pt == t && *pl == len) {
            let entries = parse_log(&p);
            logs.insert(p, (t, len, entries));
        }
    }
    let mut all: Vec<(f64, f64)> = logs.values().flat_map(|(_, _, e)| e.iter().copied()).collect();
    all.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (t5, resets) = current_block(&all, now);
    let t7 = all.iter().filter(|(t, _)| *t > now - 7.0 * DAY && *t <= now).map(|e| e.1).sum();
    Ok(vec![Meter { resets, ..amount("tokens_5h", "5h", t5, Some("tokens")) }, amount("tokens_7d", "7 days", t7, Some("tokens"))])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fable_weekly_comes_third() {
        let body = json!({
            "five_hour": {"utilization": 70.0, "resets_at": null},
            "seven_day": {"utilization": 63.0, "resets_at": null},
            "seven_day_opus": null,
            "seven_day_sonnet": {"utilization": 5.0, "resets_at": null},
            "seven_day_fable": {"utilization": 40.0, "resets_at": null},
            "seven_day_x": {"utilization": 1.0},
        });
        let ids: Vec<String> = meters(&body).into_iter().map(|m| m.id).collect();
        assert_eq!(ids, ["five_hour", "seven_day", "seven_day_fable", "seven_day_sonnet", "seven_day_x"]);
    }

    #[test]
    fn scoped_weekly_limits_come_from_the_limits_list() {
        let body = json!({
            "five_hour": {"utilization": 14.0, "resets_at": null},
            "seven_day": {"utilization": 54.0, "resets_at": null},
            "seven_day_opus": null,
            "seven_day_sonnet": {"utilization": 5.0, "resets_at": null},
            "limits": [
                {"kind": "session", "percent": 14, "scope": null},
                {"kind": "weekly_all", "percent": 54, "scope": null},
                {"kind": "weekly_scoped", "percent": 48, "percent_precise": 47.9,
                 "resets_at": "2026-12-06T00:00:00+01:00",
                 "scope": {"model": {"id": null, "display_name": "Fable"}, "surface": null}},
                {"kind": "weekly_scoped", "percent": 6,
                 "scope": {"model": {"display_name": "Sonnet"}, "surface": null}},
            ],
        });
        let m = meters(&body);
        let ids: Vec<&str> = m.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, ["five_hour", "seven_day", "seven_day_fable", "seven_day_sonnet"]);
        assert_eq!((m[2].percent, m[2].label.as_str(), m[2].resets.is_some()), (Some(47.9), "Weekly Fable", true));
    }

    #[test]
    fn block() {
        // 10:20 and 12:00 share the 10:00-15:00 block; 16:10 opens a new one.
        let all = [(10.0 * H + 20.0 * 60_000.0, 5.0), (12.0 * H, 7.0), (16.0 * H + 10.0 * 60_000.0, 3.0)];
        assert_eq!(current_block(&all[..2], 13.0 * H), (12.0, Some(15.0 * H)));
        assert_eq!(current_block(&all[..2], 15.0 * H), (0.0, None));
        assert_eq!(current_block(&all, 17.0 * H), (3.0, Some(21.0 * H)));
        assert_eq!(current_block(&[], 17.0 * H), (0.0, None));
    }
}
