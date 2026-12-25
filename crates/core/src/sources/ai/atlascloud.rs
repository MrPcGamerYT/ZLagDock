//! Atlas Cloud: the balance.
use super::*;

pub static SOURCE: Source = Source {
    id: "atlascloud",
    name: "Atlas Cloud",
    plan: false,
    color: 0x4f7cff,
    colored: false,
    logo: "M20.2,18.01L12,0.47,3.8,18.01l-2.58,5.52c1.62,-1.05,3.39,-1.86,5.26,-2.41,1.76,-0.51,3.61,-0.79,5.52,-0.79,0.98,0,1.95,0.08,2.9,0.22l-1.86,-4.3c-0.53,-0.1,-2.87,-0.1,-4.59,0.3l3.56,-8.28,5.52,12.85c0.01,0,0.02,0.01,0.03,0.01,1.86,0.55,3.62,1.36,5.23,2.4l-2.58,-5.52Z",
    auth: Auth::Key("https://www.atlascloud.ai/console/api-keys"),
    every: 60,
    fetch,
    account: key_end,
};

fn fetch(id: &str) -> Got {
    let b = bearer("https://api.atlascloud.ai/public/v1/balance", &key(id)?)?;
    some([num(&b["available"]["value"]).map(|v| balance(v, "usd"))])
}
