//! Settings, natively: `Z LAG Dock.exe --settings [page [widget]]`, a process of its own next to the
//! bar's (a fault here can't take the taskbar down, and closing it gives all its memory back),
//! built from the bar's own parts: the Win32 platform (a [`Framed`] window), the UI kit and the
//! widgets. One at a time: a second launch hands its page to the open window and exits.
//!
//! Its loop is the bar's in small: the window's messages, the threads' answers, the settings
//! changing on disk (the bar's menu writes them too), then a frame; asleep while nothing moves.
mod alttab;
mod backup;
mod catalog;
mod cfg;
mod debloat;
mod dock;
mod folders;
pub(crate) mod general;
#[cfg(test)]
pub(crate) mod headless;
mod icons;
mod look;
mod news;
mod notify;
mod preview;
mod samples;
pub(crate) mod search;
pub mod show;
mod start;
mod themes;
mod tray;
mod welcome;
mod widgets;

use crate::platform::{self, Framed, Msg, Sleeper};
use crate::popups::quick::kit;
use crate::ui::{General, KitSheets, Nav, SettingsUi, Themes};
use zlagdock_core::bus::Event;
use zlagdock_core::settings;
use slint::{ComponentHandle, Model};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError};
use windows::Win32::System::Ole::OleInitialize;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};
use windows::Win32::UI::WindowsAndMessaging::{DispatchMessageW, MSG, PM_REMOVE, PeekMessageW, TranslateMessage, WM_QUIT};

