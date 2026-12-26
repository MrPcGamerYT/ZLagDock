//! Chutes: the plan's rolling window and its month.
use super::*;

pub static SOURCE: Source = Source {
    id: "chutes",
    name: "Chutes",
    plan: true,
    color: 0x63d297,
    colored: false,
    logo: "M14.713 19.436c-0.342 0.558-1.067 0.663-1.534 0.22l-2.079-1.964c-0.468-0.442-0.461-1.224 0.015-1.656l2.095-1.902c2.329-2.115 5.397-2.939 8.318-2.235l1.576 0.38c0.056 0.013 0.109 0.042 0.152 0.083 0.228 0.216 0.1 0.619-0.203 0.642l-0.034 0.002c-2.884 0.216-5.529 1.9-7.157 4.556zM5.921 18.235c-0.435 0.482-1.169 0.438-1.55-0.094L0.212 12.343c-0.38-0.529-0.233-1.294 0.31-1.622l8.293-4.996c2.644-1.593 5.791-1.762 8.53-0.458l6.016 2.866c0.093 0.044 0.174 0.112 0.237 0.2 0.331 0.461-0.024 1.121-0.563 1.046l-3.584-0.491c-2.861-0.392-5.742 0.712-7.793 2.986z",
    auth: Auth::Key("https://chutes.ai/app/api"),
    every: 60,
    fetch,
    account: key_end,
};

fn fetch(id: &str) -> Got {
    meters(&bearer("https://api.chutes.ai/users/me/subscription_usage", &key(id)?)?)
}

/// Its fields go by several names.
fn meters(b: &Value) -> Got {
    let window = |keys: &[&str]| {
        let w = keys.iter().map(|k| &b[*k]).find(|w| w.is_object())?;
        let any = |keys: &[&str]| keys.iter().find_map(|k| num(&w[*k]));
        let limit = any(&["limit", "cap", "quota"]);
        let used = any(&["used", "usage", "requests"]).or_else(|| Some(limit? - num(&w["remaining"])?));
        Some((share(used, limit)?, when(&w["resets_at"]).or_else(|| when(&w["reset_at"]))))
    };
    some([window(&["rolling_window", "four_hour", "rolling"]).map(|(p, r)| pct("four_hour", "4h", p, r)), window(&["monthly", "month", "billing_period"]).map(|(p, r)| month(p, r))])
}

#[cfg(test)]
mod tests {
    use super::super::tests::is;
    use super::*;

    #[test]
    fn rolling_and_month() {
        is(meters(&json!({"monthly": {"used": 336, "limit": 800, "resets_at": "2027-01-09T06:30:00Z"}, "rolling_window": {"requests": 27, "limit": 90}})), &[("four_hour", 30.0), ("month", 42.0)]);
    }
}
