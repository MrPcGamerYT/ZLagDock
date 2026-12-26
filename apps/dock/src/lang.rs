//! The dock's UI language: Settings' `lang` ("auto" = Windows', "en", "es" or a code in LANGS).
//! The texts are written in English and Spanish side by side (`t("Open", "Abrir")`); the other
//! languages are lang/<code>.json, English text → translation (scripts/i18n-extract.mjs lists the
//! texts), and a text missing there shows in English.
use std::collections::HashMap;
use std::sync::{OnceLock, RwLock};
use windows::Win32::Globalization::GetUserDefaultLocaleName;

type Catalog = HashMap<&'static str, &'static str>;

/// The languages besides English and Spanish: code, catalog, the locale for dates when Windows'
/// isn't in that language.
const LANGS: [(&str, &str, &str); 12] = [
    ("de", include_str!("../lang/de.json"), "de-DE"),
    ("fr", include_str!("../lang/fr.json"), "fr-FR"),
    ("it", include_str!("../lang/it.json"), "it-IT"),
    ("pt", include_str!("../lang/pt.json"), "pt-BR"),
    ("nl", include_str!("../lang/nl.json"), "nl-NL"),
    ("pl", include_str!("../lang/pl.json"), "pl-PL"),
    ("tr", include_str!("../lang/tr.json"), "tr-TR"),
    ("ru", include_str!("../lang/ru.json"), "ru-RU"),
    ("uk", include_str!("../lang/uk.json"), "uk-UA"),
    ("ja", include_str!("../lang/ja.json"), "ja-JP"),
    ("zh", include_str!("../lang/zh.json"), "zh-CN"),
    ("ko", include_str!("../lang/ko.json"), "ko-KR"),
];

/// The user's Windows locale ("es-ES", "en-US"...), read once.
/// ponytail: a regional-format change shows after a dock restart.
pub fn locale_name() -> &'static str {
    static NAME: OnceLock<String> = OnceLock::new();
    NAME.get_or_init(|| {
        let mut buf = [0u16; 85];
        let n = unsafe { GetUserDefaultLocaleName(&mut buf) }.max(1) as usize - 1;
        String::from_utf16_lossy(&buf[..n])
    })
}

/// Settings' `lang` as a language Z LAG Dock has: "en", "es" or one of LANGS ("auto": Windows', else
/// English).
pub fn code(lang: &str) -> &'static str {
    let want = match lang {
        "" | "auto" => locale_name().split('-').next().unwrap_or("").to_lowercase(),
        l => l.to_string(),
    };
    ["en", "es"].into_iter().chain(LANGS.map(|l| l.0)).find(|&c| c == want).unwrap_or("en")
}

/// The language English texts are shown in: "" for English and Spanish.
static CURRENT: RwLock<&str> = RwLock::new("");

fn catalog(code: &str) -> Option<&'static Catalog> {
    static ALL: OnceLock<Vec<(&str, OnceLock<Catalog>)>> = OnceLock::new();
    let all = ALL.get_or_init(|| LANGS.iter().map(|l| (l.0, OnceLock::new())).collect());
    let i = LANGS.iter().position(|l| l.0 == code)?;
    Some(all[i].1.get_or_init(|| {
        let v: HashMap<String, String> = serde_json::from_str(LANGS[i].1).unwrap_or_default();
        v.into_iter().map(|(k, v)| (&*k.leak(), &*v.leak())).collect()
    }))
}

/// The UI language is Spanish (`lang`, or Windows' for "auto"). Called with the current settings'
/// `lang` wherever texts are picked, it also makes that language the one `en` translates to.
pub fn is_es(lang: &str) -> bool {
    let c = code(lang);
    let other = if c == "en" || c == "es" { "" } else { c };
    if *CURRENT.read().unwrap_or_else(|e| e.into_inner()) != other {
        *CURRENT.write().unwrap_or_else(|e| e.into_inner()) = other;
    }
    c == "es"
}

/// The current language's code when it is neither English nor Spanish, else "".
pub fn other() -> &'static str {
    *CURRENT.read().unwrap_or_else(|e| e.into_inner())
}

/// English text `s` in the current language (itself in English, or when it has no translation).
pub fn en(s: &str) -> &str {
    lookup(s).unwrap_or(s)
}

/// English text `s`'s translation in the current language, if there's one.
pub fn lookup(s: &str) -> Option<&'static str> {
    catalog(other())?.get(s).copied()
}

/// Windows' locale when it is in the UI language, else that language's default
/// (dates and numbers in the UI language, with the user's regional variant when it matches).
pub fn locale(es: bool) -> &'static str {
    let sys = locale_name();
    let (lang, default) = match (es, LANGS.iter().find(|l| l.0 == other())) {
        (true, _) => ("es", "es-ES"),
        (false, Some(l)) => (l.0, l.2),
        _ => ("en", "en-US"),
    };
    if sys.to_lowercase().starts_with(lang) { sys } else { default }
}

/// `let t = tr(es);` then `t("Open", "Abrir")`.
pub fn tr(es: bool) -> impl Fn(&'static str, &'static str) -> &'static str + Copy {
    move |en_, sp| if es { sp } else { en(en_) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalogs_parse_and_translate() {
        for l in LANGS {
            assert!(catalog(l.0).is_some_and(|c| c.len() > 500), "lang/{}.json", l.0);
        }
        assert_eq!(code("de"), "de");
        assert_eq!(code("xx"), "en");
        is_es("de");
        assert_eq!(tr(false)("Folder", "Carpeta"), "Ordner");
        assert_eq!(en("no such text"), "no such text");
        assert!(is_es("es"));
        assert_eq!(en("Folder"), "Folder");
    }
}
