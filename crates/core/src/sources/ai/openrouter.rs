//! OpenRouter: the key's limit, if it has one, the credits left and the month's spend.
use super::*;

pub static SOURCE: Source = Source {
    id: "openrouter",
    name: "OpenRouter",
    plan: false,
    color: 0x8183ff,
    colored: false,
    logo: "M18.654 3.87a5.087 5.087 0 110 10.174L23.7 19.09c.64.641.187 1.737-.72 1.737H8.48a8.479 8.479 0 010-16.958h10.175zM8.479 7.26a5.087 5.087 0 100 10.176 5.087 5.087 0 000-10.175z",
    auth: Auth::Key("https://openrouter.ai/settings/keys"),
    every: 60,
    fetch,
    account: key_end,
};

fn fetch(id: &str) -> Got {
    let key = key(id)?;
    // The account's credits: not every key may ask.
    let account = bearer("https://openrouter.ai/api/v1/credits", &key).unwrap_or_default();
    meters(&bearer("https://openrouter.ai/api/v1/key", &key)?["data"], &account["data"])
}

fn meters(k: &Value, account: &Value) -> Got {
    let limit = num(&k["limit"]);
    some([
        share(limit.zip(num(&k["limit_remaining"])).map(|(l, r)| l - r), limit).map(|p| pct("key_limit", "Key limit", p, None)),
        num(&account["total_credits"]).zip(num(&account["total_usage"])).map(|(c, u)| balance(c - u, "usd")),
        num(&k["usage_monthly"]).map(spent),
    ])
}

#[cfg(test)]
mod tests {
    use super::super::tests::is;
    use super::*;

    #[test]
    fn limit_balance_and_spend() {
        is(meters(&json!({"limit": 32, "limit_remaining": 20.8, "usage_monthly": 6.15}), &json!({"total_credits": 75, "total_usage": 28.4})), &[("key_limit", 35.0), ("balance", 46.6), ("cost_month", 6.15)]);
        is(meters(&json!({"limit": null, "usage_monthly": 1}), &Value::Null), &[("cost_month", 1.0)]);
    }
}
