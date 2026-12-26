//! What's new (ui/settings/news.slint): news.json (newest release first; the
//! dock embeds it too and tells of a new one with a notification: intro.rs). Only what's new to
//! the user: the releases since the one last shown (several after a skipped update), else the
//! newest alone; never the whole history. Shown, the newest counts as told (`newsSeen`). A sheet
//! over the window, not a page: opened by General's "What's new", `--settings news` and the bar's
//! notification (`Z LAG Dock:news`).
use super::cfg::Store;
use super::show::Show;
use crate::ui::{KitSheets, Nav, News, NewsItem, SettingsUi};
use serde_json::Value;
use slint::{ComponentHandle, Model, ModelRc, VecModel, Weak};
use std::time::Instant;

const NEWS: &str = include_str!("../../assets/news.json");

struct Release {
    id: String,
    /// It has an announcement of its own (show.rs), and the list after it.
    show: bool,
    items: Vec<Item>,
}

/// One change: its icon (by name: `icon`), its page, and [title, text] in each language.
struct Item {
    icon: String,
    go: String,
    es: Vec<String>,
    en: Vec<String>,
}

/// news.json read (as intro.rs reads it: the dock has no serde derive of its own); a missing field
/// is empty.
fn releases() -> Vec<Release> {
    let v: Value = serde_json::from_str(NEWS).unwrap_or_default();
    let text = |v: &Value| -> String { v.as_str().unwrap_or_default().to_owned() };
    let texts = |v: &Value| -> Vec<String> { v.as_array().map(|a| a.iter().map(text).collect()).unwrap_or_default() };
    v.as_array()
        .into_iter()
        .flatten()
        .map(|r| Release {
            id: text(&r["id"]),
            show: r["show"] == true,
            items: r["items"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|i| Item { icon: text(&i["icon"]), go: text(&i["go"]), es: texts(&i["es"]), en: texts(&i["en"]) })
                .collect(),
        })
        .collect()
}

/// The releases to tell of: those newer than `seen` (newest first); none, or `seen` unknown: the
/// newest alone.
fn fresh<'a>(all: &'a [Release], seen: &str) -> &'a [Release] {
    match all.iter().position(|r| r.id == seen) {
        Some(i) if i > 0 => &all[..i],
        _ => &all[..all.len().min(1)],
    }
}

/// A release id's day ("2026-12-17.4"), written out: "17 de diciembre de 2026", "December 17, 2026".
fn day(id: &str, es: bool) -> String {
    const ES: [&str; 12] = ["enero", "febrero", "marzo", "abril", "mayo", "junio", "julio", "agosto", "septiembre", "octubre", "noviembre", "diciembre"];
    const EN: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
    let mut p = id.get(..10).unwrap_or_default().split('-').map(|x| x.parse::<usize>().ok());
    let (Some(Some(y)), Some(Some(m)), Some(Some(d))) = (p.next(), p.next(), p.next()) else { return String::new() };
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return String::new();
    }
    if es { format!("{d} de {} de {y}", ES[m - 1]) } else { format!("{} {d}, {y}", EN[m - 1]) }
}

