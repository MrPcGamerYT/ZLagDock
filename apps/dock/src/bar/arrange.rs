//! Moving the bar's pieces on the bar itself: the docks draw it and hit-test the drags
//! (bar/dock/arrange.rs); this file holds what a drop changes in the settings ([`Change`], the same
//! edits as Settings' Widgets page and the widget menu's group items), and Esc and the presses
//! elsewhere, which end a drag or a panel opened by a click.
//!
//! The docks never take the focus, so meanwhile a low-level keyboard hook takes Esc (it doesn't
//! reach the app in front) and a low-level mouse hook notes every press; they only flag and wake
//! the loop, app.rs decides. Installed only under a drag, or while such a panel is up ([`set_panel`]).
use super::layout::keep_order;
use crate::widgets::card_key;
use zlagdock_core::settings::{self as cfg, Place, Settings};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicIsize, Ordering};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, HHOOK, KBDLLHOOKSTRUCT, LLKHF_UP, MSLLHOOKSTRUCT, SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SetWindowsHookExW, SystemParametersInfoW,
    UnhookWindowsHookEx, WH_KEYBOARD_LL, WH_MOUSE_LL, WM_LBUTTONDOWN, WM_MBUTTONDOWN, WM_RBUTTONDOWN, WindowFromPoint,
};

/// Where a moved widget goes in the settings' list (which orders a card, the bar's widgets and the
/// tray's): before or after another widget, or where it is.
#[derive(Clone, Debug, PartialEq)]
pub enum Pos {
    Before(String),
    After(String),
    End,
}

/// Where a moved widget ends up.
#[derive(Clone, Debug, PartialEq)]
pub enum Dest {
    /// Where it is (card, bar or tray): only its order changes.
    Here,
    /// Into this card ("w:<id>" / "g:<group>"): they share one bubble (`joinCard`).
    Card(String),
    /// Just to the left of Start, including when it has its own bubble.
    BeforeStart,
    /// Inside the bar, after the apps.
    Dock,
    /// Next to the tray (one of Windows' tray icons taken out onto the bar: back in the tray).
    Tray,
    /// A bubble of its own; the whole bubble order with it ("w:<id>") in its new place.
    Own(Vec<String>),
}

/// One drop.
#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    /// The bubbles in this order (every key the bar shows, as `moveBubble` saves it).
    Order(Vec<String>),
    Widget { id: String, to: Dest, at: Pos },
    /// A spread-out bar's main bar to its left edge, the centre or its right edge ("left" |
    /// "center" | "right": `align`, Windows' taskbar alignment); the other bubbles stay put.
    Align(String),
}

/// A fresh group name ("g" + the time; any unused name does).
fn new_group(s: &Settings) -> String {
    let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
    let mut n = ms;
    loop {
        let g = format!("g{n:x}");
        if !s.widgets.iter().any(|w| w.group.as_deref() == Some(g.as_str())) {
            return g;
        }
        n += 1;
    }
}

impl Change {
    pub fn apply(&self, s: &mut Settings) {
        match self {
            Change::Order(o) => s.bubble_order = o.clone(),
            Change::Align(a) => s.align = a.clone(),
            Change::Widget { id, to, at } => {
                let Some(wi) = s.widgets.iter().position(|w| w.id == *id) else { return };
                match to {
                    Dest::Here => {}
                    Dest::BeforeStart | Dest::Dock | Dest::Tray => {
                        // One of Windows' tray icons taken out onto the bar, dropped by the tray: back in it.
                        if *to == Dest::Tray
                            && let Some(n) = cfg::icon_of(&s.widgets[wi].kind)
                        {
                            return cfg::put_back(s, n);
                        }
                        let w = &mut s.widgets[wi];
                        w.place = match to {
                            Dest::BeforeStart => Place::BeforeStart,
                            Dest::Tray => Place::Tray,
                            _ => Place::Dock,
                        };
                        w.group = None;
                    }
                    Dest::Own(order) => {
                        let w = &mut s.widgets[wi];
                        (w.place, w.group) = (Place::Bubble, None);
                        s.bubble_order = order.clone();
                    }
                    Dest::Card(key) => {
                        // The card's group, made for a lone widget's card (whose key in the bubble
                        // order becomes the group's: the card keeps its spot).
                        let group = match key.strip_prefix("g:") {
                            Some(g) => g.to_string(),
                            None => {
                                keep_order(s);
                                let Some(t) = key.strip_prefix("w:").and_then(|t| s.widgets.iter().position(|w| w.id == t)) else { return };
                                let g = new_group(s);
                                (s.widgets[t].place, s.widgets[t].group) = (Place::Bubble, Some(g.clone()));
                                let new = card_key(&s.widgets[t]);
                                s.bubble_order.iter_mut().filter(|k| **k == *key).for_each(|k| *k = new.clone());
                                g
                            }
                        };
                        let w = &mut s.widgets[wi];
                        (w.place, w.group) = (Place::Bubble, Some(group));
                    }
                }
                move_to(s, id, at);
            }
        }
    }
}

