//! Deepgram: the balance of the key's first project.
use super::*;

pub static SOURCE: Source = Source {
    id: "deepgram",
    name: "Deepgram",
    plan: false,
    color: 0x13ef93,
    colored: false,
    logo: "M4.5 6.75h2.25v10.5H4.5V6.75Zm4.5-3h2.25v16.5h-2.25V3.75Zm4.5 5.25h2.25v6h-2.25v-6Zm4.5-2.25h2.25v10.5h-2.25V6.75ZM3 19.5h18v1.5H3v-1.5Z",
    auth: Auth::Key("https://console.deepgram.com"),
    every: 60,
    fetch,
    account: key_end,
};

fn fetch(id: &str) -> Got {
    let auth = format!("Token {}", key(id)?);
    let ask = |url: &str| get(url, &[("Authorization", &auth)]);
    let p = ask("https://api.deepgram.com/v1/projects")?;
    let id = p["projects"][0]["project_id"].as_str().ok_or(Fail::Empty)?;
    meters(&ask(&format!("https://api.deepgram.com/v1/projects/{id}/balances"))?)
}

/// Several grants, in dollars (or hours, which don't add up with them).
fn meters(b: &Value) -> Got {
    let usd: Vec<f64> = b["balances"].as_array().into_iter().flatten().filter(|g| g["units"] == "usd").filter_map(|g| num(&g["amount"])).collect();
    some([(!usd.is_empty()).then(|| balance(usd.iter().sum(), "usd"))])
}

#[cfg(test)]
mod tests {
    use super::super::tests::is;
    use super::*;

    #[test]
    fn grants_add_up() {
        is(meters(&json!({"balances": [{"amount": 150.5, "units": "usd"}, {"amount": 10, "units": "hour"}, {"amount": 49.5, "units": "usd"}]})), &[("balance", 200.0)]);
    }
}
