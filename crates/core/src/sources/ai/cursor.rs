//! Cursor's plan: the token the Cursor app keeps in state.vscdb, sent as the session cookie
//! cursor.com's dashboard uses.
use super::*;

pub static SOURCE: Source = Source {
    id: "cursor",
    name: "Cursor",
    plan: true,
    color: 0xa78bfa,
    colored: false,
    logo: "M22.106 5.68L12.5.135a.998.998 0 00-.998 0L1.893 5.68a.84.84 0 00-.419.726v11.186c0 .3.16.577.42.727l9.607 5.547a.999.999 0 00.998 0l9.608-5.547a.84.84 0 00.42-.727V6.407a.84.84 0 00-.42-.726zm-.603 1.176L12.228 22.92c-.063.108-.228.064-.228-.061V12.34a.59.59 0 00-.295-.51l-9.11-5.26c-.107-.062-.063-.228.062-.228h18.55c.264 0 .428.286.296.514z",
    auth: Auth::App("Cursor"),
    every: 60,
    fetch,
    account,
};

/// What the app keeps of its sign-in as `key`.
fn kept(key: &str) -> Option<String> {
    let v = vscdb_get(&appdata().join(r"Cursor\User\globalStorage\state.vscdb"), &format!("cursorAuth/{key}"))?;
    Some(v.trim_matches('"').to_owned())
}

fn account(_id: &str) -> Option<String> {
    kept("accessToken")?;
    who(kept("cachedEmail").as_deref(), kept("stripeMembershipType").as_deref())
}

fn fetch(_id: &str) -> Got {
    let token = kept("accessToken").ok_or(Fail::SignedOut)?;
    let token = token.as_str();
    let claims = jwt_claims(token).ok_or(Fail::SignedOut)?;
    if claims["exp"].as_f64().is_some_and(|e| e * 1000.0 < now_ms() + 60_000.0) {
        return Err(Fail::Expired);
    }
    // `sub` is "auth0|user_…": the cookie wants the last part.
    let user = claims["sub"].as_str().and_then(|s| s.rsplit('|').next()).ok_or(Fail::SignedOut)?;
    let cookie = format!("WorkosCursorSessionToken={user}%3A%3A{token}");
    meters(&get("https://cursor.com/api/usage-summary", &[("Cookie", &cookie)])?)
}

/// The "Total" headline (`totalPercentUsed`, else used / limit in cents), then Auto and API; all
/// reset at the end of the billing cycle. Percent fields are already 0–100.
fn meters(body: &Value) -> Got {
    let resets = when(&body["billingCycleEnd"]);
    let plan = &body["individualUsage"]["plan"];
    let all = [
        ("cursor_plan", "Plan", num(&plan["totalPercentUsed"]).or_else(|| share(num(&plan["used"]), num(&plan["limit"])))),
        ("cursor_auto", "Auto", num(&plan["autoPercentUsed"])),
        ("cursor_api", "API", num(&plan["apiPercentUsed"])),
    ];
    some(all.map(|(id, label, v)| Some(pct(id, label, v?, resets))))
}

#[cfg(test)]
mod tests {
    use super::super::tests::is;
    use super::*;
    use base64::Engine;

    #[test]
    fn plan_auto_and_the_token() {
        let m = json!({"billingCycleEnd": "2027-01-14T10:40:00.000Z", "individualUsage": {"plan": {"used": 693, "limit": 2100, "autoPercentUsed": 7.25}}});
        assert!(meters(&m).unwrap()[0].resets.is_some());
        is(meters(&m), &[("cursor_plan", 33.0), ("cursor_auto", 7.25)]);
        let jwt = format!("x.{}.y", base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(r#"{"sub":"auth0|user_1","exp":1}"#));
        assert_eq!(jwt_claims(&jwt).unwrap()["sub"], "auth0|user_1");
    }
}
