//! Gemini CLI's quota, with the sign-in it keeps. Google only serves Workspace, education and Code
//! Assist accounts there since June 2026: personal ones moved to Antigravity.
use super::*;

pub static SOURCE: Source = Source {
    id: "gemini",
    name: "Gemini",
    plan: true,
    color: 0x4285f4,
    colored: true,
    logo: "M20.616 10.835a14.147 14.147 0 01-4.45-3.001 14.111 14.111 0 01-3.678-6.452.503.503 0 00-.975 0 14.134 14.134 0 01-3.679 6.452 14.155 14.155 0 01-4.45 3.001c-.65.28-1.318.505-2.002.678a.502.502 0 000 .975c.684.172 1.35.397 2.002.677a14.147 14.147 0 014.45 3.001 14.112 14.112 0 013.679 6.453.502.502 0 00.975 0c.172-.685.397-1.351.677-2.003a14.145 14.145 0 013.001-4.45 14.113 14.113 0 016.453-3.678.503.503 0 000-.975 13.245 13.245 0 01-2.003-.678z",
    auth: Auth::App("Gemini CLI"),
    every: 60,
    fetch,
    account,
};

fn kept() -> Option<Value> {
    json_file(&home().join(".gemini/oauth_creds.json"))
}

fn account(_id: &str) -> Option<String> {
    who(jwt_claims(kept()?["id_token"].as_str()?)?["email"].as_str(), None)
}

fn fetch(_id: &str) -> Got {
    let c = kept().ok_or(Fail::SignedOut)?;
    let token = c["access_token"].as_str().ok_or(Fail::SignedOut)?;
    if when(&c["expiry_date"]).is_some_and(|t| t < now_ms() + 60_000.0) {
        return Err(Fail::Expired);
    }
    let auth = format!("Bearer {token}");
    let ask = |url: &str, body: Value| post(url, &[("Authorization", &auth)], &body);
    let load = ask(antigravity::LOAD, json!({ "metadata": { "ideType": "IDE_UNSPECIFIED", "platform": "PLATFORM_UNSPECIFIED", "pluginType": "GEMINI" } }))?;
    meters(&ask("https://cloudcode-pa.googleapis.com/v1internal:retrieveUserQuota", antigravity::project(&load))?)
}

/// One bucket per model: the four most used, once those that share a limit.
fn meters(q: &Value) -> Got {
    let all = q["buckets"].as_array().into_iter().flatten();
    let mut m: Vec<Meter> = all
        .filter_map(|b| {
            let id = b["modelId"].as_str()?;
            let resets = when(&b["resetTime"]);
            Some(pct(id, id, 100.0 - num(&b["remainingFraction"]).or(resets.map(|_| 0.0))? * 100.0, resets))
        })
        .collect();
    m.sort_by(|a, b| b.percent.partial_cmp(&a.percent).unwrap_or(std::cmp::Ordering::Equal));
    m.dedup_by(|a, b| a.id == b.id || (a.percent == b.percent && a.resets == b.resets));
    m.truncate(4);
    some(m.into_iter().map(Some))
}

#[cfg(test)]
mod tests {
    use super::super::tests::is;
    use super::*;

    #[test]
    fn a_shared_limit_once() {
        let b = |id: &str, left: f64| json!({"modelId": id, "remainingFraction": left, "resetTime": "2026-12-28T11:23:13Z"});
        is(meters(&json!({"buckets": [b("pro", 0.35), b("flash", 0.1), b("flash-lite", 0.1)]})), &[("flash", 90.0), ("pro", 65.0)]);
    }
}