/// Widget `id` to `at` in the list.
fn move_to(s: &mut Settings, id: &str, at: &Pos) {
    let (anchor, after) = match at {
        Pos::Before(a) => (a, false),
        Pos::After(a) => (a, true),
        Pos::End => return,
    };
    if anchor == id || !s.widgets.iter().any(|w| w.id == *anchor) {
        return;
    }
    let Some(wi) = s.widgets.iter().position(|w| w.id == id) else { return };
    let w = s.widgets.remove(wi);
    let ai = s.widgets.iter().position(|w| w.id == *anchor).unwrap_or(s.widgets.len());
    s.widgets.insert((ai + after as usize).min(s.widgets.len()), w);
}

/// Write a drop to settings.json and apply it at once (the docks lay it out from `Event::Settings`).
pub fn save(c: &Change) {
    if let Err(err) = cfg::update(|s| c.apply(s)) {
        eprintln!("settings.json: {err}");
    }
}

/// Windows' "Animation effects" (Accessibility > Visual effects): off, nothing
/// fades or slides.
pub fn animations() -> bool {
    let mut on = windows::core::BOOL(1);
    unsafe {
        _ = SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some(&mut on as *mut windows::core::BOOL as _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
    }
    on.as_bool()
}

/* ---------------- Esc and presses elsewhere ---------------- */

/// A piece of the bar is being dragged.
static ACTIVE: AtomicBool = AtomicBool::new(false);
/// A panel opened by a click is up.
static PANEL: AtomicBool = AtomicBool::new(false);
static ESC: AtomicBool = AtomicBool::new(false);
static CLICKED: AtomicBool = AtomicBool::new(false);
static CLICK_X: AtomicI32 = AtomicI32::new(0);
static CLICK_Y: AtomicI32 = AtomicI32::new(0);
static KHOOK: AtomicIsize = AtomicIsize::new(0);
static MHOOK: AtomicIsize = AtomicIsize::new(0);

unsafe extern "system" fn on_key(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let k = unsafe { &*(lp.0 as *const KBDLLHOOKSTRUCT) };
    let up = k.flags.0 & LLKHF_UP.0 != 0;
    if code >= 0 && k.vkCode == VK_ESCAPE.0 as u32 {
        if !up {
            ESC.store(true, Ordering::Release);
            _ = slint::invoke_from_event_loop(|| {}); // wake the loop
        }
        return LRESULT(1);
    }
    unsafe { CallNextHookEx(None, code, wp, lp) }
}

unsafe extern "system" fn on_mouse(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code >= 0 && matches!(wp.0 as u32, WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN) {
        let pt = unsafe { (*(lp.0 as *const MSLLHOOKSTRUCT)).pt };
        CLICK_X.store(pt.x, Ordering::Relaxed);
        CLICK_Y.store(pt.y, Ordering::Relaxed);
        CLICKED.store(true, Ordering::Release);
        _ = slint::invoke_from_event_loop(|| {});
    }
    unsafe { CallNextHookEx(None, code, wp, lp) }
}

fn hook(slot: &AtomicIsize, on: bool, make: impl FnOnce() -> windows::core::Result<HHOOK>) {
    if on {
        if slot.load(Ordering::Relaxed) == 0
            && let Ok(h) = make()
        {
            slot.store(h.0 as isize, Ordering::Relaxed);
        }
    } else {
        let h = slot.swap(0, Ordering::Relaxed);
        if h != 0 {
            unsafe { _ = UnhookWindowsHookEx(HHOOK(h as _)) };
        }
    }
}

/// A drag of the bar's pieces is on, or over (app.rs, each turn of the loop; UI thread only).
pub fn set_active(on: bool) {
    if ACTIVE.swap(on, Ordering::Relaxed) != on {
        listen();
    }
}

/// A panel opened by a click is up, or gone (widgets/mod.rs; UI thread only).
pub fn set_panel(on: bool) {
    if PANEL.swap(on, Ordering::Relaxed) != on && !cfg!(test) {
        listen();
    }
}

/// The hooks and their flags afresh for what's on now.
fn listen() {
    let on = ACTIVE.load(Ordering::Relaxed) || PANEL.load(Ordering::Relaxed);
    ESC.store(false, Ordering::Relaxed);
    CLICKED.store(false, Ordering::Relaxed);
    let inst = unsafe { GetModuleHandleW(None).unwrap_or_default() };
    hook(&KHOOK, on, || unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(on_key), Some(inst.into()), 0) });
    hook(&MHOOK, on, || unsafe { SetWindowsHookExW(WH_MOUSE_LL, Some(on_mouse), Some(inst.into()), 0) });
}

