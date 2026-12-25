//! Anthropic's API: the organization's spend this month, with an Admin key.
use super::*;

pub static SOURCE: Source = Source {
    id: "anthropic_admin",
    name: "Anthropic API",
    plan: false,
    color: 0xd97757,
    colored: false,
    logo: "M17.3041 3.541h-3.6718l6.696 16.918H24Zm-10.6082 0L0 20.459h3.7442l1.3693-3.5527h7.0052l1.3693 3.5528h3.7442L10.5363 3.5409Zm-.3712 10.2232 2.2914-5.9456 2.2914 5.9456Z",
    auth: Auth::Key("https://platform.claude.com/settings/admin-keys"),
    every: 60,
    fetch,
    account: key_end,
};

/// `data[]` are days, each with `results[]` whose `amount` is a decimal string in cents of USD.
fn fetch(id: &str) -> Got {
    let now = now_ms();
    let url = format!("https://api.anthropic.com/v1/organizations/cost_report?starting_at={}&ending_at={}&limit=31", rfc3339(month_start(now)), rfc3339(now));
    let body = get(&url, &[("x-api-key", &key(id)?), ("anthropic-version", "2023-06-01")])?;
    Ok(vec![spent(sum_results(&body, |r| &r["amount"]) / 100.0)])
}

/// Sum of `results[].<field>` over all `data[]` (OpenAI's has the same shape: openai.rs).
pub(super) fn sum_results(body: &Value, field: impl Fn(&Value) -> &Value) -> f64 {
    body["data"].as_array().into_iter().flatten().flat_map(|d| d["results"].as_array().into_iter().flatten()).filter_map(|r| num(field(r))).sum()
}

#[test]
fn days_add_up() {
    let b = json!({"data": [{"results": [{"amount": "120.5"}, {"amount": 10}]}, {"results": []}, {"results": [{"amount": "0.5"}]}]});
    assert_eq!(sum_results(&b, |r| &r["amount"]), 131.0);
}
