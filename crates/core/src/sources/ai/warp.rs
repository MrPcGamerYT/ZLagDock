//! Warp: the plan's AI credits.
use super::*;

pub static SOURCE: Source = Source {
    id: "warp",
    name: "Warp",
    plan: true,
    color: 0x01a4ff,
    colored: false,
    logo: "M12.135 2.28L21.085 2.28C22.553 2.28 23.739 3.504 23.739 5.021L23.739 15.445C23.739 16.962 22.553 18.186 21.085 18.186L8.268 18.186L12.135 2.28ZM9.806 5.294L2.599 5.294C1.163 5.294 0 6.494 0 7.968L0 18.393C0 19.866 1.163 21.066 2.599 21.066L11.467 21.066L11.819 19.686L6.338 19.686L9.806 5.294Z",
    auth: Auth::Key("https://app.warp.dev/settings"),
    every: 60,
    fetch,
    account: key_end,
};

const QUERY: &str = "query GetRequestLimitInfo($requestContext: RequestContext!) { user(requestContext: $requestContext) { __typename ... on UserOutput { user { requestLimitInfo { isUnlimited nextRefreshTime requestLimit requestsUsedSinceLastRefresh } } } } }";

fn fetch(id: &str) -> Got {
    let auth = format!("Bearer {}", key(id)?);
    // Any other User-Agent gets a 429.
    let headers = [("Authorization", auth.as_str()), ("User-Agent", "Warp/1.0"), ("x-warp-client-id", "warp-app"), ("x-warp-os-category", "Windows"), ("x-warp-os-name", "Windows"), ("x-warp-os-version", "11")];
    let context = json!({ "clientContext": {}, "osContext": { "category": "Windows", "name": "Windows", "version": "11" } });
    let ask = json!({ "operationName": "GetRequestLimitInfo", "query": QUERY, "variables": { "requestContext": context } });
    meters(&post("https://app.warp.dev/graphql/v2?op=GetRequestLimitInfo", &headers, &ask)?)
}

fn meters(b: &Value) -> Got {
    let i = &b["data"]["user"]["user"]["requestLimitInfo"];
    let used = share(num(&i["requestsUsedSinceLastRefresh"]), num(&i["requestLimit"])).filter(|_| i["isUnlimited"] != true);
    some([used.map(|p| pct("month_credits", "Credits", p, when(&i["nextRefreshTime"])))])
}

#[cfg(test)]
mod tests {
    use super::super::tests::is;
    use super::*;

    #[test]
    fn credits_of_the_plan() {
        is(meters(&json!({"data": {"user": {"user": {"requestLimitInfo": {"isUnlimited": false, "requestLimit": 900, "requestsUsedSinceLastRefresh": 387, "nextRefreshTime": "2027-01-19T07:45:00Z"}}}}})), &[("month_credits", 43.0)]);
    }
}