/// The icons' stroke paths (24×24) by name; any other: "plus".
fn icon(name: &str) -> &'static str {
    match name {
        "themes" => "M4 5a1 1 0 0 1 1-1h14a1 1 0 0 1 1 1v4H4zM4 13h7v7H5a1 1 0 0 1-1-1zM15 13h5v6a1 1 0 0 1-1 1h-4z",
        "eye" => "M2.5 12S6 5.5 12 5.5 21.5 12 21.5 12 18 18.5 12 18.5 2.5 12 2.5 12zM12 9.5a2.5 2.5 0 1 1 0 5 2.5 2.5 0 0 1 0-5z",
        "look" => "M12 3.5c3.6 4.1 6 7.3 6 10.3a6 6 0 0 1-12 0c0-3 2.4-6.2 6-10.3zM9.5 14.5a2.5 2.5 0 0 0 2.5 2.5",
        "dock" => "M5 4h14a1 1 0 0 1 1 1v8a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V5a1 1 0 0 1 1-1zM7 18h10a1.5 1.5 0 0 1 0 3H7a1.5 1.5 0 0 1 0-3z",
        "icons" => "M5 4h14a1 1 0 0 1 1 1v14a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V5a1 1 0 0 1 1-1zM12 7.5l1.3 3.2 3.2 1.3-3.2 1.3-1.3 3.2-1.3-3.2-3.2-1.3 3.2-1.3z",
        "start" => {
            "M5 4h4.5a1 1 0 0 1 1 1v4.5a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V5a1 1 0 0 1 1-1zM14.5 4H19a1 1 0 0 1 1 1v4.5a1 1 0 0 1-1 1h-4.5a1 1 0 0 1-1-1V5a1 1 0 0 1 1-1zM5 13.5h4.5a1 1 0 0 1 1 1V19a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1v-4.5a1 1 0 0 1 1-1zM14.5 13.5H19a1 1 0 0 1 1 1V19a1 1 0 0 1-1 1h-4.5a1 1 0 0 1-1-1v-4.5a1 1 0 0 1 1-1z"
        }
        "tray" => "M7 15l5-5 5 5M4 19h16",
        "notify" => "M6 16.5V11a6 6 0 0 1 12 0v5.5l1.5 1.5h-15zM10 20.5a2 2 0 0 0 4 0",
        "widgets" => {
            "M5 4h4a1 1 0 0 1 1 1v4a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V5a1 1 0 0 1 1-1zM15 4h4a1 1 0 0 1 1 1v4a1 1 0 0 1-1 1h-4a1 1 0 0 1-1-1V5a1 1 0 0 1 1-1zM5 14h4a1 1 0 0 1 1 1v4a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1v-4a1 1 0 0 1 1-1zM17 14v6M14 17h6"
        }
        "general" => "M4 7h9M17 7h3M4 17h3M11 17h9M15 5v4M9 15v4",
        "folders" => "M3.5 7A1.5 1.5 0 0 1 5 5.5h4l2 2h8A1.5 1.5 0 0 1 20.5 9v8.5A1.5 1.5 0 0 1 19 19H5a1.5 1.5 0 0 1-1.5-1.5z",
        "features" => "M13 3L5 13.5h6l-1 7.5 8-10.5h-6z",
        "debloat" => "M5 19c0-8.5 5.5-14 15-14 0 9.5-5.5 15-14 15zM5 19l7-7",
        "trash" => "M4 7h16M10 11v6M14 11v6M6 7l1 12a2 2 0 0 0 2 2h6a2 2 0 0 0 2-2l1-12M9 7V4h6v3",
        "download" => "M12 4v11M7 10l5 5 5-5M5 20h14",
        "tabs" => "M4 5h11a1 1 0 0 1 1 1v8a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1V6a1 1 0 0 1 1-1zM19 9h1a1 1 0 0 1 1 1v8a1 1 0 0 1-1 1H9a1 1 0 0 1-1-1",
        "check" => "M5 12.5l4.5 4.5L19 7",
        "search" => "M10.5 4a6.5 6.5 0 1 1 0 13 6.5 6.5 0 0 1 0-13zM15.5 15.5L20 20",
        "play" => "M8 5.5v13l10.5-6.5z",
        _ => "M12 5v14M5 12h14",
    }
}

/// Text `i` of a [title, text] pair ("" if missing).
fn part(t: &[String], i: usize) -> slint::SharedString {
    t.get(i).map(String::as_str).unwrap_or_default().into()
}

#[derive(Clone)]
pub struct NewsSheet {
    ui: Weak<SettingsUi>,
    store: Store,
    show: Show,
}

impl NewsSheet {
    /// `go`: show a page by its id (an item's link; the sheet closes first).
    pub fn new(ui: &SettingsUi, store: &Store, show: &Show, go: impl Fn(&str) + 'static) -> Self {
        let n = ui.global::<News>();
        n.set_version(env!("ZLAGDOCK_VERSION").into());
        let weak = ui.as_weak();
        n.on_go(move |page| {
            if let Some(ui) = weak.upgrade() {
                ui.global::<KitSheets>().set_open("".into());
            }
            go(page.as_str());
        });
        let play = show.clone();
        n.on_play(move || play.open(Instant::now()));
        NewsSheet { ui: ui.as_weak(), store: store.clone(), show: show.clone() }
    }

