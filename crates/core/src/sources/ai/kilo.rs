//! Kilo Code: the Kilo Pass month and the credits left, with a pasted key or the sign-in its CLI keeps.
use super::*;

pub static SOURCE: Source = Source {
    id: "kilo",
    name: "Kilo Code",
    plan: true,
    color: 0xf8d774,
    colored: true,
    logo: "M0 0v24h24V0H0zm22.222 22.222H1.778V1.778h20.444v20.444zm-7.555-4.964h2.222v1.778h-2.794L12.89 17.83v-2.794h1.778v2.222zm4 0h-1.778v-2.222h-2.222v-1.778h2.793l1.207 1.207v2.793zm-7.556-2.591H9.333v-1.778h1.778v1.778zm-5.778-1.778h1.778v4h4v1.778H6.54L5.333 17.46V12.89zm13.334-3.556v1.778h-5.778V9.333h1.987V7.111h-1.987V5.333h2.558l1.206 1.207v2.793h2.014zm-11.556-2h2.222l1.778 1.778v2H9.333v-2H7.111v2H5.333V5.333h1.778v2zm4 0H9.333v-2h1.778v2z",
    auth: Auth::Key("https://app.kilo.ai/profile"),
    every: 60,
    fetch,
    account: key_end,
};

fn fetch(id: &str) -> Got {
    let kept = || json_file(&home().join(".local/share/kilo/auth.json"))?["kilo"]["access"].as_str().map(str::to_owned);
    let key = secret_get(id).or_else(|| (!own(id)).then(kept).flatten()).ok_or(Fail::NoKey)?;
    // {"0":{"json":null},"1":{"json":null}}, percent-encoded.
    let input = "%7B%220%22%3A%7B%22json%22%3Anull%7D%2C%221%22%3A%7B%22json%22%3Anull%7D%7D";
    meters(&bearer(&format!("https://app.kilo.ai/api/trpc/user.getCreditBlocks,kiloPass.getState?batch=1&input={input}"), &key)?)
}

fn meters(b: &Value) -> Got {
    let data = |i: usize| {
        let d = &b[i]["result"]["data"];
        if d["json"].is_object() { &d["json"] } else { d }
    };
    let pass = &data(1)["subscription"];
    let included = num(&pass["currentPeriodBaseCreditsUsd"]).map(|c| c + num(&pass["currentPeriodBonusCreditsUsd"]).unwrap_or(0.0));
    some([
        share(num(&pass["currentPeriodUsageUsd"]), included).map(|p| month(p, when(&pass["nextBillingAt"]))),
        num(&data(0)["totalBalance_mUsd"]).map(|v| balance(v / 1e6, "usd")),
    ])
}

#[cfg(test)]
mod tests {
    use super::super::tests::is;
    use super::*;

    #[test]
    fn pass_and_balance() {
        let b = json!([
            {"result": {"data": {"creditBlocks": [], "totalBalance_mUsd": 43250000}}},
            {"result": {"data": {"json": {"subscription": {"currentPeriodUsageUsd": 3.3, "currentPeriodBaseCreditsUsd": 11.0, "currentPeriodBonusCreditsUsd": 4.0, "nextBillingAt": "2027-01-17T09:20:00.000Z"}}}}}]);
        is(meters(&b), &[("month", 22.0), ("balance", 43.25)]);
    }
}
