//! Z LAG Dock's charms bar (`charms`, off by default): Windows 8.1's side bar of Search, Start, Devices
//! and Settings, against the right edge of the monitor under the pointer, its whole height, 86 px
//! wide (at 100 %), sliding in from the edge. Win+C opens (and closes) it (keyhook.rs, installed
//! only while the option is on); Esc, a click anywhere else or a pick closes it.
//! - Search: Windows' own search (Win+S, `core::search`).
//! - Start: Z LAG Dock's Start menu, or Windows' when `startMenu` is "windows" (app.rs `charm`).
//! - Devices: Windows' Settings, Bluetooth & devices (`ms-settings:connecteddevices`).
//! - Settings: Windows' Settings (`ms-settings:`).
//! Each can be hidden (`charmsItems`); none shown, it doesn't open. There is no Share charm:
//! Windows 11 has no share panel to open without an app that offers something to share (8.1's on
//! the desktop only shared a screenshot, which is Screen snip's job).
//! Not done: the active corners (they need a low-level mouse hook) and the clock and status panel
//! that 8.1 draws at the bottom left beside the bar.
//!
//! Same life as the notifications panel (notify.rs): one `Layered` window made on open, dropped
//! after its slide out; it takes the focus (so Esc and `Msg::Deactivate` reach it). Slint does the
//! hit tests (the pointer is forwarded); `pick` queues the id that `msg` hands to app.rs. Idle:
//! nothing runs while closed, and frames are paced only while it slides.
use crate::platform::{self, Layered, Msg};
use crate::popups::menu;
use crate::ui::{CharmItem, CharmsUi};
use zlagdock_core::settings::Settings;
use zlagdock_core::shell::apps as core;
use slint::{ComponentHandle, ModelRc, VecModel};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HWND, POINT, RECT, SIZE};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;

/// The charms in Windows' order (`charmsItems` keeps these ids): id, icon (a path in a 24 x 24
/// box, drawn with a 2 px line), name (en, es).
pub static CHARMS: [(&str, &str, &str, &str); 4] = [
    ("search", "M7 10a7 7 0 1 0 14 0a7 7 0 1 0-14 0 M9 15l-6 6", "Search", "Buscar"),
    ("start", "M3 4.5l7-1.2v8H3z M12 3l9-1.5v10h-9z M3 13h7v8l-7-1.2z M12 13h9v10l-9-1.5z", "Start", "Inicio"),
    ("devices", "M2 5h12v9H2z M5.5 18h5 M8 14v4 M16 8h6v13h-6z", "Devices", "Dispositivos"),
    (
        "settings",
        "M12 15a3 3 0 1 0 0-6a3 3 0 0 0 0 6z M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 0 1 0 2.83a2 2 0 0 1-2.83 0l-.06-.06a1.65 1.65 0 0 0-1.82-.33a1.65 1.65 0 0 0-1 1.51V21a2 2 0 0 1-4 0v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 0 1-2.83-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82a1.65 1.65 0 0 0-1.51-1H3a2 2 0 0 1 0-4h.09A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 0 1 2.83-2.83l.06.06a1.65 1.65 0 0 0 1.82.33H9a1.65 1.65 0 0 0 1-1.51V3a2 2 0 0 1 4 0v.09a1.65 1.65 0 0 0 1 1.51a1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 0 1 2.83 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82V9a1.65 1.65 0 0 0 1.51 1H21a2 2 0 0 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1z",
        "Settings",
        "Configuración",
    ),
];

/// The bar's width at 100 % (8.1 measured: 86 px).
const WIDTH: f32 = 86.0;
/// How long a closed bar's window stays for its slide out (the slint's 167 ms, and a margin).
const OUT: Duration = Duration::from_millis(220);

/// The charms to show, in Windows' order, from `charmsItems` (unknown ids are ignored).
fn visible(ids: &[String]) -> Vec<&'static (&'static str, &'static str, &'static str, &'static str)> {
    CHARMS.iter().filter(|c| ids.iter().any(|id| id == c.0)).collect()
}

/// The bar's window on monitor `mon` (physical px) at DPI `scale`: x, y, width, height. Flush with
/// the monitor's right edge, its whole height.
fn geometry(mon: RECT, scale: f32) -> (i32, i32, i32, i32) {
    let w = (WIDTH * scale).round() as i32;
    (mon.right - w, mon.top, w, mon.bottom - mon.top)
}

/// What a picked charm does when it needs no state of the app (Start does: app.rs `charm`).
pub fn run(id: &str) {
    match id {
        "search" => core::search(),
        "devices" => core::launch("ms-settings:connecteddevices".into()),
        "settings" => core::launch("ms-settings:".into()),
        _ => {}
    }
}

