//! Grok: SuperGrok's credits, with the sign-in Grok Build (`grok`) keeps.
use super::*;

pub static SOURCE: Source = Source {
    id: "grok",
    name: "Grok",
    plan: true,
    color: 0xa1a1aa,
    colored: false,
    logo: "M9.27 15.29l7.978-5.897c.391-.29.95-.177 1.137.272.98 2.369.542 5.215-1.41 7.169-1.951 1.954-4.667 2.382-7.149 1.406l-2.711 1.257c3.889 2.661 8.611 2.003 11.562-.953 2.341-2.344 3.066-5.539 2.388-8.42l.006.007c-.983-4.232.242-5.924 2.75-9.383.06-.082.12-.164.179-.248l-3.301 3.305v-.01L9.267 15.292M7.623 16.723c-2.792-2.67-2.31-6.801.071-9.184 1.761-1.763 4.647-2.483 7.166-1.425l2.705-1.25a7.808 7.808 0 00-1.829-1A8.975 8.975 0 005.984 5.83c-2.533 2.536-3.33 6.436-1.962 9.764 1.022 2.487-.653 4.246-2.34 6.022-.599.63-1.199 1.259-1.682 1.925l7.62-6.815",
    auth: Auth::Cli(&CLI),
    every: 60,
    fetch,
    account,
};

static CLI: login::Cli = login::Cli {
    app: "Grok Build",
    exe: "grok",
    winget: "xAI.GrokBuild",
    login: &["login"],
    logout: &["logout"],
    home: ("GROK_HOME", ".grok"),
    env: &[],
    hosts: &["auth.x.ai", "accounts.x.ai"],
    opens: true,
    paste: false,
};

fn file(id: &str) -> PathBuf {
    CLI.home(id).join("auth.json")
}

const ACCOUNT: &str = "https://auth.x.ai::";

/// One entry per way to sign in: the account's ("https://auth.x.ai::<client>") before an API key's.
fn entry(all: &Value) -> Option<&Value> {
    let all = all.as_object()?;
    all.iter().find(|(k, _)| k.starts_with(ACCOUNT)).or_else(|| all.iter().next()).map(|e| e.1)
}

fn account(id: &str) -> Option<String> {
    who(entry(&json_file(&file(id))?)?["email"].as_str(), None)
}

/// An account of Z LAG Dock's own, renewed as Grok Build does its.
fn renewed(all: &mut Value) -> Option<()> {
    let (k, e) = all.as_object_mut()?.iter_mut().find(|(k, _)| k.starts_with(ACCOUNT))?;
    let r = refresh("https://auth.x.ai/oauth2/token", k.strip_prefix(ACCOUNT)?, e["refresh_token"].as_str()?)?;
    e["key"] = Value::from(r["access_token"].as_str()?);
    if let Some(t) = r["refresh_token"].as_str() {
        e["refresh_token"] = Value::from(t);
    }
    e["expires_at"] = Value::from(rfc3339(ends(&r)));
    Some(())
}

fn fetch(id: &str) -> Got {
    let stale = |all: &Value| entry(all).and_then(|e| when(&e["expires_at"])).is_some_and(|t| t < now_ms());
    let mut all = json_file(&file(id)).ok_or(Fail::SignedOut)?;
    if stale(&all) {
        if !own(id) {
            return Err(Fail::Expired);
        }
        all = renew(&file(id), stale, renewed)?;
    }
    let token = entry(&all).and_then(|e| e["key"].as_str()).ok_or(Fail::SignedOut)?;
    let auth = format!("Bearer {token}");
    meters(&get("https://cli-chat-proxy.grok.com/v1/billing?format=credits", &[("Authorization", &auth), ("x-xai-token-auth", "xai-grok-cli")])?)
}

fn meters(b: &Value) -> Got {
    let c = &b["config"];
    let (from, to) = (when(&c["currentPeriod"]["start"]), when(&c["currentPeriod"]["end"]).or_else(|| when(&c["billingPeriodEnd"])));
    let weekly = from.zip(to).is_some_and(|(a, b)| b - a <= 8.0 * DAY);
    some([
        num(&c["creditUsagePercent"]).map(|p| if weekly { week(p, to) } else { month(p, to) }),
        // In cents.
        num(&c["prepaidBalance"]["val"]).filter(|v| *v > 0.0).map(|v| balance(v / 100.0, "usd")),
    ])
}

#[cfg(test)]
mod tests {
    use super::super::tests::is;
    use super::*;

    #[test]
    fn a_week_or_a_month() {
        let b = |end: &str| json!({"config": {"creditUsagePercent": 37, "currentPeriod": {"start": "2026-12-01T00:00:00Z", "end": end}, "prepaidBalance": {"val": 815}}});
        is(meters(&b("2026-12-08T00:00:00Z")), &[("seven_day", 37.0), ("balance", 8.15)]);
        is(meters(&b("2027-01-01T00:00:00Z")), &[("month", 37.0), ("balance", 8.15)]);
    }
}
