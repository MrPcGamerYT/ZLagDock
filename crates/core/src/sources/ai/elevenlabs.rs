//! ElevenLabs: the characters of its plan.
use super::*;

pub static SOURCE: Source = Source {
    id: "elevenlabs",
    name: "ElevenLabs",
    plan: false,
    color: 0xa1a1aa,
    colored: false,
    logo: "M5 0h5v24H5V0zM14 0h5v24h-5V0z",
    auth: Auth::Key("https://elevenlabs.io/app/settings/api-keys"),
    every: 60,
    fetch,
    account: key_end,
};

fn fetch(id: &str) -> Got {
    let b = get("https://api.elevenlabs.io/v1/user/subscription", &[("xi-api-key", &key(id)?)])?;
    some([share(num(&b["character_count"]), num(&b["character_limit"])).map(|p| pct("month_characters", "Characters", p, when(&b["next_character_count_reset_unix"])))])
}
