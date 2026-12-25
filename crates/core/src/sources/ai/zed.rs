//! Zed: the plan's edit predictions, with the sign-in Zed keeps in Credential Manager.
use super::*;
use crate::secrets::cred_user;

pub static SOURCE: Source = Source {
    id: "zed",
    name: "Zed",
    plan: true,
    color: 0x4a8cff,
    colored: false,
    logo: "M2.25 1.5a.75.75 0 0 0-.75.75v16.5H0V2.25A2.25 2.25 0 0 1 2.25 0h20.095c1.002 0 1.504 1.212.795 1.92L10.764 14.298h3.486V12.75h1.5v1.922a1.125 1.125 0 0 1-1.125 1.125H9.264l-2.578 2.578h11.689V9h1.5v9.375a1.5 1.5 0 0 1-1.5 1.5H5.185L2.562 22.5H21.75a.75.75 0 0 0 .75-.75V5.25H24v16.5A2.25 2.25 0 0 1 21.75 24H1.655C.653 24 .151 22.788.86 22.08L13.19 9.75H9.75v1.5h-1.5V9.375A1.125 1.125 0 0 1 9.375 8.25h5.314l2.625-2.625H5.625V15h-1.5V5.625a1.5 1.5 0 0 1 1.5-1.5h13.19L21.438 1.5z",
    auth: Auth::App("Zed"),
    every: 60,
    fetch,
    account: none,
};

fn fetch(_id: &str) -> Got {
    let (user, token) = cred_user("zed:url=https://zed.dev").ok_or(Fail::SignedOut)?;
    meters(&get("https://cloud.zed.dev/client/users/me", &[("Authorization", &format!("{user} {token}"))])?)
}

fn meters(b: &Value) -> Got {
    let u = &b["plan"]["usage"]["edit_predictions"];
    // {"limited": n}, a number, or "unlimited" (nothing to show).
    let limit = num(&u["limit"]).or_else(|| num(&u["limit"]["limited"]));
    some([share(num(&u["used"]), limit).map(|p| pct("month_edits", "Edit predictions", p, when(&b["plan"]["subscription_period"]["ended_at"])))])
}

#[cfg(test)]
mod tests {
    use super::super::tests::is;
    use super::*;

    #[test]
    fn limited_or_not() {
        let b = |limit: Value| json!({"plan": {"usage": {"edit_predictions": {"used": 630, "limit": limit}}, "subscription_period": {"ended_at": "2027-01-01T00:00:00Z"}}});
        is(meters(&b(json!({"limited": 1800}))), &[("month_edits", 35.0)]);
        assert_eq!(meters(&b(json!("unlimited"))).err(), Some(Fail::Empty));
    }
}
