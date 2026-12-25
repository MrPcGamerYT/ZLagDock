//! Amp: what's left of its tier and the account's credits. Its API answers with the sentence its own
//! command shows.
use super::*;

pub static SOURCE: Source = Source {
    id: "amp",
    name: "Amp",
    plan: true,
    color: 0xf34e3f,
    colored: true,
    logo: "M15.087 23.18L12.03 24l-2.097-7.823-5.738 5.738-2.251-2.251 5.718-5.719-7.769-2.082.82-3.057 11.294 3.08 3.08 11.295zM19.505 18.762l-3.057.82-2.564-9.573-9.572-2.564.819-3.057 11.295 3.079 3.08 11.295zM23.893 14.374l-3.057.82-2.565-9.572L8.7 3.057 9.52 0l11.295 3.08 3.079 11.294z",
    auth: Auth::Key("https://ampcode.com/settings"),
    every: 60,
    fetch,
    account: key_end,
};

fn fetch(id: &str) -> Got {
    let auth = format!("Bearer {}", key(id)?);
    let b = post("https://ampcode.com/api/internal?userDisplayBalanceInfo", &[("Authorization", &auth)], &json!({ "method": "userDisplayBalanceInfo", "params": {} }))?;
    meters(b["result"]["displayText"].as_str().ok_or(Fail::Unexpected)?)
}

/// "… agent usage $7 of $8 remaining …, orb usage 36h of 48h … Individual credits: $5 remaining"
fn meters(said: &str) -> Got {
    let number = |s: &str| -> Option<f64> {
        let s = s.trim_start_matches([' ', '$']);
        let end = s.find(|c: char| !c.is_ascii_digit() && c != '.' && c != ',').unwrap_or(s.len());
        s[..end].trim_end_matches(['.', ',']).replace(',', "").parse().ok()
    };
    let used = |what: &str| {
        let (left, rest) = said.split_once(what)?.1.split_once(" of ")?;
        Some(100.0 - share(number(left), number(rest))?)
    };
    some([
        used("agent usage ").map(|p| pct("month_agent", "Agent", p, None)),
        used("orb usage ").map(|p| pct("month_orbs", "Orbs", p, None)),
        said.split_once("Individual credits:").and_then(|s| number(s.1)).map(|v| balance(v, "usd")),
    ])
}

#[cfg(test)]
mod tests {
    use super::super::tests::is;
    use super::*;

    #[test]
    fn reads_the_sentence() {
        let s = "Amp Sample Tier: agent usage $7 of $8 remaining, orb usage 36h of 48h remaining\nIndividual credits: $2,304.60 remaining";
        is(meters(s), &[("month_agent", 12.5), ("month_orbs", 25.0), ("balance", 2304.6)]);
    }
}