struct Open {
    ui: CharmsUi,
    layer: Layered,
    /// The id `pick` heard, till `msg` takes it.
    picked: Rc<RefCell<Option<String>>>,
    scale: f32,
    hz: u32,
    /// Made but not slid in yet: the first frame draws it off the edge, then it comes in.
    fresh: bool,
}

#[derive(Default)]
pub struct Charms {
    open: Option<Open>,
    /// Closed, sliding out.
    dying: Option<(Open, Instant)>,
}

impl Charms {
    /// Win+C: open on the monitor of `at`, or close.
    pub fn toggle(&mut self, at: &menu::At, s: &Settings) {
        if self.open.is_some() {
            return self.close();
        }
        self.show(at, s);
    }

    fn show(&mut self, at: &menu::At, s: &Settings) {
        let items = visible(&s.charms_items);
        if items.is_empty() {
            return;
        }
        self.dying = None;
        let (ui, win) = platform::create(|| CharmsUi::new().unwrap());
        ui.show().unwrap();
        let t = crate::lang::tr(crate::lang::is_es(&s.lang));
        let model: Vec<CharmItem> = items.iter().map(|c| CharmItem { id: c.0.into(), label: t(c.2, c.3).into(), d: c.1.into() }).collect();
        ui.set_items(ModelRc::new(VecModel::from(model)));
        let picked: Rc<RefCell<Option<String>>> = Default::default();
        let q = picked.clone();
        ui.on_pick(move |id| *q.borrow_mut() = Some(id.to_string()));
        let (x, y, cx, cy) = geometry(at.mon, at.scale);
        let mut layer = Layered::new(win);
        layer.place(POINT { x, y }, SIZE { cx, cy }, at.scale);
        layer.show(true);
        layer.take_focus();
        self.open = Some(Open { ui, layer, picked, scale: at.scale, hz: at.hz, fresh: true });
    }

    pub fn close(&mut self) {
        if let Some(o) = self.open.take() {
            o.ui.set_shown(false);
            o.layer.click_through();
            self.dying = Some((o, Instant::now()));
        }
    }

    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    pub fn owns(&self, h: HWND) -> bool {
        self.open.as_ref().is_some_and(|o| o.layer.hwnd == h)
    }

    /// Input on its window: Slint gets the pointer. Esc and a click elsewhere close it; a pick
    /// closes it and is returned (the id, for app.rs to run).
    pub fn msg(&mut self, m: Msg) -> Option<&'static str> {
        let o = self.open.as_mut()?;
        let mut close = matches!(m, Msg::Deactivate);
        match m {
            Msg::Key(k) if k == VK_ESCAPE.0 as u32 => close = true,
            _ => o.layer.forward(m, o.scale),
        }
        let picked = o.picked.borrow_mut().take().and_then(|id| CHARMS.iter().find(|c| c.0 == id.as_str()).map(|c| c.0));
        if close || picked.is_some() {
            self.close();
        }
        picked
    }

    /// Each frame: draw, and slide in once the first (off the edge) frame is up.
    pub fn frame(&mut self) {
        if let Some((d, since)) = &mut self.dying {
            d.layer.render();
            if since.elapsed() >= OUT {
                self.dying = None;
            }
        }
        let Some(o) = &mut self.open else { return };
        o.layer.render();
        if o.fresh {
            o.fresh = false;
            o.ui.set_shown(true);
        }
    }

    /// The refresh rate to animate at while it slides (None: still).
    pub fn animating(&self) -> Option<u32> {
        self.open.as_ref().filter(|o| o.fresh || o.layer.win.has_active_animations()).map(|o| o.hz).or(self.dying.as_ref().map(|d| d.0.hz))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(l: i32, t: i32, r: i32, b: i32) -> RECT {
        RECT { left: l, top: t, right: r, bottom: b }
    }

    #[test]
    fn flush_with_the_right_edge_the_whole_height() {
        assert_eq!(geometry(rect(0, 0, 1920, 1080), 1.0), (1834, 0, 86, 1080));
        // 150 %: 86 * 1.5 = 129.
        assert_eq!(geometry(rect(0, 0, 2880, 1620), 1.5), (2751, 0, 129, 1620));
        // A second monitor to the left of the primary, taller than it.
        assert_eq!(geometry(rect(-1920, -200, 0, 1080), 1.0), (-86, -200, 86, 1280));
    }

    #[test]
    fn charms_follow_windows_order_and_the_setting() {
        let ids = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let names = |l: &[&str]| visible(&ids(l)).iter().map(|c| c.0).collect::<Vec<_>>();
        assert_eq!(names(&["settings", "devices", "start", "search"]), ["search", "start", "devices", "settings"]);
        assert_eq!(names(&["devices", "share", "search"]), ["search", "devices"]); // unknown ids are ignored
        assert!(names(&[]).is_empty());
        assert_eq!(visible(&Settings::default().charms_items).len(), CHARMS.len());
    }
}
