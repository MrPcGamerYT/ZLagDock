//! Weather from Open-Meteo (no key) and place search for its settings.
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    sync::Mutex,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

#[derive(Serialize)]
pub struct GeoPlace {
    pub name: String,
    pub admin: Option<String>,
    pub country: String,
    pub lat: f64,
    pub lon: f64,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Weather {
    pub temp: f64,
    pub feels: f64,
    pub code: i32,
    pub is_day: bool,
    pub high: f64,
    pub low: f64,
    pub hourly: Vec<(f64, f64, i32)>,
}

#[derive(Deserialize)]
struct GeoRes {
    results: Option<Vec<GeoRaw>>,
}
#[derive(Deserialize)]
struct GeoRaw {
    name: String,
    admin1: Option<String>,
    country: Option<String>,
    latitude: f64,
    longitude: f64,
}

#[derive(Deserialize)]
struct Cur {
    temperature_2m: f64,
    apparent_temperature: f64,
    weather_code: i32,
    is_day: i32,
}
#[derive(Deserialize)]
struct Hourly {
    time: Vec<i64>,
    temperature_2m: Vec<Option<f64>>,
    weather_code: Vec<Option<i32>>,
}
#[derive(Deserialize)]
struct Daily {
    temperature_2m_max: Vec<f64>,
    temperature_2m_min: Vec<f64>,
}
#[derive(Deserialize)]
struct Forecast {
    current: Cur,
    hourly: Hourly,
    daily: Daily,
}

static CACHE: Mutex<Option<HashMap<(i64, i64), (Instant, Weather)>>> = Mutex::new(None);

fn encode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

fn get<T: serde::de::DeserializeOwned>(url: &str) -> Result<T, String> {
    ureq::get(url)
        .call()
        .map_err(|e| format!("request failed: {e}"))?
        .body_mut()
        .read_json()
        .map_err(|e| format!("bad response: {e}"))
}

/// Blocks on the network: call it from a worker thread.
pub fn geocode(query: String, lang: String) -> Result<Vec<GeoPlace>, String> {
    {
        let url = format!(
            "https://geocoding-api.open-meteo.com/v1/search?name={}&count=6&language={}&format=json",
            encode(query.trim()),
            encode(&lang)
        );
        let r: GeoRes = get(&url)?;
        Ok(r.results
            .unwrap_or_default()
            .into_iter()
            .map(|g| GeoPlace { name: g.name, admin: g.admin1, country: g.country.unwrap_or_default(), lat: g.latitude, lon: g.longitude })
            .collect())
    }
}

fn fetch(lat: f64, lon: f64) -> Result<Weather, String> {
    let url = format!(
        "https://api.open-meteo.com/v1/forecast?latitude={lat}&longitude={lon}&current=temperature_2m,apparent_temperature,weather_code,is_day&hourly=temperature_2m,weather_code&daily=temperature_2m_max,temperature_2m_min&timezone=auto&forecast_days=2&timeformat=unixtime"
    );
    let f: Forecast = get(&url)?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    // slots start on the hour; keep the 12 from the current hour on
    let hourly = f
        .hourly
        .time
        .iter()
        .zip(&f.hourly.temperature_2m)
        .zip(&f.hourly.weather_code)
        .filter(|((t, _), _)| **t > now - 3600)
        .filter_map(|((t, c), w)| Some((*t as f64 * 1000.0, (*c)?, (*w)?)))
        .take(12)
        .collect();
    Ok(Weather {
        temp: f.current.temperature_2m,
        feels: f.current.apparent_temperature,
        code: f.current.weather_code,
        is_day: f.current.is_day == 1,
        high: *f.daily.temperature_2m_max.first().ok_or("no daily data")?,
        low: *f.daily.temperature_2m_min.first().ok_or("no daily data")?,
        hourly,
    })
}

/// Cached 10 min per ~1 km; otherwise blocks on the network: call it from a worker thread.
pub fn weather(lat: f64, lon: f64) -> Result<Weather, String> {
    let key = ((lat * 100.0).round() as i64, (lon * 100.0).round() as i64);
    if let Some((at, w)) = CACHE.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default().get(&key) {
        if at.elapsed() < Duration::from_secs(600) {
            return Ok(w.clone());
        }
    }
    let w = fetch(key.0 as f64 / 100.0, key.1 as f64 / 100.0)?;
    CACHE.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default().insert(key, (Instant::now(), w.clone()));
    Ok(w)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn encodes() {
        assert_eq!(encode("São Paulo"), "S%C3%A3o%20Paulo");
        assert_eq!(encode("a-b_c.~"), "a-b_c.~");
    }
    #[test]
    #[ignore = "hits the network"]
    fn live() {
        let g: GeoRes = get("https://geocoding-api.open-meteo.com/v1/search?name=Madrid&count=1&format=json").unwrap();
        let p = &g.results.unwrap()[0];
        let w = fetch(p.latitude, p.longitude).unwrap();
        println!("{}", serde_json::to_string(&w).unwrap());
        assert_eq!(w.hourly.len(), 12);
    }
}
