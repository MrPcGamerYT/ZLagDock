//! Neuralwatt: the energy its plan includes, and the credits left.
use super::*;

pub static SOURCE: Source = Source {
    id: "neuralwatt",
    name: "Neuralwatt",
    plan: true,
    color: 0xfacc15,
    colored: true,
    logo: "M13.5 1.5L4.5 14.25h5.25l-2.25 8.25l10.5-14.25h-5.25z",
    auth: Auth::Key("https://portal.neuralwatt.com"),
    every: 60,
    fetch,
    account: key_end,
};

fn fetch(id: &str) -> Got {
    meters(&bearer("https://api.neuralwatt.com/v1/quota", &key(id)?)?)
}

fn meters(b: &Value) -> Got {
    let s = &b["subscription"];
    some([
        share(num(&s["kwh_used"]), num(&s["kwh_included"])).map(|p| pct("month_energy", "Energy", p, when(&s["current_period_end"]))),
        num(&b["balance"]["credits_remaining_usd"]).map(|v| balance(v, "usd")),
    ])
}

#[cfg(test)]
mod tests {
    use super::super::tests::is;
    use super::*;

    #[test]
    fn energy_and_balance() {
        is(meters(&json!({"balance": {"credits_remaining_usd": 23.4}, "subscription": {"kwh_included": 16, "kwh_used": 6}})), &[("month_energy", 37.5), ("balance", 23.4)]);
    }
}
