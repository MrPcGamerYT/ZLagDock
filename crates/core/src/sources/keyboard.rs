//! The input language indicator Windows 11 keeps in its taskbar ("ESP", "ENG"): the keyboard
//! layouts installed, the one of the window in front, and the clicks that change it (the next one,
//! or one picked from the list). Windows tells the shell when it changes (HSHELL_LANGUAGE,
//! taskband.rs); nothing polls.
//!
//! Two layouts of one language (Spanish with the Spanish keyboard and with the US-International
//! one) would both read "ESP": like Windows, each then gets a second line naming its keyboard
//! ([`Layout::tag`]: "ES", "INTL"). Their names come from the registry (HKLM\...\Keyboard Layouts,
//! in the user's language); the list is read again only when the installed layouts change.
use serde::Serialize;
use std::sync::Mutex;
use windows::Win32::Foundation::{ERROR_NO_MORE_ITEMS, LPARAM, WPARAM};
use windows::Win32::Globalization::{GetLocaleInfoW, LOCALE_SISO3166CTRYNAME, LOCALE_SISO639LANGNAME2, LOCALE_SLOCALIZEDDISPLAYNAME};
use windows::Win32::System::Registry::{HKEY, HKEY_LOCAL_MACHINE, KEY_READ, RRF_RT_REG_SZ, RegCloseKey, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyboardLayout, GetKeyboardLayoutList, HKL};
use windows::Win32::UI::Shell::SHLoadIndirectString;
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId, PostMessageW, WM_INPUTLANGCHANGEREQUEST};
use windows::core::{HSTRING, PWSTR};

/// An installed layout (Settings lists them to name each one: `keyboard_layouts`).
#[derive(Clone, PartialEq, Debug, Serialize)]
pub struct Layout {
    /// Its HKL in hex ("f0010c0a"): the key of the user's own text for it (`opts.labels`).
    pub id: String,
    /// What the indicator reads: "ESP", "ENG", "FRA".
    pub code: String,
    /// The second line when another layout has the same language ("ES", "US", "INTL"), else empty.
    pub tag: String,
    /// Its language as Windows names it in the user's own: "Español (España)".
    pub name: String,
    /// Its keyboard: "Español", "Estados Unidos-Internacional" (empty if the registry has no name).
    pub keyboard: String,
}

/// The installed layouts, in Windows' order (the language list's); one or none: no indicator.
pub fn list() -> Vec<Layout> {
    let n = unsafe { GetKeyboardLayoutList(None) }.max(0) as usize;
    let mut hkls = vec![HKL::default(); n];
    let got = unsafe { GetKeyboardLayoutList(Some(&mut hkls)) }.max(0) as usize;
    let raw: Vec<usize> = hkls[..got.min(n)].iter().map(|h| h.0 as usize).collect();
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((k, v)) = cache.as_ref()
        && *k == raw
    {
        return v.clone();
    }
    let v = build(&raw);
    *cache = Some((raw, v.clone()));
    v
}

/// The layouts last read, by their HKLs (reading the names walks the registry: not on every
/// foreground change).
static CACHE: Mutex<Option<(Vec<usize>, Vec<Layout>)>> = Mutex::new(None);

/// The HKL of the window in front.
fn front() -> usize {
    let fg = unsafe { GetForegroundWindow() };
    let thread = if fg.is_invalid() { 0 } else { unsafe { GetWindowThreadProcessId(fg, None) } };
    unsafe { GetKeyboardLayout(thread) }.0 as usize
}

/// The layout of the window in front; None with a single one installed (Windows then shows no
/// indicator either).
pub fn now() -> Option<Layout> {
    let all = list();
    if all.len() < 2 {
        return None;
    }
    let id = hex(front());
    all.iter().find(|l| l.id == id).cloned().or_else(|| all.into_iter().next())
}

