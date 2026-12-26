//! Command Code: its windows and the month's credits.
use super::*;

pub static SOURCE: Source = Source {
    id: "commandcode",
    name: "Command Code",
    plan: true,
    color: 0x22c55e,
    colored: false,
    logo: "M19.334 0a4.67 4.67 0 0 0-4.666 4.668v2H9.334v-2A4.67 4.67 0 0 0 4.668 0 4.67 4.67 0 0 0 0 4.668a4.67 4.67 0 0 0 4.668 4.665h2v5.334h-2A4.67 4.67 0 0 0 0 19.334 4.67 4.67 0 0 0 4.668 24a4.67 4.67 0 0 0 4.666-4.666v-2h5.334v2A4.67 4.67 0 0 0 19.334 24 4.67 4.67 0 0 0 24 19.334a4.67 4.67 0 0 0-4.666-4.667h-2V9.333h2A4.67 4.67 0 0 0 24 4.668 4.673 4.673 0 0 0 19.334 0m-2 6.666v-2c0-1.107.893-2 2-2s2 .893 2 2-.893 2-2 2zm-12.668 0c-1.107 0-2-.893-2-2s.893-2 2-2 2 .893 2 2v2zm4.666 8V9.334h5.334v5.334zm10.002 6.667c-1.107 0-2-.893-2-2v-2h2c1.107 0 2 .892 2 2 0 1.107-.893 2-2 2m-14.668 0c-1.107 0-2-.893-2-2 0-1.108.893-2 2-2h2v2c0 1.107-.893 2-2 2",
    auth: Auth::Key("https://commandcode.ai/settings"),
    every: 60,
    fetch,
    account: key_end,
};

fn fetch(id: &str) -> Got {
    meters(&bearer("https://api.commandcode.ai/alpha/billing/credits", &key(id)?)?)
}

fn meters(b: &Value) -> Got {
    let c = &b["credits"];
    let w = if b["windowLimits"].is_object() { &b["windowLimits"] } else { &c["windowLimits"] };
    let of = |k: &str| Some((share(num(&w[k]["used"]), num(&w[k]["cap"]))?, when(&w[k]["resetAt"])));
    let left = num(&c["monthlyCredits"]);
    some([
        of("fiveHour").map(|(p, r)| hours5(p, r)),
        of("weekly").map(|(p, r)| week(p, r)),
        share(left, num(&c["monthlyCreditsGranted"])).map(|p| month(100.0 - p, None)).or_else(|| left.map(|v| amount("credits", "Credits", v, None))),
    ])
}

#[cfg(test)]
mod tests {
    use super::super::tests::is;
    use super::*;

    #[test]
    fn windows_and_credits() {
        is(meters(&json!({"credits": {"monthlyCredits": 17.35}, "windowLimits": {"fiveHour": {"used": 3, "cap": 8, "resetAt": 0}}})), &[("five_hour", 37.5), ("credits", 17.35)]);
    }
}
