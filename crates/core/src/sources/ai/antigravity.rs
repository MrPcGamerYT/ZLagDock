//! Antigravity's quota, with the Google sign-in its command line (`agy`) keeps in a file, or the app
//! in Credential Manager. `agy usage` says it, on a copy of that sign-in. Without `agy`, Google's
//! Cloud Code quota API, while the sign-in's token lasts (an hour).
use super::*;

pub static SOURCE: Source = Source {
    id: "antigravity",
    name: "Antigravity",
    plan: true,
    color: 0x3186ff,
    colored: true,
    logo: "M21.751 22.607c1.34 1.005 3.35.335 1.508-1.508C17.73 15.74 18.904 1 12.037 1 5.17 1 6.342 15.74.815 21.1c-2.01 2.009.167 2.511 1.507 1.506 5.192-3.517 4.857-9.714 9.715-9.714 4.857 0 4.522 6.197 9.714 9.715z",
    auth: Auth::Cli(&CLI),
    every: 300,
    fetch,
    account,
};

static CLI: login::Cli = login::Cli {
    app: "Antigravity CLI",
    exe: "agy",
    winget: "Google.AntigravityCLI",
    login: &["acp", "--login"],
    logout: &["logout"],
    // It has no folder of its own to set: an account's is a whole home.
    home: ("USERPROFILE", ""),
    // As in a remote session: it prints a link whose page gives a code, instead of waiting for a
    // browser of its own, and keeps the sign-in in its file.
    env: &[("SSH_CONNECTION", "127.0.0.1 0 127.0.0.1 0"), ("AGY_CLI_FORCE_FILE_TOKEN_STORAGE", "1"), ("AGY_CLI_DISABLE_AUTO_UPDATE", "true")],
    hosts: &["accounts.google.com"],
    opens: false,
    paste: true,
};

/// Where `agy` keeps its sign-in, in its home.
const TOKEN: &str = ".gemini/antigravity-cli/antigravity-oauth-token";

fn kept(id: &str) -> Option<Value> {
    let app = || serde_json::from_str(&cred_read("gemini:antigravity")?).ok();
    json_file(&CLI.home(id).join(TOKEN)).or_else(|| (!own(id)).then(app).flatten())
}

fn account(id: &str) -> Option<String> {
    who(kept(id)?["id_token_email"].as_str(), None)
}

fn fetch(id: &str) -> Got {
    let kept = kept(id).ok_or(Fail::SignedOut)?;
    if CLI.installed() {
        return meters(&usage(id, &kept).ok_or(Fail::Expired)?["command"]["data"]["groups"]);
    }
    let token = kept["token"]["access_token"].as_str().filter(|_| when(&kept["token"]["expiry"]).is_none_or(|t| t > now_ms() + 60_000.0));
    api(token.ok_or(Fail::Expired)?)
}

/// What `agy usage` says of the sign-in `kept`, in a home of its own for as long as it runs: in the
/// real one it could renew it, or change it for the account in Credential Manager.
fn usage(id: &str, kept: &Value) -> Option<Value> {
    let home = std::env::temp_dir().join(format!("Z LAG Dock-agy-{}-{}", std::process::id(), id.replace('#', "-")));
    let file = home.join(TOKEN);
    let said = std::fs::create_dir_all(file.parent()?)
        .and_then(|()| std::fs::write(&file, kept.to_string()))
        .ok()
        .and_then(|()| CLI.ask_in(&home, &["usage", "--json"], Duration::from_secs(30)));
    _ = std::fs::remove_dir_all(&home);
    serde_json::from_str(&said?).ok()
}

fn api(token: &str) -> Got {
    let auth = format!("Bearer {token}");
    let ask = |url: &str, body: Value| post(url, &[("Authorization", &auth), ("User-Agent", "antigravity/hub/2.9.1 windows/amd64")], &body);
    let body = project(&ask(LOAD, json!({ "metadata": { "ideType": "ANTIGRAVITY", "platform": "PLATFORM_UNSPECIFIED", "pluginType": "GEMINI" } }))?);
    let mut m = meters(&ask("https://daily-cloudcode-pa.googleapis.com/v1internal:retrieveUserQuotaSummary", body)?["groups"])?;
    // Google lists the models that client version has: with newer ones, no Gemini. Said, without a number.
    if !m.iter().any(|m| m.label.contains("Gemini")) {
        m.push(Meter { id: "group_gemini".into(), label: "Gemini".into(), percent: None, value: None, unit: None, resets: None });
    }
    Ok(m)
}

// Gemini CLI's too (gemini.rs).
pub(super) const LOAD: &str = "https://cloudcode-pa.googleapis.com/v1internal:loadCodeAssist";

/// What the quota is asked with: the account's project, from [`LOAD`]'s answer.
pub(super) fn project(load: &Value) -> Value {
    let p = &load["cloudaicompanionProject"];
    p.as_str().or(p["id"].as_str()).map_or(json!({}), |id| json!({ "project": id }))
}