/// Alt+Shift's move to the next layout, for the window in front (each window keeps its own).
pub fn next() {
    let fg = unsafe { GetForegroundWindow() };
    if !fg.is_invalid() {
        // INPUTLANGCHANGE_FORWARD (2) to HKL_NEXT (1).
        unsafe { _ = PostMessageW(Some(fg), WM_INPUTLANGCHANGEREQUEST, WPARAM(2), LPARAM(1)) };
    }
}

/// Switch the window in front to layout `id` (a [`Layout::id`]), as picking it in Windows' list.
pub fn select(id: &str) {
    let (Ok(hkl), fg) = (usize::from_str_radix(id, 16), unsafe { GetForegroundWindow() }) else { return };
    if !fg.is_invalid() {
        unsafe { _ = PostMessageW(Some(fg), WM_INPUTLANGCHANGEREQUEST, WPARAM(0), LPARAM(hkl as isize)) };
    }
}

fn hex(hkl: usize) -> String {
    format!("{:x}", hkl as u32)
}

fn build(raw: &[usize]) -> Vec<Layout> {
    let mut v: Vec<Layout> = raw
        .iter()
        .map(|&h| {
            // The low word of an HKL is its language (LANGID, which is also its LCID with the default sort).
            let lang = (h & 0xffff) as u32;
            let klid = klid(h);
            let keyboard = klid.as_deref().map(keyboard_name).unwrap_or_default();
            // `tag` is the keyboard's own for now: `shown_tag` below keeps it only where needed.
            let tag = keyboard_tag(klid.as_deref(), &keyboard);
            Layout { id: hex(h), code: abbreviation(&locale(lang, LOCALE_SISO639LANGNAME2)), tag, name: locale(lang, LOCALE_SLOCALIZEDDISPLAYNAME), keyboard }
        })
        .collect();
    let tags: Vec<String> = v.iter().map(|l| l.tag.clone()).collect();
    let codes: Vec<String> = v.iter().map(|l| l.code.clone()).collect();
    for (i, l) in v.iter_mut().enumerate() {
        l.tag = shown_tag(&codes, &tags, i);
    }
    v
}

/// Layout `i`'s second line: its keyboard's tag when another layout reads the same code, with a
/// number after it when that doesn't tell them apart either ("US", "US2").
fn shown_tag(codes: &[String], tags: &[String], i: usize) -> String {
    let same: Vec<usize> = (0..codes.len()).filter(|&j| codes[j] == codes[i]).collect();
    if same.len() < 2 {
        return String::new();
    }
    let tag = if tags[i].is_empty() { codes[i].chars().take(2).collect() } else { tags[i].clone() };
    let twins: Vec<usize> = same.into_iter().filter(|&j| tags[j] == tags[i]).collect();
    match twins.iter().position(|&j| j == i) {
        Some(k) if twins.len() > 1 && k > 0 => format!("{tag}{}", k + 1),
        _ => tag,
    }
}

/// What tells a keyboard apart: "INTL" for an international one, else the country of the language
/// it was made for ("ES" for Spanish, "US" for US, "MX" for Latin American).
fn keyboard_tag(klid: Option<&str>, keyboard: &str) -> String {
    if keyboard.to_lowercase().contains("intern") {
        return "INTL".into();
    }
    let Some(lang) = klid.and_then(|k| u32::from_str_radix(k, 16).ok()).map(|k| k & 0xffff) else { return String::new() };
    locale(lang, LOCALE_SISO3166CTRYNAME).to_uppercase()
}

const LAYOUTS: &str = r"SYSTEM\CurrentControlSet\Control\Keyboard Layouts";

