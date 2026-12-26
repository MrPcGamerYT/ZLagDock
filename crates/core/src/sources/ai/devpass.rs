//! LLM Gateway's DevPass: the plan's credits and its week of premium models; without a plan, what the
//! key has spent.
use super::*;

pub static SOURCE: Source = Source {
    id: "devpass",
    name: "DevPass",
    plan: true,
    color: 0x4f83ff,
    colored: false,
    logo: "M5 3h6a9 9 0 0 1 0 18H5V3zm3 3v12h3a6 6 0 0 0 0-12H8z",
    auth: Auth::Key("https://llmgateway.io/dashboard"),
    every: 60,
    fetch,
    account: key_end,
};

fn fetch(id: &str) -> Got {
    meters(&bearer("https://api.llmgateway.io/v1/key", &key(id)?)?)
}

fn meters(b: &Value) -> Got {
    let d = &b["data"];
    if d["devPlan"] == "none" {
        return some([num(&d["usage"]).map(|v| amount("cost_total", "Spent", v, Some("usd")))]);
    }
    some([
        share(num(&d["devPlanCreditsUsed"]), num(&d["devPlanCreditsLimit"])).map(|p| month(p, None)),
        share(num(&d["devPlanPremiumCreditsUsed"]), num(&d["devPlanPremiumWeeklyLimit"])).map(|p| week(p, when(&d["devPlanPremiumWeekResetsAt"]))),
    ])
}

#[cfg(test)]
mod tests {
    use super::super::tests::is;
    use super::*;

    #[test]
    fn plan_or_pay_as_you_go() {
        is(meters(&json!({"data": {"devPlan": "pro", "devPlanCreditsUsed": "25.5", "devPlanCreditsLimit": "100", "devPlanPremiumCreditsUsed": "1", "devPlanPremiumWeeklyLimit": "10"}})), &[("month", 25.5), ("seven_day", 10.0)]);
        is(meters(&json!({"data": {"devPlan": "none", "usage": "3.2"}})), &[("cost_total", 3.2)]);
    }
}
