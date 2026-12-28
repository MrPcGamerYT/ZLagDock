//! What Z LAG Dock tells the user once, each in its time (shell mode, off the UI thread):
//! - A fresh install: Settings opens on its welcome (shown, it counts: settings_app/welcome.rs).
//!   The news of this version count as told: a new user gets the welcome, not a changelog.
//! - Updated from Settings (the installer starts the dock with `--updated`): Settings again, on
//!   what's new if it wasn't told yet, else on General, where the update was asked.
//! - News (apps/dock/assets/news.json) newer than the last told: a notification from Z LAG Dock,
//!   "See what's new", a few seconds in. A big release's, with an announcement of its own
//!   (settings_app/show.rs): that, unless it would interrupt.
//! - A newer Z LAG Dock on the chosen channel (Settings > General > updates): a notification from
//!   Z LAG Dock, "Update" opening General, where it installs. Once per version.
//! - Debloat's savings, once, a few minutes in (their memory out of RAM by then): what Z LAG Dock freed,
//!   or could free with its switches on. Not told while too small to matter: asked again next start.
//!
//! The notifications open Settings through `ZLagDock:<page>`, registered here for this user (HKCU;
//! the uninstaller deletes it), so they work whoever draws banners (Windows or Z LAG Dock).

use crate::lang::{is_es, tr};
use std::time::Duration;
use zlagdock_core::settings;
use zlagdock_core::shell::debloat;
use zlagdock_core::sources::notifications;

const NEWS: &str = include_str!("../assets/news.json");

/// The newest release's id, its items' titles, and whether it has an announcement.
fn newest(es: bool) -> Option<(String, Vec<String>, bool)> {
    let v: serde_json::Value = serde_json::from_str(NEWS).ok()?;
    let r = v.get(0)?;
    let titles = r["items"]
        .as_array()?
        .iter()
        .filter_map(|i| {
            i[if es { "es" } else { "en" }][0]
                .as_str()
                .map(String::from)
        })
        .collect();
    Some((r["id"].as_str()?.to_string(), titles, r["show"] == true))
}

/// `updated`: started by the installer after an update asked from Settings.
pub fn start(updated: bool) {
    std::thread::spawn(move || {
        register();
        let s = settings::get();
        let es = is_es(&s.lang);
        let t = tr(es);
        let (latest, titles, show) = newest(es).unwrap_or_default();
        if updated && s.onboarded {
            // Settings marks the news told when it shows them (its "news" sheet).
            let fresh = s.news_seen != latest && !latest.is_empty();
            crate::settings_proc::open_settings(Some(if fresh { "news" } else { "general" }));
            if fresh {
                return; // shown there: no notification of them
            }
        }
        if !s.onboarded {
            std::thread::sleep(Duration::from_secs(2)); // the bar first
            // Don't preset "what's new": leave it untold so the user is told of it later.
            crate::settings_proc::open_settings(Some("welcome"));
            return; // the savings: on a later start, not over the welcome
        }
        if s.news_seen != latest && !latest.is_empty() {
            std::thread::sleep(Duration::from_secs(6));
            let body = titles
                .iter()
                .take(3)
                .cloned()
                .collect::<Vec<_>>()
                .join(" · ");
            // Not if Settings showed them meanwhile (it opens on them after updating from it).
            let told = settings::get().news_seen == latest;
            if !told
                && show
                && crate::settings_app::show::Show::can()
                && !crate::popups::banners::quiet(false)
            {
                crate::settings_proc::open_settings(Some("news")); // it marks them told
            } else if !told
                && notifications::post(
                    t(
                        "Z LAG Dock has been updated",
                        "Z LAG Dock se ha actualizado",
                    ),
                    &body,
                    Some((t("See what's new", "Ver novedades"), "ZLagDock:news")),
                )
                .is_ok()
            {
                _ = settings::update(|s| s.news_seen = latest.clone());
            }
        }
        // Not a dev build's: it's always behind.
        if !cfg!(debug_assertions) {
            update(es, s.nightly());
        }
        if !s.savings_told {
            std::thread::sleep(Duration::from_secs(180));
            savings(es);
        }
    });
}

