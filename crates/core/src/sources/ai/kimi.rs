//! Kimi Code's plan.
use super::*;

pub static SOURCE: Source = Source {
    id: "kimi",
    name: "Kimi",
    plan: true,
    color: 0x1783ff,
    colored: false,
    logo: "M21.846 0a1.923 1.923 0 110 3.846H20.15a.226.226 0 01-.227-.226V1.923C19.923.861 20.784 0 21.846 0zM11.065 11.199l7.257-7.2c.137-.136.06-.41-.116-.41H14.3a.164.164 0 00-.117.051l-7.82 7.756c-.122.12-.302.013-.302-.179V3.82c0-.127-.083-.23-.185-.23H3.186c-.103 0-.186.103-.186.23V19.77c0 .128.083.23.186.23h2.69c.103 0 .186-.102.186-.23v-3.25c0-.069.025-.135.069-.178l2.424-2.406a.158.158 0 01.205-.023l6.484 4.772a7.677 7.677 0 003.453 1.283c.108.012.2-.095.2-.23v-3.06c0-.117-.07-.212-.164-.227a5.028 5.028 0 01-2.027-.807l-5.613-4.064c-.117-.078-.132-.279-.028-.381z",
    auth: Auth::Key("https://www.kimi.com/code/console"),
    every: 60,
    fetch,
    account: key_end,
};

fn fetch(id: &str) -> Got {
    meters(&bearer("https://api.kimi.com/coding/v1/usages", &key(id)?)?)
}

fn meters(b: &Value) -> Got {
    let of = |k: &str| {
        let w = &b["usages"][k];
        Some((num(&w["used_ratio"])? * 100.0, when(&w["reset_time"])))
    };
    // Its older shape: the week in `usage`, the 5 h in `limits` (numbers as text).
    let old = |w: &Value| {
        let limit = num(&w["limit"]);
        let used = num(&w["used"]).or_else(|| Some(limit? - num(&w["remaining"])?));
        Some((share(used, limit)?, when(&w["resetTime"])))
    };
    some([
        of("limit_5h").or_else(|| old(&b["limits"][0]["detail"])).map(|(p, r)| hours5(p, r)),
        of("limit_7d").or_else(|| old(&b["usage"])).map(|(p, r)| week(p, r)),
        of("limit_month_total").map(|(p, r)| month(p, r)),
    ])
}

#[cfg(test)]
mod tests {
    use super::super::tests::is;
    use super::*;

    #[test]
    fn both_shapes() {
        is(meters(&json!({"usages": {"limit_5h": {"used_ratio": 0.18, "reset_time": "2026-12-23T10:00:00Z"}, "limit_7d": {"used_ratio": 0.64}}})), &[("five_hour", 18.0), ("seven_day", 64.0)]);
        is(meters(&json!({"usage": {"limit": "100", "remaining": "70"}, "limits": [{"window": {"duration": 300}, "detail": {"limit": "40", "used": "14"}}]})), &[("five_hour", 35.0), ("seven_day", 30.0)]);
    }
}
