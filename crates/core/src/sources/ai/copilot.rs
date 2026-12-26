//! GitHub Copilot: the requests its plan includes, with a sign-in of its own (GitHub's device code,
//! login.rs) or the one Copilot's plugins for JetBrains, Vim... keep on this PC. It's the API the
//! editors' plugin asks, and it only answers that plugin's tokens.
use super::*;

pub static SOURCE: Source = Source {
    id: "copilot",
    name: "Copilot",
    plan: true,
    color: 0x8957e5,
    colored: false,
    logo: "M19.245 5.364c1.322 1.36 1.877 3.216 2.11 5.817.622 0 1.2.135 1.592.654l.73.964c.21.278.323.61.323.955v2.62c0 .339-.173.669-.453.868C20.239 19.602 16.157 21.5 12 21.5c-4.6 0-9.205-2.583-11.547-4.258-.28-.2-.452-.53-.453-.868v-2.62c0-.345.113-.679.321-.956l.73-.963c.392-.517.974-.654 1.593-.654l.029-.297c.25-2.446.81-4.213 2.082-5.52 2.461-2.54 5.71-2.851 7.146-2.864h.198c1.436.013 4.685.323 7.146 2.864zm-7.244 4.328c-.284 0-.613.016-.962.05-.123.447-.305.85-.57 1.108-1.05 1.023-2.316 1.18-2.994 1.18-.638 0-1.306-.13-1.851-.464-.516.165-1.012.403-1.044.996a65.882 65.882 0 00-.063 2.884l-.002.48c-.002.563-.005 1.126-.013 1.69.002.326.204.63.51.765 2.482 1.102 4.83 1.657 6.99 1.657 2.156 0 4.504-.555 6.985-1.657a.854.854 0 00.51-.766c.03-1.682.006-3.372-.076-5.053-.031-.596-.528-.83-1.046-.996-.546.333-1.212.464-1.85.464-.677 0-1.942-.157-2.993-1.18-.266-.258-.447-.661-.57-1.108-.32-.032-.64-.049-.96-.05zm-2.525 4.013c.539 0 .976.426.976.95v1.753c0 .525-.437.95-.976.95a.964.964 0 01-.976-.95v-1.752c0-.525.437-.951.976-.951zm5 0c.539 0 .976.426.976.95v1.753c0 .525-.437.95-.976.95a.964.964 0 01-.976-.95v-1.752c0-.525.437-.951.976-.951zM7.635 5.087c-1.05.102-1.935.438-2.385.906-.975 1.037-.765 3.668-.21 4.224.405.394 1.17.657 1.995.657h.09c.649-.013 1.785-.176 2.73-1.11.435-.41.705-1.433.675-2.47-.03-.834-.27-1.52-.63-1.813-.39-.336-1.275-.482-2.265-.394zm6.465.394c-.36.292-.6.98-.63 1.813-.03 1.037.24 2.06.675 2.47.968.957 2.136 1.104 2.776 1.11h.044c.825 0 1.59-.263 1.995-.657.555-.556.765-3.187-.21-4.224-.45-.468-1.335-.804-2.385-.906-.99-.088-1.875.058-2.265.394zM12 7.615c-.24 0-.525.015-.84.044.03.16.045.336.06.526l-.001.159a2.94 2.94 0 01-.014.25c.225-.022.425-.027.612-.028h.366c.187 0 .387.006.612.028-.015-.146-.015-.277-.015-.409.015-.19.03-.365.06-.526a9.29 9.29 0 00-.84-.044z",
    auth: Auth::GitHub,
    every: 60,
    fetch,
    account,
};

/// The Copilot plugin's own app on GitHub.
const CLIENT: &str = "Iv1.b507a08c87ecfe98";

/// Whose each token is, once GitHub has said it.
static USERS: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);

fn token(id: &str) -> Option<String> {
    secret_get(id).or_else(|| (!own(id)).then(plugin_token).flatten())
}

fn account(id: &str) -> Option<String> {
    USERS.lock().unwrap_or_else(|e| e.into_inner()).as_ref()?.get(&token(id)?).cloned()
}

