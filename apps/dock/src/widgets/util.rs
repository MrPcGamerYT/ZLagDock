//! Small helpers shared by the widgets and the menus.
use zlagdock_core::settings::Settings;
use slint::Color;
use std::time::{SystemTime, UNIX_EPOCH};
use windows::Win32::System::SystemInformation::{GetLocalTime, GetSystemTime};

/// `#rrggbb` → 0xRRGGBB.
pub fn hex_rgb(s: &str) -> Option<u32> {
    let h = s.strip_prefix('#')?;
    (h.len() == 6).then(|| u32::from_str_radix(h, 16).ok()).flatten()
}

/// The user's accent color; Z LAG Dock's default violet when it doesn't parse.
pub fn accent(s: &Settings) -> Color {
    crate::apps::hex(&s.accent).unwrap_or(Color::from_rgb_u8(0x7c, 0x6c, 0xff))
}

pub fn now_ms() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |d| d.as_millis() as f64)
}

/// Local time minus UTC in minutes, now's (a DST change ahead isn't applied).
pub fn utc_offset_min() -> i64 {
    let (l, u) = unsafe { (GetLocalTime(), GetSystemTime()) };
    let mut m = (l.wHour as i64 - u.wHour as i64) * 60 + (l.wMinute as i64 - u.wMinute as i64);
    if m > 14 * 60 {
        m -= 1440;
    } else if m < -12 * 60 {
        m += 1440;
    }
    m
}

/// CSS `text-transform: capitalize`: the first letter of every word upper case.
pub fn capitalize(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut start = true;
    for c in s.chars() {
        if start {
            out.extend(c.to_uppercase());
        } else {
            out.push(c);
        }
        start = c.is_whitespace();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helpers() {
        assert_eq!(hex_rgb("#00ff10"), Some(0x00ff10));
        assert_eq!(hex_rgb("red"), None);
        assert_eq!(hex_rgb("#00ff1"), None);
        assert_eq!(capitalize("sáb, 28 nov"), "Sáb, 28 Nov");
        assert_eq!(capitalize("chrome"), "Chrome");
    }
}