/// Open on `page` (a page's id; a widget's, an app's or a tray icon's id after it), or hand them
/// to the Settings window already open.
pub fn run(page: Option<String>, item: Option<String>) {
    let go = format!("{}\t{}", page.as_deref().unwrap_or_default(), item.as_deref().unwrap_or_default());
    // Held (leaked) until the process exits.
    let second = unsafe { CreateMutexW(None, false, windows::core::w!(r"Local\Z LAG Dock-settings")).is_ok() && GetLastError() == ERROR_ALREADY_EXISTS };
    if second {
        // Its window may be a moment from showing (both started at once).
        for _ in 0..30 {
            if platform::send_to_framed(&go) {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        return;
    }
    unsafe {
        _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        _ = OleInitialize(None); // COM (apartment): file dialogs, the startup task
    }
    platform::init();
    // A template held on the bar when Settings last ended: the user's setup first.
    zlagdock_core::presets::recover_peek();
    settings::watch();
    let s = settings::get();

    let (ui, win) = platform::create(|| SettingsUi::new().unwrap());
    kit::apply(&ui, &s);
    let store = cfg::Store::new(&ui, &s);
    // The widgets' panels in the previews look as the bar's: its panel opacity, corners, accent
    // and the flat look, following the settings as they change.
    let panels = {
        let (ui, store) = (ui.as_weak(), store.clone());
        move || {
            if let Some(ui) = ui.upgrade() {
                crate::ui::set_panel_look(&store.current());
                crate::ui::panel(&ui);
            }
        }
    };
    panels();
    store.watch(panels);
    let nav = Navigation::new(&ui);
    let me = nav.clone();
    let finder = search::Finder::new(&ui, move |i| me.go(i));
    let preview = preview::Previewer::new(&ui, &store);
    let general = general::GeneralPage::new(&ui, &store);
    let setups = backup::BackupGroup::new(&ui, &store, &preview);
    let notify = notify::NotifyPage::new(&ui, &store);
    let tray = tray::TrayPage::new(&ui, &store);
    let start = start::StartPage::new(&ui, &store);
    let dock = dock::DockPage::new(&ui, &store);
    let catalog = catalog::Catalog::new();
    let icons = icons::IconsPage::new(&ui, &store, &catalog);
    let folders = folders::FoldersPage::new(&ui, &store, &catalog);
    let widgets = widgets::WidgetsPage::new(&ui, &store);
    look::bind(&ui, &store);
    alttab::bind(&ui, &store);
    debloat::bind(&ui);
    let themes = themes::ThemesPage::new(&ui, &store, &preview);
    let me = nav.clone();
    let show = {
        let (nav, weak) = (nav.clone(), ui.as_weak());
        show::Show::new(&ui, &store, move |to| {
            let Some(ui) = weak.upgrade() else { return };
            match to {
                "news" => ui.global::<KitSheets>().set_open("news".into()), // filled as it was opened
                "islands" => {
                    nav.open("themes");
                    ui.global::<Themes>().invoke_show(themes::ISLANDS);
                }
                _ => {}
            }
        })
    };
    let news = news::NewsSheet::new(&ui, &store, &show, move |p| me.open(p));
    let me = nav.clone();
    let hello = welcome::WelcomeSheet::new(&ui, &store, move |p| me.open(p));
    let (sheet, again) = (news.clone(), hello.clone());
    ui.global::<General>().on_sheet(move |s| {
        if s == "news" {
            sheet.show();
        } else if s == "welcome" {
            again.show();
        }
    });
    // "page\titem": the page, and on it the item asked for (a tray icon's editor, or its row lit).
    let route = |text: &str| {
        if news.route(text) || hello.route(text) {
            return;
        }
        nav.open(text);
        let mut parts = text.split('\t');
        match (parts.next(), parts.next().filter(|i| !i.is_empty())) {
            (Some("tray"), Some(item)) => {
                if let Some(label) = tray.focus(item) {
                    finder.light(label, String::new());
                }
            }
            // An app's look and a folder open in their editors (the bar's menus).
            (Some("icons"), Some(app)) => icons.focus(app),
            (Some("folders"), Some(id)) => folders.focus(id),
            (Some("widgets"), Some(id)) => widgets.focus(id),
            _ => {}
        }
    };
    ui.show().unwrap();
    route(&go);
    let frame = Framed::new(win, "Z LAG Dock", (1040.0, 760.0), (640.0, 420.0));
    frame.show();

    let sleeper = Sleeper::new();
    'run: loop {
        slint::platform::update_timers_and_animations();
        let mut msg = MSG::default();
        while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
            if msg.message == WM_QUIT {
                break 'run;
            }
            unsafe {
                _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        for (_, m) in platform::take_msgs() {
            match m {
                Msg::Key(k) => frame.key(k, true),
                Msg::KeyUp(k) => frame.key(k, false),
                Msg::Char(u) => frame.char_unit(u),
                // Leaving the window: what's pending is written (the bar's menu may write next).
                // A template held on the bar goes back first.
                Msg::Deactivate => {
                    themes.unpeek();
                    widgets.flush();
                    store.flush(true);
                }
                // The animation switch, the accent...: Windows' settings changed.
                Msg::Displays => kit::apply(&ui, &store.current()),
                m => frame.forward(m),
            }
        }
        platform::drain(|e| {
            if let Event::Settings(s) = e {
                store.changed(&s);
                kit::apply(&ui, &store.current());
                general.changed(&s);
                finder.changed();
                notify.refresh();
                start.refresh();
                dock.refresh();
                icons.refresh();
                folders.refresh();
                themes.refresh();
                setups.refresh();
            }
        });
        for text in platform::take_sent() {
            route(&text);
        }
        if platform::take_close() {
            break;
        }
        general.frame();
        themes.frame();
        setups.frame();
        notify.frame();
        tray.frame();
        start.frame();
        // The app lists and icons read on threads: the pages that show them follow.
        if catalog.frame() {
            icons.refresh();
            folders.refresh();
        }
        icons.frame();
        folders.frame();
        widgets.frame();
        store.flush(false);
        let acting = show.frame(Instant::now());
        slint::platform::update_timers_and_animations();
        frame.render();

        // While something moves, the next frame at the display's next refresh (DwmFlush waits for
        // it, whatever the monitor's rate): a fixed 16 ms sleep after drawing gave ~47 uneven
        // frames a second, a stutter on a 144 or 240 Hz screen.
        let animating = acting || frame.win.has_active_animations();
        if animating {
            unsafe { _ = windows::Win32::Graphics::Dwm::DwmFlush() };
        }
        let now = Instant::now();
        let mut wait = if animating { Some(Duration::ZERO) } else { slint::platform::duration_until_next_timer_update() };
        if let Some(d) = store.due().into_iter().chain(setups.due()).chain(tray.due()).chain(start.due()).chain(catalog.due()).chain(icons.due()).chain(folders.due()).chain(widgets.due()).min() {
            let d = d.saturating_duration_since(now);
            wait = Some(wait.map_or(d, |w| w.min(d)));
        }
        sleeper.sleep(wait);
    }
    themes.unpeek();
    widgets.flush();
    store.flush(true);
    drop(frame);
}

/// Which page shows, and whether the preview does (remembered between runs, in settings-nav.json).
#[derive(Clone)]
struct Navigation {
    ui: slint::Weak<SettingsUi>,
}

/// Where the hidden preview is kept: Settings' own, not a setting.
fn nav_file() -> std::path::PathBuf {
    settings::dir().join("settings-nav.json")
}

impl Navigation {
    fn new(ui: &SettingsUi) -> Self {
        let nav = ui.global::<Nav>();
        let kept: serde_json::Value = std::fs::read_to_string(nav_file()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        nav.set_preview(kept["preview"].as_bool().unwrap_or(true));
        let n = Navigation { ui: ui.as_weak() };
        let me = n.clone();
        nav.on_go(move |i| me.go(i));
        let me = n.clone();
        nav.on_toggle_preview(move || {
            let Some(ui) = me.ui.upgrade() else { return };
            let nav = ui.global::<Nav>();
            nav.set_preview(!nav.get_preview());
            me.keep();
        });
        n
    }

    /// Show page `i` (its list: a view open on it closes).
    fn go(&self, i: i32) {
        let Some(ui) = self.ui.upgrade() else { return };
        let nav = ui.global::<Nav>();
        if i < 0 || i as usize >= nav.get_pages().row_count() {
            return;
        }
        nav.set_view(Default::default());
        nav.set_page(i);
    }

    fn keep(&self) {
        let Some(ui) = self.ui.upgrade() else { return };
        let text = serde_json::json!({ "preview": ui.global::<Nav>().get_preview() }).to_string();
        if let Err(e) = std::fs::write(nav_file(), text) {
            eprintln!("settings: keep the preview: {e}");
        }
    }

    /// "page\titem" (a launch's, a second launch's): that page, if there's one by that id.
    fn open(&self, text: &str) {
        let Some(ui) = self.ui.upgrade() else { return };
        let page = text.split('\t').next().unwrap_or_default();
        // A `Z LAG Dock:news` link (the bar's notifications) is page "news".
        let page = page.strip_prefix("Z LAG Dock:").map_or(page, |p| p.trim_matches('/'));
        if let Some(i) = ui.global::<Nav>().get_pages().iter().position(|p| p.id.as_str() == page) {
            self.go(i as i32);
        }
    }
}