fn fetch(id: &str) -> Got {
    let token = token(id).ok_or(Fail::SignedOut)?;
    let auth = format!("token {token}");
    let headers = [
        ("Authorization", auth.as_str()),
        ("Editor-Version", "vscode/1.96.2"),
        ("Editor-Plugin-Version", "copilot-chat/0.26.7"),
        ("User-Agent", "GitHubCopilotChat/0.26.7"),
        ("X-Github-Api-Version", "2025-04-01"),
    ];
    let b = get("https://api.github.com/copilot_internal/user", &headers)?;
    if let Some(w) = who(b["login"].as_str(), None) {
        USERS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default().insert(token, w);
    }
    meters(&b)
}

/// {"github.com:<app>": {"oauth_token": …}}
fn plugin_token() -> Option<String> {
    let dir = PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("github-copilot");
    ["apps.json", "hosts.json"].iter().find_map(|f| {
        let v = json_file(&dir.join(f))?;
        let (_, app) = v.as_object()?.iter().find(|(k, _)| k.starts_with("github.com"))?;
        app["oauth_token"].as_str().map(str::to_owned)
    })
}

/// Each allowance that has a limit, a month long.
fn meters(b: &Value) -> Got {
    let resets = when(&b["quota_reset_date"]);
    some([("premium_interactions", "month_premium", "Premium requests"), ("chat", "month_chat", "Chat"), ("completions", "month_completions", "Completions")].map(|(k, id, label)| {
        let q = &b["quota_snapshots"][k];
        let left = q["percent_remaining"].as_f64().filter(|_| q["unlimited"] != true)?;
        Some(pct(id, label, 100.0 - left, resets))
    }))
}

/// A sign-in under way: the code to type at `page`, and how to ask whether it was.
pub(super) struct Code {
    device: String,
    pub user: String,
    pub page: String,
    /// Seconds between asks.
    pub every: u64,
    pub until: Instant,
}

pub(super) fn start() -> Result<Code, Fail> {
    let v = post("https://github.com/login/device/code", &[], &json!({ "client_id": CLIENT, "scope": "read:user" }))?;
    let s = |k: &str| v[k].as_str().map(str::to_owned).ok_or(Fail::Unexpected);
    let page = s("verification_uri")?;
    if !page.starts_with("https://github.com/") {
        return Err(Fail::Unexpected);
    }
    Ok(Code {
        device: s("device_code")?,
        user: s("user_code")?,
        page,
        every: v["interval"].as_u64().unwrap_or(5).clamp(1, 60),
        until: Instant::now() + Duration::from_secs(v["expires_in"].as_u64().unwrap_or(900).min(1800)),
    })
}

/// Whether the code was typed: the token; None: not yet. Err: it won't be (what GitHub says).
pub(super) fn poll(c: &mut Code) -> Result<Option<String>, String> {
    let ask = json!({ "client_id": CLIENT, "device_code": c.device, "grant_type": "urn:ietf:params:oauth:grant-type:device_code" });
    // No network for a moment: asked again.
    let Ok(v) = post("https://github.com/login/oauth/access_token", &[], &ask) else { return Ok(None) };
    if let Some(t) = v["access_token"].as_str() {
        return Ok(Some(t.into()));
    }
    match v["error"].as_str() {
        Some("authorization_pending") => Ok(None),
        Some("slow_down") => {
            c.every += 5;
            Ok(None)
        }
        _ => Err(v["error_description"].as_str().unwrap_or("").into()),
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::is;
    use super::*;

    #[test]
    fn only_what_has_a_limit() {
        let b = json!({"quota_reset_date": "2027-01-01", "quota_snapshots": {
            "chat": {"percent_remaining": 100.0, "unlimited": true},
            "premium_interactions": {"percent_remaining": 58.5, "unlimited": false}}});
        assert!(meters(&b).unwrap()[0].resets.is_some());
        is(meters(&b), &[("month_premium", 41.5)]);
    }
}
