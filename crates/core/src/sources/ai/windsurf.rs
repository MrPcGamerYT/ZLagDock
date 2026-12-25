//! Windsurf: the plan's usage its app keeps on this PC (no request).
use super::*;

pub static SOURCE: Source = Source {
    id: "windsurf",
    name: "Windsurf",
    plan: true,
    color: 0x09b6a2,
    colored: true,
    logo: "M23.78 5.004h-.228a2.187 2.187 0 00-2.18 2.196v4.912c0 .98-.804 1.775-1.76 1.775a1.818 1.818 0 01-1.472-.773L13.168 5.95a2.197 2.197 0 00-1.81-.95c-1.134 0-2.154.972-2.154 2.173v4.94c0 .98-.797 1.775-1.76 1.775-.57 0-1.136-.289-1.472-.773L.408 5.098C.282 4.918 0 5.007 0 5.228v4.284c0 .216.066.426.188.604l5.475 7.889c.324.466.8.812 1.351.938 1.377.316 2.645-.754 2.645-2.117V11.89c0-.98.787-1.775 1.76-1.775h.002c.586 0 1.135.288 1.472.773l4.972 7.163a2.15 2.15 0 001.81.95c1.158 0 2.151-.973 2.151-2.173v-4.939c0-.98.787-1.775 1.76-1.775h.194c.122 0 .22-.1.22-.222V5.225a.221.221 0 00-.22-.222z",
    auth: Auth::App("Windsurf"),
    every: 60,
    fetch,
    account: none,
};

fn fetch(_id: &str) -> Got {
    let kept = vscdb_get(&appdata().join(r"Windsurf\User\globalStorage\state.vscdb"), "windsurf.settings.cachedPlanInfo").ok_or(Fail::SignedOut)?;
    // Some versions keep it in UTF-16.
    meters(&serde_json::from_str(&kept.replace('\0', "")).map_err(|_| Fail::Unexpected)?)
}

fn meters(v: &Value) -> Got {
    let q = &v["quotaUsage"];
    let left = |k: &str, at: &str| Some((100.0 - num(&q[k])?, when(&q[at])));
    // Older plans count messages.
    let u = &v["usage"];
    let used = |used: &str, of: &str, id: &str, label: &str| Some(pct(id, label, share(num(&u[used]), num(&u[of]))?, when(&v["endTimestamp"])));
    some([left("dailyRemainingPercent", "dailyResetAtUnix").map(|(p, r)| pct("day", "Day", p, r)), left("weeklyRemainingPercent", "weeklyResetAtUnix").map(|(p, r)| week(p, r))])
        .or_else(|_| some([used("usedMessages", "messages", "month_messages", "Messages"), used("usedFlowActions", "flowActions", "month_flow", "Flow actions")]))
}

#[cfg(test)]
mod tests {
    use super::super::tests::is;
    use super::*;

    #[test]
    fn by_quota_or_by_messages() {
        is(meters(&json!({"quotaUsage": {"dailyRemainingPercent": 68, "weeklyRemainingPercent": 45, "dailyResetAtUnix": 1797638729}})), &[("day", 32.0), ("seven_day", 55.0)]);
        is(meters(&json!({"usage": {"messages": 350, "usedMessages": 63}})), &[("month_messages", 18.0)]);
    }
}
