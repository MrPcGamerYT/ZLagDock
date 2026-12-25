//! Kiro: the plan's credits, with the sign-in its app keeps.
use super::*;

pub static SOURCE: Source = Source {
    id: "kiro",
    name: "Kiro",
    plan: true,
    color: 0x9046ff,
    colored: true,
    logo: "M4.594 6.677C6.67-2.226 18.746-2.211 21.16 6.632c.353 1.297 1.725 7.582-1.673 13.747-1.545 2.797-5.841 5.49-6.99 1.883C8.6 25.477 3.315 24.1 5.789 18.609l-.318.143c-3.57 1.305-3.863-1.208-3.173-2.513.45-.84.727-1.335.937-1.897.353-.975.458-1.568.593-2.498.27-1.837.277-3.607.765-5.167zm8.37.01a.92.92 0 00-.81.428c-.217.323-.33.825-.33 1.462 0 .705.15 1.89 1.14 1.89h.008c.757 0 1.214-.705 1.214-1.89 0-.622-.127-1.125-.367-1.455a1.014 1.014 0 00-.855-.435zm4.08 0a.92.92 0 00-.81.428c-.217.323-.33.825-.33 1.462 0 .705.15 1.89 1.14 1.89h.008c.757 0 1.215-.705 1.215-1.89 0-.622-.128-1.125-.368-1.455a1.014 1.014 0 00-.855-.435z",
    auth: Auth::App("Kiro"),
    every: 60,
    fetch,
    account: none,
};

fn fetch(_id: &str) -> Got {
    let c = json_file(&home().join(".aws/sso/cache/kiro-auth-token.json")).ok_or(Fail::SignedOut)?;
    let token = c["accessToken"].as_str().ok_or(Fail::SignedOut)?;
    if when(&c["expiresAt"]).is_some_and(|t| t < now_ms()) {
        return Err(Fail::Expired);
    }
    let arn = c["profileArn"].as_str();
    // arn:aws:codewhisperer:<region>:…
    let url = if arn.is_some_and(|a| a.contains(":eu-central-1:")) { "https://q.eu-central-1.amazonaws.com/" } else { "https://codewhisperer.us-east-1.amazonaws.com/" };
    let auth = format!("Bearer {token}");
    let headers = [("Authorization", auth.as_str()), ("Content-Type", "application/x-amz-json-1.0"), ("X-Amz-Target", "AmazonCodeWhispererService.GetUsageLimits")];
    meters(&post(url, &headers, &arn.map_or(json!({}), |a| json!({ "profileArn": a })))?)
}

fn meters(b: &Value) -> Got {
    let all = b["usageBreakdownList"].as_array().ok_or(Fail::Empty)?;
    let c = all.iter().find(|u| u["resourceType"] == "CREDIT").or(all.first()).ok_or(Fail::Empty)?;
    let of = |k: &str| num(&c[format!("{k}WithPrecision")]).or_else(|| num(&c[k]));
    let resets = when(&c["nextDateReset"]).or_else(|| when(&b["nextDateReset"]));
    some([share(of("currentUsage"), of("usageLimit")).map(|p| pct("month_credits", "Credits", p, resets))])
}

#[cfg(test)]
mod tests {
    use super::super::tests::is;
    use super::*;

    #[test]
    fn credits_of_the_plan() {
        let b = json!({"nextDateReset": 1.7671392e9, "usageBreakdownList": [{"resourceType": "VIBE"}, {"resourceType": "CREDIT", "usageLimitWithPrecision": 1000.0, "currentUsageWithPrecision": 125.5}]});
        assert!(meters(&b).unwrap()[0].resets.is_some());
        is(meters(&b), &[("month_credits", 12.55)]);
    }
}
