//! Vercel's AI Gateway: the Token Pass' window, and the balance.
use super::*;

pub static SOURCE: Source = Source {
    id: "vercel",
    name: "Vercel AI Gateway",
    plan: false,
    color: 0xa1a1aa,
    colored: false,
    logo: "M12 0l12 20.785H0L12 0z",
    auth: Auth::Key("https://vercel.com/d?to=%2F%5Bteam%5D%2F%7E%2Fai%2Fapi-keys"),
    every: 60,
    fetch,
    account: key_end,
};

fn fetch(id: &str) -> Got {
    meters(&bearer("https://ai-gateway.vercel.sh/v1/credits", &key(id)?)?)
}

fn meters(b: &Value) -> Got {
    let w = &b["token_pass"]["window"];
    some([share(num(&w["used"]), num(&w["limit"])).map(|p| pct("plan", "Plan", p, when(&w["resets_at"]))), num(&b["balance"]).map(|v| balance(v, "usd"))])
}

#[cfg(test)]
mod tests {
    use super::super::tests::is;
    use super::*;

    #[test]
    fn pass_and_balance() {
        is(meters(&json!({"balance": "61.15", "total_used": "8.85"})), &[("balance", 61.15)]);
        is(meters(&json!({"balance": "0", "token_pass": {"window": {"limit": "80", "used": "52"}}})), &[("plan", 65.0), ("balance", 0.0)]);
    }
}