/// Tell of a newer Z LAG Dock, once per version.
fn update(es: bool, nightly: bool) {
    let t = tr(es);
    let Ok(Some(u)) = zlagdock_core::update::check(crate::settings_app::general::VERSION, nightly)
    else {
        return;
    };
    if settings::get().update_told == u.version {
        return;
    }
    let body = if es {
        format!("Z LAG Dock {} está lista para instalarse.", u.version)
    } else {
        format!("Z LAG Dock {} is ready to install.", u.version)
    };
    if notifications::post(
        t(
            "Z LAG Dock update available",
            "Actualización de Z LAG Dock disponible",
        ),
        &body,
        Some((t("Update", "Actualizar"), "ZLagDock:general")),
    )
    .is_ok()
    {
        _ = settings::update(|s| s.update_told = u.version.clone());
    }
}

fn savings(es: bool) {
    let t = tr(es);
    let s = settings::get();
    let o = debloat::opts(&s);
    // Windows' Start and notifications count only while Z LAG Dock's replace them (their switches are
    // hidden otherwise).
    let (on, shown) = (
        [o.start, o.search, o.widgets, o.copilot, o.notify],
        [
            s.start_menu != "windows",
            true,
            true,
            true,
            s.notify_panel == "Z LAG Dock",
        ],
    );
    let u = debloat::usage();
    let saved: u32 = (0..5).filter(|&i| on[i]).map(|i| u[i].freed()).sum();
    let could: u32 = (0..5)
        .filter(|&i| shown[i] && !on[i])
        .map(|i| u[i].ram)
        .sum();
    let (title, body) = if saved >= 20 {
        (
            if es {
                format!("Z LAG Dock te ha liberado {saved} MB de RAM")
            } else {
                format!("Z LAG Dock freed {saved} MB of RAM for you")
            },
            t(
                "By optimizing the parts of Windows it replaces. They still work if you open them.",
                "Optimizando las partes de Windows que sustituye. Siguen funcionando si las abres.",
            ),
        )
    } else if could >= 20 {
        (
            if es {
                format!("Podrías liberar hasta {could} MB de RAM")
            } else {
                format!("You could free up to {could} MB of RAM")
            },
            t(
                "Turn on the optimizations in Optimizer: the parts of Windows Z LAG Dock replaces stop taking memory.",
                "Activa las optimizaciones de Optimizer: las partes de Windows que Z LAG Dock sustituye dejan de ocupar memoria.",
            ),
        )
    } else {
        return;
    };
    if notifications::post(&title, body, Some((t("See", "Ver"), "ZLagDock:debloat"))).is_ok() {
        _ = settings::update(|s| s.savings_told = true);
    }
}

/// `ZLagDock:<page>` opens Settings on that page (`--settings Z LAG Dock:<page>`; Settings drops the
/// scheme). Written on every start: it follows the install's folder.
fn register() {
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, REG_SZ, RegSetKeyValueW};
    use windows::core::HSTRING;
    let exe = crate::exe_path();
    if exe.as_os_str().is_empty() {
        return;
    }
    let set = |key: &str, name: Option<&str>, v: &str| {
        let w: Vec<u16> = v.encode_utf16().chain([0]).collect();
        let name = name.map(HSTRING::from);
        unsafe {
            _ = RegSetKeyValueW(
                HKEY_CURRENT_USER,
                &HSTRING::from(key),
                name.as_ref().unwrap_or(&HSTRING::new()),
                REG_SZ.0,
                Some(w.as_ptr().cast()),
                (w.len() * 2) as u32,
            )
        };
    };
    set(r"Software\Classes\ZLagDock", None, "URL:ZLagDock");
    set(r"Software\Classes\ZLagDock", Some("URL Protocol"), "");
    set(
        r"Software\Classes\ZLagDock\shell\open\command",
        None,
        &format!("\"{}\" --settings \"%1\"", exe.display()),
    );
}

#[cfg(test)]
mod tests {
    #[test]
    fn news_parse() {
        let (id, titles, _) = super::newest(true).expect("news.json reads");
        assert!(
            !id.is_empty() && !titles.is_empty() && titles.len() <= 5,
            "3-5 items a release"
        );
    }
}