/// The keyboard of an HKL as the registry names it ("0000040a", "00020409"): its high word is the
/// keyboard's language, or for a variant (0xF...) its "Layout Id", looked up among the layouts.
fn klid(hkl: usize) -> Option<String> {
    let hi = ((hkl >> 16) & 0xffff) as u32;
    match hi & 0xf000 {
        0xf000 => {
            let want = hi & 0x0fff;
            let mut key = HKEY::default();
            if unsafe { RegOpenKeyExW(HKEY_LOCAL_MACHINE, &HSTRING::from(LAYOUTS), None, KEY_READ, &mut key) }.is_err() {
                return None;
            }
            let mut found = None;
            for i in 0.. {
                let mut name = [0u16; 64];
                let mut len = name.len() as u32;
                let r = unsafe { RegEnumKeyExW(key, i, Some(PWSTR(name.as_mut_ptr())), &mut len, None, None, None, None) };
                if r == ERROR_NO_MORE_ITEMS || (r.is_err() && i > 4096) {
                    break;
                }
                if r.is_err() {
                    continue;
                }
                let sub = String::from_utf16_lossy(&name[..len as usize]);
                if reg_sz(&format!(r"{LAYOUTS}\{sub}"), "Layout Id").and_then(|v| u32::from_str_radix(v.trim(), 16).ok()) == Some(want) {
                    found = Some(sub.to_lowercase());
                    break;
                }
            }
            unsafe { _ = RegCloseKey(key) };
            found
        }
        // An IME (0xE...): the whole HKL.
        0xe000 => Some(hex(hkl)),
        _ => Some(format!("{hi:08x}")),
    }
}

/// Keyboard `klid`'s name in the user's language ("Layout Display Name", an indirect string),
/// else its English one ("Layout Text").
fn keyboard_name(klid: &str) -> String {
    let key = format!(r"{LAYOUTS}\{klid}");
    let shown = reg_sz(&key, "Layout Display Name").and_then(|src| {
        let mut buf = [0u16; 128];
        unsafe { SHLoadIndirectString(&HSTRING::from(src), &mut buf, None) }.ok()?;
        let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        Some(String::from_utf16_lossy(&buf[..n]))
    });
    shown.filter(|s| !s.is_empty()).or_else(|| reg_sz(&key, "Layout Text")).unwrap_or_default()
}

/// A string value under HKLM.
fn reg_sz(key: &str, name: &str) -> Option<String> {
    let mut buf = [0u16; 260];
    let mut bytes = (buf.len() * 2) as u32;
    unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, &HSTRING::from(key), &HSTRING::from(name), RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr().cast()), Some(&mut bytes)) }.ok().ok()?;
    let n = (bytes as usize / 2).min(buf.len());
    Some(String::from_utf16_lossy(&buf[..n]).trim_end_matches('\0').to_string())
}

fn locale(lang: u32, what: u32) -> String {
    let mut buf = [0u16; 96];
    let n = unsafe { GetLocaleInfoW(lang, what, Some(&mut buf)) };
    String::from_utf16_lossy(&buf[..(n.max(1) as usize - 1).min(buf.len())])
}

/// Windows' three letters: the language's ISO 639-2 code in capitals, but for Spanish, which it
/// writes "ESP" ("spa" is the code).
fn abbreviation(iso: &str) -> String {
    match iso.to_ascii_uppercase().as_str() {
        "SPA" => "ESP".into(),
        other => other.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn three_letters() {
        assert_eq!((abbreviation("spa"), abbreviation("eng"), abbreviation("fra")), ("ESP".into(), "ENG".into(), "FRA".into()));
    }

    #[test]
    fn second_line_only_when_needed() {
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        // Spanish twice (its own keyboard and US-International), English once.
        let (codes, tags) = (s(&["ESP", "ESP", "ENG"]), s(&["ES", "INTL", "US"]));
        assert_eq!((0..3).map(|i| shown_tag(&codes, &tags, i)).collect::<Vec<_>>(), s(&["ES", "INTL", ""]));
        // The same keyboard's tag twice: numbered.
        let (codes, tags) = (s(&["ENG", "ENG"]), s(&["US", "US"]));
        assert_eq!((shown_tag(&codes, &tags, 0), shown_tag(&codes, &tags, 1)), ("US".into(), "US2".into()));
    }

    #[test]
    fn variant_layouts() {
        assert_eq!(keyboard_tag(Some("00020409"), "Estados Unidos-Internacional"), "INTL");
        assert_eq!(hex(0xf001_0c0a), "f0010c0a");
    }
}