    /// "news" (a launch's, a second launch's, a `Z LAG Dock:news` link): the sheet, not a page. True if
    /// it was that.
    pub fn route(&self, text: &str) -> bool {
        let page = text.split('\t').next().unwrap_or_default();
        let page = page.strip_prefix("Z LAG Dock:").map_or(page, |p| p.trim_matches('/'));
        if page != "news" {
            return false;
        }
        self.show();
        true
    }

    /// Fill the sheet with what's new since the release last shown, show it (or first the
    /// announcement, if one of them has it), and count the newest as told.
    pub fn show(&self) {
        let Some(ui) = self.ui.upgrade() else { return };
        let all = releases();
        let seen = self.store.get("newsSeen").and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default();
        let pages = ui.global::<Nav>().get_pages();
        // A page's name in each language ("": no such page, no link).
        let name = |id: &str| pages.iter().find(|p| p.id.as_str() == id).map(|p| (p.en.clone(), p.es.clone()));
        let fresh = fresh(&all, &seen);
        let big = Show::can() && fresh.iter().any(|r| r.show);
        let items: Vec<NewsItem> = fresh
            .iter()
            .flat_map(|r| r.items.iter())
            .map(|it| {
                let page = name(&it.go);
                NewsItem {
                    icon: icon(&it.icon).into(),
                    title_en: part(&it.en, 0),
                    title_es: part(&it.es, 0),
                    body_en: part(&it.en, 1),
                    body_es: part(&it.es, 1),
                    go: if page.is_some() { it.go.as_str().into() } else { Default::default() },
                    go_en: page.as_ref().map(|p| p.0.clone()).unwrap_or_default(),
                    go_es: page.map(|p| p.1).unwrap_or_default(),
                }
            })
            .collect();
        let n = ui.global::<News>();
        n.set_items(ModelRc::new(VecModel::from(items)));
        let newest = all.first();
        n.set_date_en(newest.map(|r| day(&r.id, false)).unwrap_or_default().into());
        n.set_date_es(newest.map(|r| day(&r.id, true)).unwrap_or_default().into());
        if let Some(r) = newest {
            self.store.set("newsSeen", Value::String(r.id.clone()), true);
        }
        n.set_big(big);
        if big {
            self.show.open(Instant::now());
        } else {
            ui.global::<KitSheets>().set_open("news".into());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rel(id: &str) -> Release {
        Release { id: id.into(), show: false, items: Vec::new() }
    }

    #[test]
    fn only_whats_new() {
        let all = [rel("2026-03-02.1"), rel("2026-02-01.1"), rel("2026-01-05.1")];
        let ids = |r: &[Release]| r.iter().map(|r| r.id.clone()).collect::<Vec<_>>();
        // Since the one last shown (several after a skipped update).
        assert_eq!(ids(fresh(&all, "2026-01-05.1")), ["2026-03-02.1", "2026-02-01.1"]);
        // Up to date, never shown, or unknown: the newest alone.
        for seen in ["2026-03-02.1", "", "1999-01-01.9"] {
            assert_eq!(ids(fresh(&all, seen)), ["2026-03-02.1"]);
        }
        assert!(fresh(&[], "").is_empty());
    }

    #[test]
    fn days_written_out() {
        assert_eq!(day("2026-12-17.4", true), "17 de diciembre de 2026");
        assert_eq!(day("2026-01-05.1", false), "January 5, 2026");
        assert_eq!(day("garbage", false), "");
        assert_eq!(day("2026-13-01", false), "");
    }

    #[test]
    fn news_json_reads() {
        let all = releases();
        assert!(!all.is_empty(), "news.json parses");
        // Every link is to a page Settings has, every icon is one it draws.
        let pages = ["themes", "look", "icons", "dock", "folders", "start", "tray", "notify", "widgets", "alttab", "debloat", "general"];
        for it in all.iter().flat_map(|r| r.items.iter()) {
            assert!(it.go.is_empty() || pages.contains(&it.go.as_str()), "{}", it.go);
            assert!(it.icon == "plus" || icon(&it.icon) != icon("plus"), "{}", it.icon);
            assert!(it.es.len() == 2 && it.en.len() == 2, "{:?}", it.en);
        }
    }
}