/// Esc was pressed since the last call.
pub fn take_escape() -> bool {
    ESC.swap(false, Ordering::Acquire)
}

/// The window under the last press anywhere since the last call (app.rs: elsewhere, it closes the panel).
pub fn take_click() -> Option<HWND> {
    CLICKED.swap(false, Ordering::Acquire).then(|| unsafe { WindowFromPoint(POINT { x: CLICK_X.load(Ordering::Relaxed), y: CLICK_Y.load(Ordering::Relaxed) }) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use zlagdock_core::settings::WidgetInstance;

    fn w(id: &str, place: Place, group: Option<&str>) -> WidgetInstance {
        WidgetInstance { id: id.into(), kind: "clock".into(), place, group: group.map(Into::into), opts: Default::default() }
    }
    fn ids(s: &Settings) -> String {
        s.widgets.iter().map(|w| format!("{}{}", w.id, w.group.as_deref().map_or(String::new(), |g| format!("({g})")))).collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn move_widgets_before_start_and_back() {
        let mut s = Settings {
            widgets: vec![w("a", Place::BeforeStart, None), w("b", Place::Bubble, Some("g")), w("c", Place::Dock, None)],
            ..Default::default()
        };
        Change::Widget { id: "b".into(), to: Dest::BeforeStart, at: Pos::Before("a".into()) }.apply(&mut s);
        assert_eq!(ids(&s), "b a c");
        assert_eq!(s.widgets[0].place, Place::BeforeStart);
        Change::Widget { id: "b".into(), to: Dest::Here, at: Pos::After("a".into()) }.apply(&mut s);
        assert_eq!(ids(&s), "a b c");
        Change::Widget { id: "b".into(), to: Dest::Dock, at: Pos::After("c".into()) }.apply(&mut s);
        assert_eq!(ids(&s), "a c b");
        assert_eq!(s.widgets[2].place, Place::Dock);
    }

    /// In the Islands design a drag saves only what it moved: the widgets kept inside the bar stay
    /// there for the other designs.
    #[test]
    fn drops_in_the_islands_design() {
        let base = Settings {
            widgets: vec![w("a", Place::Dock, None), w("b", Place::Bubble, None), w("c", Place::Tray, None)],
            bubble_order: vec!["main".into(), "w:b".into(), "tray".into()],
            expand_widgets: true,
            ..Default::default()
        };
        let places = |s: &Settings| s.widgets.iter().map(|w| w.place).collect::<Vec<_>>();
        // A bubble elsewhere: the order alone.
        let mut s = base.clone();
        Change::Order(vec!["w:c".into(), "start".into(), "main".into(), "w:a".into(), "w:b".into(), "tray".into()]).apply(&mut s);
        assert_eq!(places(&s), places(&base));
        assert_eq!(super::super::layout::laid_out(&s).bubble_order.join(" "), "w:c start main w:a w:b tray");
        // Two widgets in one bubble: a group, where the first was; the other stays where it's kept.
        let mut s = base;
        Change::Widget { id: "b".into(), to: Dest::Card("w:a".into()), at: Pos::After("a".into()) }.apply(&mut s);
        assert_eq!(places(&s), [Place::Bubble, Place::Bubble, Place::Tray]);
        let g = card_key(&s.widgets[0]);
        assert_eq!(super::super::layout::laid_out(&s).bubble_order.join(" "), format!("start main {g} tray w:c"));
    }

    #[test]
    fn drops_change_settings_like_settings_does() {
        let base = Settings {
            widgets: vec![w("a", Place::Bubble, Some("g")), w("b", Place::Bubble, Some("g")), w("c", Place::Bubble, None), w("d", Place::Dock, None), w("e", Place::Tray, None)],
            bubble_order: vec!["main".into(), "g:g".into(), "w:c".into(), "tray".into()],
            ..Default::default()
        };
        // Reorder the bubbles: the whole order is saved.
        let mut s = base.clone();
        Change::Order(vec!["w:c".into(), "main".into(), "g:g".into()]).apply(&mut s);
        assert_eq!(s.bubble_order.join(" "), "w:c main g:g");
        // A spread-out bar's main bar to an edge: only the alignment changes (the order keeps
        // which bubbles sit at which edge).
        let mut s = base.clone();
        Change::Align("left".into()).apply(&mut s);
        assert_eq!(s, Settings { align: "left".into(), ..base.clone() });
        Change::Align("center".into()).apply(&mut s);
        assert_eq!(s, base);
        // Within its card: only the list order changes.
        let mut s = base.clone();
        Change::Widget { id: "b".into(), to: Dest::Here, at: Pos::Before("a".into()) }.apply(&mut s);
        assert_eq!(ids(&s), "b(g) a(g) c d e");
        // Onto a lone widget's card: both get a new group, which takes the card's spot.
        let mut s = base.clone();
        Change::Widget { id: "d".into(), to: Dest::Card("w:c".into()), at: Pos::After("c".into()) }.apply(&mut s);
        let g = s.widgets[2].group.clone().unwrap();
        assert!(s.widgets.iter().all(|w| w.id != "d" || (w.place == Place::Bubble && w.group.as_deref() == Some(g.as_str()))));
        assert_eq!(ids(&s), format!("a(g) b(g) c({g}) d({g}) e"));
        assert_eq!(s.bubble_order[2], format!("g:{g}"));
        // Into a group, before one of its widgets.
        let mut s = base.clone();
        Change::Widget { id: "e".into(), to: Dest::Card("g:g".into()), at: Pos::Before("b".into()) }.apply(&mut s);
        assert_eq!((ids(&s).as_str(), s.widgets[1].place), ("a(g) e(g) b(g) c d", Place::Bubble));
        // Out of a group into a gap: a bubble of its own, there.
        let mut s = base.clone();
        Change::Widget { id: "a".into(), to: Dest::Own(vec!["w:a".into(), "main".into(), "g:g".into(), "w:c".into(), "tray".into()]), at: Pos::End }.apply(&mut s);
        assert_eq!((ids(&s).as_str(), s.bubble_order[0].as_str()), ("a b(g) c d e", "w:a"));
        // Into the bar / next to the tray: out of any card.
        let mut s = base.clone();
        Change::Widget { id: "b".into(), to: Dest::Tray, at: Pos::Before("e".into()) }.apply(&mut s);
        assert_eq!((ids(&s).as_str(), s.widgets[3].place), ("a(g) c d b e", Place::Tray));
        let mut s = base.clone();
        Change::Widget { id: "e".into(), to: Dest::Dock, at: Pos::End }.apply(&mut s);
        assert_eq!((ids(&s).as_str(), s.widgets[4].place), ("a(g) b(g) c d e", Place::Dock));
        // A widget that's gone changes nothing.
        let mut s = base.clone();
        Change::Widget { id: "x".into(), to: Dest::Dock, at: Pos::End }.apply(&mut s);
        assert_eq!(s, base);
        // A tray icon taken out (a battery "widget"): moved like a widget; dropped by the tray, it's
        // back in the tray, its bubble gone.
        let mut s = base.clone();
        s.widgets.push(WidgetInstance { id: "bat".into(), kind: "battery".into(), place: Place::Bubble, group: None, opts: Default::default() });
        s.bubble_order.insert(3, "w:bat".into());
        let out = s.clone();
        Change::Widget { id: "bat".into(), to: Dest::Card("w:c".into()), at: Pos::After("c".into()) }.apply(&mut s);
        assert!(s.widgets.iter().any(|w| w.id == "bat" && w.place == Place::Bubble && w.group.is_some()));
        let mut s = out.clone();
        Change::Widget { id: "bat".into(), to: Dest::Tray, at: Pos::End }.apply(&mut s);
        assert_eq!(s, base);
    }
}
