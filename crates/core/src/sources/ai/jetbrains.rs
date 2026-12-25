//! JetBrains AI: the quota the newest of their IDEs (or Android Studio) keeps on this PC (no request).
use super::*;

pub static SOURCE: Source = Source {
    id: "jetbrains",
    name: "JetBrains AI",
    plan: true,
    color: 0xfe2857,
    colored: false,
    logo: "M17.206 19.814l-1.415 1.415c-.766 .763-1.799 1.193-2.882 1.193l-9.721 0c-.9 0-1.63-.73-1.63-1.63l0-9.721c0-1.082 .43-2.119 1.193-2.882l1.415-1.415l0 13.04l13.04 0Zm-13.04-13.04l4.023-4.023c.766-.763 1.799-1.193 2.882-1.193l9.721 0c.9 0 1.63 .73 1.63 1.63l0 9.721c0 1.082-.43 2.119-1.193 2.882l-4.023 4.023l0-13.04l-13.04 0Z",
    auth: Auth::App("JetBrains AI"),
    every: 60,
    fetch,
    account: none,
};

fn fetch(_id: &str) -> Got {
    let ides = ["JetBrains", "Google"].into_iter().flat_map(|maker| std::fs::read_dir(appdata().join(maker)).into_iter().flatten().flatten());
    let newest = ides.map(|d| d.path().join(r"options\AIAssistantQuotaManager2.xml")).filter_map(|p| Some((p.metadata().ok()?.modified().ok()?, p))).max();
    meters(&std::fs::read_to_string(newest.ok_or(Fail::SignedOut)?.1).map_err(|_| Fail::SignedOut)?)
}

/// `<option name="…" value="{&quot;…" />`: the JSON in it.
fn option(xml: &str, name: &str) -> Option<Value> {
    let at = xml.find(&format!("name=\"{name}\""))?;
    let v = xml[at..].split_once("value=\"")?.1.split_once('"')?.0;
    serde_json::from_str(&v.replace("&#10;", "\n").replace("&quot;", "\"").replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&")).ok()
}

fn meters(xml: &str) -> Got {
    let q = option(xml, "quotaInfo").ok_or(Fail::Unexpected)?;
    let t = if q["tariffQuota"].is_object() { &q["tariffQuota"] } else { &q };
    let resets = option(xml, "nextRefill").and_then(|r| when(&r["next"]));
    some([share(num(&t["current"]), num(&t["maximum"])).map(|p| pct("month_credits", "Credits", p, resets))])
}

#[cfg(test)]
mod tests {
    use super::super::tests::is;
    use super::*;

    #[test]
    fn json_inside_xml() {
        let xml = r#"<component name="AIAssistantQuotaManager2">
          <option name="nextRefill" value="{&#10;  &quot;next&quot;: &quot;2027-02-11T08:15:00Z&quot;&#10;}" />
          <option name="quotaInfo" value="{&#10;  &quot;current&quot;: &quot;137.4&quot;,&#10;  &quot;maximum&quot;: &quot;600&quot;&#10;}" />
        </component>"#;
        assert!(meters(xml).unwrap()[0].resets.is_some());
        is(meters(xml), &[("month_credits", 22.9)]);
    }
}
