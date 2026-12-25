//! MiniMax's token plan, and the same from its site in China.
use super::*;

const LOGO: &str = "M16.278 2c1.156 0 2.093.927 2.093 2.07v12.501a.74.74 0 00.744.709.74.74 0 00.743-.709V9.099a2.06 2.06 0 012.071-2.049A2.06 2.06 0 0124 9.1v6.561a.649.649 0 01-.652.645.649.649 0 01-.653-.645V9.1a.762.762 0 00-.766-.758.762.762 0 00-.766.758v7.472a2.037 2.037 0 01-2.048 2.026 2.037 2.037 0 01-2.048-2.026v-12.5a.785.785 0 00-.788-.753.785.785 0 00-.789.752l-.001 15.904A2.037 2.037 0 0113.441 22a2.037 2.037 0 01-2.048-2.026V18.04c0-.356.292-.645.652-.645.36 0 .652.289.652.645v1.934c0 .263.142.506.372.638.23.131.514.131.744 0a.734.734 0 00.372-.638V4.07c0-1.143.937-2.07 2.093-2.07zm-5.674 0c1.156 0 2.093.927 2.093 2.07v11.523a.648.648 0 01-.652.645.648.648 0 01-.652-.645V4.07a.785.785 0 00-.789-.78.785.785 0 00-.789.78v14.013a2.06 2.06 0 01-2.07 2.048 2.06 2.06 0 01-2.071-2.048V9.1a.762.762 0 00-.766-.758.762.762 0 00-.766.758v3.8a2.06 2.06 0 01-2.071 2.049A2.06 2.06 0 010 12.9v-1.378c0-.357.292-.646.652-.646.36 0 .653.29.653.646V12.9c0 .418.343.757.766.757s.766-.339.766-.757V9.099a2.06 2.06 0 012.07-2.048 2.06 2.06 0 012.071 2.048v8.984c0 .419.343.758.767.758.423 0 .766-.339.766-.758V4.07c0-1.143.937-2.07 2.093-2.07z";

pub static SOURCE: Source = Source {
    id: "minimax",
    name: "MiniMax",
    plan: true,
    color: 0xf23f5d,
    colored: true,
    logo: LOGO,
    auth: Auth::Key("https://platform.minimax.io/console/keys"),
    every: 60,
    fetch: |id| ask(id, "https://api.minimax.io"),
    account: key_end,
};

pub static CHINA: Source = Source {
    id: "minimax_cn",
    name: "MiniMax (China)",
    plan: true,
    color: 0xf23f5d,
    colored: true,
    logo: LOGO,
    auth: Auth::Key("https://platform.minimax.cn/console/keys"),
    every: 60,
    fetch: |id| ask(id, "https://api.minimaxi.com"),
    account: key_end,
};

fn ask(id: &str, site: &str) -> Got {
    meters(&bearer(&format!("{site}/v1/token_plan/remains"), &key(id)?)?)
}

/// One entry per model, all of the same plan: the most used one's windows. A key it turns down comes
/// as a 200 too, with its reason in `base_resp`.
fn meters(b: &Value) -> Got {
    match b["base_resp"]["status_code"].as_i64() {
        None | Some(0) => {}
        Some(1004 | 2049) => return Err(Fail::Rejected),
        Some(_) => return Err(Fail::Empty),
    }
    let d = if b["data"].is_object() { &b["data"] } else { b };
    // What it calls `usage_count` is what's left.
    let used = |m: &Value, k: &str| {
        let left = num(&m[format!("current_{k}_remaining_percent")]).or_else(|| share(num(&m[format!("current_{k}_usage_count")]), num(&m[format!("current_{k}_total_count")])))?;
        Some(100.0 - left)
    };
    let top = |k: &str, end: &str| {
        let all = d["model_remains"].as_array().into_iter().flatten();
        all.filter_map(|m| Some((used(m, k)?, when(&m[end])))).max_by(|a, b| a.0.total_cmp(&b.0))
    };
    some([top("interval", "end_time").map(|(p, r)| hours5(p, r)), top("weekly", "weekly_end_time").map(|(p, r)| week(p, r))])
}

#[cfg(test)]
mod tests {
    use super::super::tests::is;
    use super::*;

    #[test]
    fn left_as_usage_and_a_bad_key() {
        let b = json!({"base_resp": {"status_code": 0}, "model_remains": [
            {"model_name": "a", "current_interval_total_count": 640, "current_interval_usage_count": 416, "end_time": 1797638729000i64, "current_weekly_remaining_percent": 71},
            {"model_name": "b", "current_interval_total_count": 75, "current_interval_usage_count": 75}]});
        is(meters(&b), &[("five_hour", 35.0), ("seven_day", 29.0)]);
        assert_eq!(meters(&json!({"base_resp": {"status_code": 1004}})).err(), Some(Fail::Rejected));
    }
}