/// The limits each group of models shares ("Gemini Models", "Claude and GPT models"): its 5 h and
/// its week, from the API or, with other names, from `agy usage --json`.
fn meters(groups: &Value) -> Got {
    let mut out = vec![];
    for g in groups.as_array().into_iter().flatten() {
        let name = g["displayName"].as_str().or(g["name"].as_str()).unwrap_or("");
        let name = name.trim_end_matches(" Models").trim_end_matches(" models").replace(" and ", "/");
        let buckets = g["buckets"].as_array().map_or(&[][..], Vec::as_slice);
        let mut of: Vec<Meter> = buckets.iter().filter_map(|b| bucket(b, &name)).collect();
        of.sort_by_key(|m| !m.id.starts_with("five_hour"));
        out.extend(of.into_iter().map(Some));
    }
    some(out)
}

fn bucket(b: &Value, group: &str) -> Option<Meter> {
    if b["disabled"] == true {
        return None;
    }
    // Its epoch 0: a window that hasn't started.
    let resets = when(&b["resetTime"]).or_else(|| when(&b["reset_time"])).filter(|t| *t > 0.0);
    let left = [&b["remainingFraction"], &b["remaining"]["remainingFraction"], &b["remaining"]["value"], &b["remaining_fraction"]].into_iter().find_map(num);
    // Google leaves zeros out: with a reset and nothing said, nothing is left.
    let used = 100.0 - left.or(resets.map(|_| 0.0))? * 100.0;
    let key = group.to_lowercase();
    Some(match b["window"].as_str() {
        Some("weekly") => pct(&format!("seven_day_{key}"), &format!("Weekly {group}"), used, resets),
        Some("5h") => pct(&format!("five_hour_{key}"), &format!("5h {group}"), used, resets),
        _ => {
            let what = b["displayName"].as_str().or(b["name"].as_str()).unwrap_or("");
            pct(b["bucketId"].as_str().or(b["id"].as_str()).unwrap_or(what), &format!("{group} · {what}"), used, resets)
        }
    })
}

#[cfg(test)]
mod tests {
    use super::super::tests::is;
    use super::*;

    #[test]
    fn groups_from_the_api_and_from_agy() {
        // As the API says it (Dec 2026).
        let q = json!([
            {"displayName": "Gemini Models", "buckets": [{"bucketId": "gemini-weekly", "displayName": "Weekly Limit Remaining", "window": "weekly", "resetTime": "2026-12-28T11:23:13Z", "remainingFraction": 0.25}]},
            {"displayName": "Claude and GPT models", "buckets": [
                {"bucketId": "3p-weekly", "window": "weekly", "remainingFraction": 1},
                {"bucketId": "3p-5h", "window": "5h", "resetTime": "2026-12-23T18:00:00Z"},
                {"bucketId": "off", "window": "5h", "disabled": true, "remainingFraction": 1}]}]);
        is(meters(&q), &[("seven_day_gemini", 75.0), ("five_hour_claude/gpt", 100.0), ("seven_day_claude/gpt", 0.0)]);
        let labels: Vec<_> = meters(&q).unwrap().into_iter().map(|m| m.label).collect();
        assert_eq!(labels, ["Weekly Gemini", "5h Claude/GPT", "Weekly Claude/GPT"]);
        let v = json!([{"name": "Gemini Models", "buckets": [{"id": "gemini-weekly", "name": "Weekly Limit Remaining", "window": "weekly", "remaining_fraction": 0.9, "reset_time": "1970-01-01T00:00:00Z"}]}]);
        assert_eq!(meters(&v).unwrap()[0].resets, None);
        is(meters(&v), &[("seven_day_gemini", 10.0)]);
        let q = json!([{"displayName": "Gemini Models", "buckets": [{"window": "weekly", "disabled": true}]},
            {"displayName": "Claude and GPT models", "buckets": [{"window": "5h", "remaining": {"case": "remainingFraction", "value": 0.62}}]}]);
        assert_eq!(meters(&q).unwrap().iter().map(|m| m.percent.map(f64::round)).collect::<Vec<_>>(), [Some(38.0)]);
        assert_eq!(meters(&json!([])).err(), Some(Fail::Empty));
    }

    /// `agy` as fetch() runs it, with an invented sign-in: nothing of the user's changes.
    #[test]
    #[ignore = "runs agy"]
    fn agy_never_touches_the_real_sign_in() {
        let real = || (std::fs::read(home().join(TOKEN)).ok(), cred_read("gemini:antigravity"));
        let before = real();
        let said = usage("antigravity#test", &json!({ "token": { "access_token": "x", "token_type": "Bearer", "refresh_token": "x", "expiry": "2020-01-01T00:00:00Z" }, "auth_method": "consumer" }));
        assert!(said.is_none_or(|s| s["command"]["data"]["groups"].as_array().is_none_or(Vec::is_empty)), "it answered with another account");
        assert!(before == real(), "it changed the sign-in");
        assert!(!std::env::temp_dir().join(format!("Z LAG Dock-agy-{}-antigravity-test", std::process::id())).exists());
    }
}
