//! OpenCode Go: its windows, with a pasted key or the one OpenCode keeps.
use super::*;

pub static SOURCE: Source = Source {
    id: "opencode_go",
    name: "OpenCode Go",
    plan: true,
    color: 0xc4b5a0,
    colored: false,
    logo: "M16 6H8v12h8V6zm4 16H4V2h16v20z",
    auth: Auth::Key("https://opencode.ai/auth"),
    every: 60,
    fetch,
    account: key_end,
};

fn fetch(id: &str) -> Got {
    let kept = || json_file(&home().join(".local/share/opencode/auth.json"))?["opencode-go"]["key"].as_str().map(str::to_owned);
    let key = secret_get(id).or_else(|| (!own(id)).then(kept).flatten()).ok_or(Fail::NoKey)?;
    meters(&bearer("https://opencode.ai/zen/go/v1/usage", &key)?, now_ms())
}

fn meters(b: &Value, now: f64) -> Got {
    let of = |k: &str| {
        let w = &b["usage"][k];
        let used = num(&w["usagePercent"]).or_else(|| num(&w["percent"])).or_else(|| share(num(&w["used"]), num(&w["limit"])))?;
        Some((used, when(&w["resetAt"]).or_else(|| when(&w["resetsAt"])).or_else(|| Some(now + num(&w["resetInSec"])? * 1000.0))))
    };
    some([of("rolling").map(|(p, r)| hours5(p, r)), of("weekly").map(|(p, r)| week(p, r)), of("monthly").map(|(p, r)| month(p, r))])
}

#[cfg(test)]
mod tests {
    use super::super::tests::is;
    use super::*;

    #[test]
    fn three_windows() {
        let b = json!({"usage": {"rolling": {"usagePercent": 0.7, "resetInSec": 90}, "weekly": {"usagePercent": 46}, "monthly": {"used": 9, "limit": 25}}});
        assert_eq!(meters(&b, 1000.0).unwrap()[0].resets, Some(91_000.0));
        is(meters(&b, 0.0), &[("five_hour", 0.7), ("seven_day", 46.0), ("month", 36.0)]);
    }
}
