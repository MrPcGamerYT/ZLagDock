//! Z LAG Dock's own notifications panel (`notifyPanel: "Z LAG Dock"`): what a click on the clock or the
//! notifications bell opens instead of Windows' notification center and calendar. Two cards in the
//! context menu's look, against the bar at the monitor's right or left edge (`notifySide`), coming
//! in from the bar or from that edge (`notifyFrom`):
//! - the notification center's toasts (core's `notifications::list`, read on a worker thread
//!   whenever they change, open or not: Windows' WNF states say so, nothing polls), grouped by
//!   app, newest first. It comes in at once with that list (read again as it opens, in case). A click opens the app
//!   (`shell:AppsFolder\<AUMID>`) and removes the notification, as Windows does; × removes one, or
//!   an app's whole group from its heading; "Borrar todo" all of them. A heading's "…" turns the
//!   app's notifications off or opens Windows' notification settings. The bell button switches Do
//!   not disturb (core's `set_dnd`).
//! - six weeks (`notifyCalendar`), today marked, the month most of them are in named and the
//!   rest dimmed; ▲ ▼ move two weeks back / on (the rows slide by two), the date line folds it
//!   (remembered while Z LAG Dock runs).
//!
//! In Islands Z LAG Dock's own look pours out of the island its button is in (popups/pour.rs).
//!
//! Same life as Start (start.rs): one `Layered` window made on open and dropped after its
//! fade-out; it takes the focus, so Escape and `Msg::Deactivate` (a click anywhere else) close it.
//! It comes in once the first read is there (or `READY_WAIT` passed), so the cards arrive at their
//! size. Slint does the hit tests (the pointer is forwarded), its callbacks queue `Act`s that `msg`
//! runs; the wheel scrolls here, smoothly (Slint animates the offset).
// A toast's click, buttons and quick reply do what Windows' do (sources::toast `press`); an app
// without a toast activator (a UWP app) keeps its own buttons in Windows' panel: the list's foot
// says so then and opens it. ponytail: context menu items (an app's "Mute chat"...) and `system`
// buttons (snooze) aren't offered.
use crate::apps::Apps;
use crate::platform::{self, Layered, Msg, resample};
use crate::bar::layout::Seg;
use crate::popups::menu;
use crate::popups::pour::{self, Pour, Pours};
use crate::ui::{DayCell, NoteRow, NotifyUi, QuickAction};
use crate::widgets::clock;
use crate::widgets::grow::{Origin, RIM};
use zlagdock_core::settings::{Position, Settings};
use zlagdock_core::shell::apps as core;
use zlagdock_core::sources::notifications::{self, Note};
use zlagdock_core::sources::toast;
use slint::{ComponentHandle, Image, Model, ModelRc, Rgba8Pixel, SharedPixelBuffer, SharedString, Timer, TimerMode, VecModel};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HWND, POINT, RECT, SIZE};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;

/// Windows 10's quick actions (`notifyActions`, Settings' notifications page lists the same ids): id,
/// Segoe MDL2 Assets glyph, name (en, es), the URI it opens ("": it toggles Do not disturb).
/// ponytail: they open Windows' page for the thing; only Do not disturb toggles in place.
pub const ACTIONS: [(&str, &str, &str, &str, &str); 11] = [
    ("network", "\u{E701}", "Network", "Red", "ms-availablenetworks:"),
    ("focus", "\u{E708}", "Focus assist", "Asistente de concentración", ""),
    ("settings", "\u{E713}", "All settings", "Toda la configuración", "ms-settings:"),
    ("project", "\u{E7F4}", "Project", "Proyectar", "ms-settings-displays-topology:projection"),
    ("connect", "\u{E703}", "Connect", "Conectar", "ms-settings-connectabledevices:devicediscovery"),
    ("bluetooth", "\u{E702}", "Bluetooth", "Bluetooth", "ms-settings:bluetooth"),
    ("vpn", "\u{E705}", "VPN", "VPN", "ms-settings:network-vpn"),
    ("location", "\u{E81D}", "Location", "Ubicación", "ms-settings:privacy-location"),
    ("airplane", "\u{E709}", "Airplane mode", "Modo avión", "ms-settings:network-airplanemode"),
    ("hotspot", "\u{E704}", "Mobile hotspot", "Zona con cobertura móvil", "ms-settings:network-mobilehotspot"),
    ("snip", "\u{E7A8}", "Screen snip", "Recorte de pantalla", "ms-screenclip:"),
];

/// The cards' width (Windows 11's flyouts), and their distance from the bar and the screen edge.
const W: f32 = 360.0;
const MARGIN: f32 = 12.0;
/// Transparent room around the cards, for their shadow (notify.slint `pad`).
const PAD: f32 = 14.0;
/// The least height (logical px) it pours out of its island with: the calendar and a notification.
const ROOM: f32 = 520.0;
/// Windows 8.1's clock flyout (`notifyStyle: "win8"`): flat, against the bar and the screen's edge
/// (no margin, no shadow room); its width is a guess (the shell's, ~220 with the analog clock
/// beside the month, isn't reliably measured), made to fit the month's seven columns.
const W8: f32 = 300.0;
/// While open, the list is read again this often, only on a Windows without the WNF states that
/// tell Z LAG Dock of every change (core's `subscribe`).
const POLL: Duration = Duration::from_secs(2);
/// How long the panel waits for its first read before coming in anyway.
const READY_WAIT: Duration = Duration::from_millis(300);
/// The wheel: logical px a notch (120) scrolls.
const NOTCH: f32 = 96.0;
/// Two weeks slide in this far (two calendar rows, logical px) over this long.
const TURN_PX: f32 = 80.0;
const TURN: Duration = Duration::from_millis(150);

/// A click on the clock or the bell asked for the panel (widgets and the tray don't reach app.rs).
static WANT: AtomicBool = AtomicBool::new(false);
/// The worker's last read: None when Windows doesn't let Z LAG Dock read them.
static LIST: Mutex<Option<Option<Vec<Note>>>> = Mutex::new(None);

/// Hear every change of the notifications (core's WNF subscription): wakes the loop, which reads
/// them again (`Notify::frame`, banners.rs). Once, at start. False: this Windows can't tell.
pub fn listen() -> bool {
    notifications::subscribe(|| _ = slint::invoke_from_event_loop(|| {}))
}

/// Open or close the panel (from the clock's or the bell's click): app.rs picks it up.
pub fn request() {
    WANT.store(true, Ordering::Release);
    _ = slint::invoke_from_event_loop(|| {}); // wake the loop
}

pub fn take_request() -> bool {
    WANT.swap(false, Ordering::AcqRel)
}

/// Run `f` on a worker thread with COM (WinRT, the shell's objects).
fn worker(f: impl FnOnce() + Send + 'static) {
    if cfg!(test) {
        return; // not this PC's notifications
    }
    std::thread::spawn(move || {
        unsafe { _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
        f();
    });
}

/// A notification's part pressed (sources::toast `press`), on a worker: `go`, with what was typed.
fn press(l: &Line, go: Option<toast::Go>, text: Option<String>) {
    let (aumid, key, e) = (l.aumid.clone(), l.key.clone(), l.extra.clone().unwrap_or_default());
    worker(move || toast::press(&aumid, &key, &e, go.as_ref(), text.as_deref()));
}

/// Read the list on a worker thread, after removing `gone` (None: nothing; Some(empty): all).
fn fetch(gone: Option<Vec<u32>>) {
    worker(move || {
        // One at a time: "Clear all" removes them one by one and each removal starts a read; one
        // that read before the removals and stored after them brought them all back.
        static ONE: Mutex<()> = Mutex::new(());
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        match gone {
            Some(ids) if ids.is_empty() => notifications::remove(None),
            Some(ids) => ids.into_iter().for_each(|id| notifications::remove(Some(id))),
            None => {}
        }
        *LIST.lock().unwrap_or_else(|e| e.into_inner()) = Some(notifications::list());
        _ = slint::invoke_from_event_loop(|| {});
    });
}

enum Act {
    Dismiss(i32),
    Open(i32),
    Month(i32),
    Dnd,
    /// A heading's menu: the item picked, the heading's row.
    Menu(i32, i32),
    /// A notification's button: its row, the button.
    Press(i32, i32),
    /// A notification's quick reply sent: its row, the text.
    Reply(i32, String),
    /// A reply box was pressed: the panel makes sure it has the keyboard.
    Typing,
    /// A notification's chevron: its row.
    Fold(i32),
    /// Windows 10's links and quick actions: a URI to open.
    Launch(String),
    /// A stacked notification's "+N": its row.
    Unstack(i32),
}

/// What a row of the list stands for: a heading's app (every id of it) or one notification.
struct Line {
    ids: Vec<u32>,
    aumid: String,
    key: String,
    /// The heading shows the Apps folder's icon (else the toast's own logo, or nothing yet).
    has_icon: bool,
    /// A notification: its own click link and its buttons' (sources::toast).
    extra: Option<std::sync::Arc<toast::Extra>>,
}

struct Open {
    ui: NotifyUi,
    layer: Layered,
    /// Poured out of this island of the bar (Islands).
    pour: Option<(Seg, Pour)>,
    rows: Rc<VecModel<NoteRow>>,
    lines: Vec<Line>,
    acts: Rc<RefCell<Vec<Act>>>,
    lang: String,
    /// The first day shown (days since 1970-01-01), and the slide of the last change (when, which way).
    start: i64,
    turn: Option<(Instant, f32)>,
    /// Came in at: sizes animate (`live`) a moment later.
    shown_at: Option<Instant>,
    /// The list's scroll offset (logical px).
    scroll: f32,
    scale: f32,
    width: f32,
    hz: u32,
    /// Not shown yet: waits for the first read (`got`) or `READY_WAIT`.
    fresh: bool,
    got: bool,
    since: Instant,
    _poll: Timer,
}

#[derive(Default)]
pub struct Notify {
    open: Option<Open>,
    dying: Option<(Open, Instant)>,
    /// The last list read (kept between opens: it shows at once, the fresh one follows).
    notes: Vec<Note>,
    /// Windows doesn't let Z LAG Dock read them (the last read said so).
    denied: bool,
    /// The calendar folded to its date line (kept between opens).
    collapsed: bool,
    /// Windows 10's quick actions all shown ("Expand"), kept between openings like Windows does.
    actions_open: bool,
    /// The notifications folded to their first line (by id, kept while they live).
    folded: std::collections::HashSet<u32>,
    /// Apps whose notifications show one under the other; the rest stack under their newest
    /// (Windows 11's). Collapsed again each time the panel opens.
    unstacked: std::collections::HashSet<String>,
    /// The list is to be built again on the next frame (an app unstacked).
    refill: bool,
    closed: Option<Instant>,
    /// `notifications::changes()` when the list was last asked for.
    seen: u64,
    /// Asked for since start (`asked`), and a read came (`primed`): an open shows `notes` at once.
    asked: bool,
    primed: bool,
    /// Windows tells Z LAG Dock of every change (else the open panel polls).
    events: bool,
}

impl Open {
    /// The poured shape as it is now.
    fn pour_on(&mut self) {
        if let Some((_, p)) = &mut self.pour {
            // As tall as its cards at every moment: they have their own animations.
            self.layer.cast = Some(p.cast(self.ui.get_tall(), f32::INFINITY, self.scale));
        }
    }
}

impl Pours for Notify {
    fn each(&mut self, f: &mut dyn FnMut(Seg, &mut Pour, POINT, f32)) {
        // (Not before its list is there: it comes out at its size.)
        for o in self.open.iter_mut().filter(|o| !o.fresh).chain(self.dying.as_mut().map(|d| &mut d.0)) {
            if let Some((seg, p)) = &mut o.pour {
                f(*seg, p, o.layer.pos, o.scale);
            }
        }
    }
}

impl Notify {
    /// The clock or the bell was clicked: open on dock `at` (its bar at `bar`, screen px), or close.
    /// `from`: the island it's in (Islands) and its middle (screen x), to come out of there.
    pub fn toggle(&mut self, apps: &mut Apps, bar: RECT, from: Option<(Seg, Origin, i32)>, at: &menu::At, s: &Settings) {
        // The press on the clock already closed it (app.rs closes popups on any press on a dock):
        // that click must not open it again (start.rs `toggle`).
        let just_closed = self.closed.take().is_some_and(|t| t.elapsed() < Duration::from_millis(500));
        if self.open.is_some() {
            self.close();
            self.closed = None;
            return;
        }
        if !just_closed {
            self.show(apps, bar, from, at, s);
        }
    }

    pub fn show(&mut self, apps: &mut Apps, bar: RECT, from: Option<(Seg, Origin, i32)>, at: &menu::At, s: &Settings) {
        self.close();
        self.unstacked.clear();
        // A quick action may have opened Windows' Quick Settings: it goes, or the two overlap.
        if !cfg!(test) {
            crate::tray::close_quick_settings();
        }
        // Still on its way back into its island: it turns round from there.
        // (Its window goes once the new one is there.)
        let mut old = self.dying.take();
        let back = old.as_mut().and_then(|(o, _)| o.pour.take());
        fetch(None);
        let (ui, win) = platform::create(|| NotifyUi::new().unwrap());
        crate::ui::panel(&ui);
        // Windows 10's Action Center: square, against the screen's edge, in from the side.
        let win10 = s.notify_style == "win10" || (s.notify_template == "windows10" && s.notify_style == "modern");
        // Windows 7's clock flyout: the calendar alone, white in a glass frame.
        let win7 = s.notify_style == "win7";
        // Windows 8.1's clock flyout: the calendar alone, flat (its square corners are Panel's, ui.rs).
        let win8 = s.notify_style == "win8";
        // The design template (Settings → Notifications → Template): compact narrows the panel,
        // windows11/windows10 widen it to Windows' own 396.
        let pw = match s.notify_template.as_str() {
            "compact" => 300.0,
            "windows11" | "windows10" => 396.0,
            _ => W,
        };
        if win10 || win7 {
            ui.global::<crate::ui::Panel>().set_radius(if win7 { 4.0 } else { 0.0 });
        }
        ui.show().unwrap();
        let es = crate::lang::is_es(&s.lang);
        let t = crate::lang::tr(es);
        let left = s.notify_side == "left";
        let accent = crate::widgets::util::accent(s);
        // The others have a place and a look of their own.
        let from = from.filter(|_| s.notify_style == "modern" && !crate::ui::flat(s));
        let poured = from.and_then(|(seg, o, x)| {
            let (_, h) = pour::room(&o, at).filter(|r| r.0 >= pw && r.1 >= ROOM)?;
            let (pos, size, p) = Pour::new(&o, at, (pw, h), "", x);
            Some((pos, size, h, seg, p))
        });
        // (Poured out, it's the panels' dark: glass.rs `surface`.)
        let light = win7 || (poured.is_none() && crate::bar::glass::is_light(&s.glass));
        ui.set_colors(if win8 {
            menu::flyout_colors(accent)
        } else {
            let mut c = menu::colors(light, accent);
            if !light {
                // The hover panels' grey (ui.rs `panel`: Windows 11's #2b2b2b), not the menus' bluish one.
                c.bg = slint::Color::from_argb_u8(c.bg.alpha(), 0x2b, 0x2b, 0x2b);
            }
            c
        });
        ui.set_win7(win7);
        ui.set_win8(win8);
        ui.set_up(at.up);
        ui.set_left(left);
        // Attached (and 8.1's flat flyout): no margin nor shadow room.
        let (margin, pad) = if win10 || win8 { (0.0, 0.0) } else { (MARGIN, PAD) };
        ui.set_attached(win10);
        ui.set_from_edge(win10 || s.notify_from == "edge");
        ui.set_pad(pad);
        ui.set_heading(t("Notifications", "Notificaciones").into());
        ui.set_manage_label(t("Manage notifications", "Administrar notificaciones").into());
        ui.set_clear_all_label(t("Clear all notifications", "Borrar todas las notificaciones").into());
        ui.set_expand_label(t("Expand", "Expandir").into());
        ui.set_collapse_label(t("Collapse", "Contraer").into());
        let acts: Vec<QuickAction> = s
            .notify_actions
            .iter()
            .filter_map(|id| ACTIONS.iter().find(|a| a.0 == id))
            .map(|a| QuickAction { glyph: a.1.into(), label: t(a.2, a.3).into(), uri: a.4.into(), dnd: a.4.is_empty() })
            .collect();
        ui.set_actions(ModelRc::new(VecModel::from(acts)));
        ui.set_actions_open(self.actions_open);
        ui.set_clear_label(t("Clear all", "Borrar todo").into());
        ui.set_mute_label(t("Turn off all notifications for ", "Desactivar todas las notificaciones de ").into());
        ui.set_settings_label(t("Go to notification settings", "Ir a la configuración de notificaciones").into());
        ui.set_dnd(notifications::dnd().unwrap_or(false));
        ui.set_calendar(win7 || win8 || s.notify_calendar);
        ui.set_datetime_label(t("Change date and time settings...", "Cambiar la configuración de fecha y hora...").into());
        ui.set_collapsed(self.collapsed);
        let rows = Rc::new(VecModel::default());
        ui.set_rows(ModelRc::from(rows.clone()));
        let acts: Rc<RefCell<Vec<Act>>> = Default::default();
        let q = acts.clone();
        ui.on_dismiss(move |i| q.borrow_mut().push(Act::Dismiss(i)));
        let q = acts.clone();
        ui.on_open(move |i| q.borrow_mut().push(Act::Open(i)));
        let q = acts.clone();
        ui.on_month(move |d| q.borrow_mut().push(Act::Month(d)));
        let q = acts.clone();
        ui.on_press(move |i, k| q.borrow_mut().push(Act::Press(i, k)));
        let q = acts.clone();
        ui.on_reply(move |i, t| q.borrow_mut().push(Act::Reply(i, t.into())));
        let q = acts.clone();
        ui.on_typing(move || q.borrow_mut().push(Act::Typing));
        let q = acts.clone();
        ui.on_fold(move |i| q.borrow_mut().push(Act::Fold(i)));
        let q = acts.clone();
        ui.on_toggle_dnd(move || q.borrow_mut().push(Act::Dnd));
        let q = acts.clone();
        ui.on_launch(move |u| q.borrow_mut().push(Act::Launch(u.into())));
        let q = acts.clone();
        ui.on_unstack(move |i| q.borrow_mut().push(Act::Unstack(i)));
        ui.set_stack_label(t(" notifications", " notificaciones").into());
        let q = acts.clone();
        let w = ui.as_weak();
        // The heading's row, read now: the menu closes (menu-row = -1) right after this.
        ui.on_menu_pick(move |k| q.borrow_mut().push(Act::Menu(k, w.upgrade().map_or(-1, |u| u.get_menu_row()))));
        // Against the bar, at the monitor's right (left) edge; as tall as the room up to the far edge.
        let k = at.scale;
        let px = |v: f32| (v * k).round() as i32;
        // A bar at the left or right edge: the monitor's whole height, beside the bar on its side.
        let (top, bottom) = if at.edge.vertical() {
            (at.mon.top + px(margin - pad), at.mon.bottom - px(margin - pad))
        } else if at.up {
            (at.mon.top + px(margin - pad), bar.top - px(margin - pad))
        } else {
            (bar.bottom + px(margin - pad), at.mon.bottom - px(margin - pad))
        };
        // Windows 10's Action Center is 396 wide.
        let size = SIZE { cx: px(if win10 { 396.0 } else if win8 { W8 } else { pw } + 2.0 * pad), cy: bottom - top };
        let x = match at.edge {
            Position::Left if left => bar.right + px(margin - pad),
            Position::Right if !left => bar.left - px(margin - pad) - size.cx,
            _ if left => at.mon.left + px(margin - pad),
            _ => at.mon.right - px(margin - pad) - size.cx,
        };
        #[cfg(not(test))]
        let mut layer = Layered::new(win);
        #[cfg(test)]
        let mut layer = Layered::headless(win);
        let mut pour = None;
        let (pos, size) = match poured {
            Some((pos, size, h, seg, mut p)) => {
                if let Some((_, b)) = back.filter(|b| b.0 == seg && b.1.dock == p.dock) {
                    p.g = b.g;
                    p.g.head(1.0);
                }
                ui.set_poured(true);
                ui.set_box_x(p.panel[0] + RIM);
                ui.set_box_y(if p.up { p.panel[3] - RIM } else { p.panel[1] + RIM });
                ui.set_box_w(pw);
                ui.set_box_h(h);
                layer.cast = Some(p.closed());
                pour = Some((seg, p));
                (pos, size)
            }
            None => (POINT { x, y: top }, size),
        };
        layer.place(pos, size, k);
        layer.show(true);
        layer.take_focus();
        layer.activate();
        if let Some((_, p)) = &pour {
            layer.show_under(p.dock); // the bar's icons go over the neck
        }
        drop(old);
        let poll = Timer::default();
        if !self.events {
            poll.start(TimerMode::Repeated, POLL, || fetch(None));
        }
        // The current month's weeks, as Windows opens them.
        let (_, y, m) = clock::today(&s.lang);
        let start = days(y, m, 1) - clock::month(&s.lang, y, m).lead as i64;
        let now = Instant::now();
        self.open = Some(Open { ui, layer, pour, rows, lines: Vec::new(), acts, lang: s.lang.clone(), start, turn: None, shown_at: None, scroll: 0.0, scale: k, width: pw, hz: at.hz, fresh: true, got: false, since: now, _poll: poll });
        self.month(0);
        self.fill(apps);
    }

    pub fn close(&mut self) {
        if let Some(mut o) = self.open.take() {
            self.closed = Some(Instant::now());
            self.collapsed = o.ui.get_collapsed();
            self.actions_open = o.ui.get_actions_open();
            if !o.fresh {
                o.ui.set_shown(false);
                o.ui.set_menu_row(-1);
                if let Some((_, p)) = &mut o.pour {
                    p.g.head(0.0);
                }
                o.layer.click_through();
                self.dying = Some((o, Instant::now()));
            }
        }
    }

    /// Windows tells Z LAG Dock of every change of the notifications (`listen`).
    pub fn set_events(&mut self, on: bool) {
        self.events = on;
    }

    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    pub fn owns(&self, h: HWND) -> bool {
        self.open.as_ref().is_some_and(|o| o.layer.hwnd == h)
    }

    /// Input on its window: Slint gets the pointer; its callbacks run here. The wheel scrolls the list.
    pub fn msg(&mut self, m: Msg) {
        let Some(o) = self.open.as_mut() else { return };
        let mut close = matches!(m, Msg::Deactivate);
        match m {
            // Over the calendar: its weeks, as Windows' (up: earlier).
            Msg::Wheel(d, _, y) if y as f32 / o.scale >= o.ui.get_cal_top() => {
                o.acts.borrow_mut().push(Act::Month(if d > 0 { -1 } else { 1 }));
            }
            Msg::Wheel(d, ..) => {
                let max = o.ui.get_max_scroll();
                o.scroll = (o.scroll - d as f32 * NOTCH / 120.0).clamp(0.0, max.max(0.0));
                o.ui.set_scroll(o.scroll);
                o.layer.render(); // starts it: from then on `animating` keeps the frames coming
            }
            // Escape closes the "…" menu first.
            Msg::Key(k) if k == VK_ESCAPE.0 as u32 => {
                if o.ui.get_menu_row() >= 0 {
                    o.ui.set_menu_row(-1);
                } else {
                    close = true;
                }
            }
            // The rest to a quick reply's box (the one pressed, if any).
            Msg::Key(k) => o.layer.key(k, true),
            Msg::KeyUp(k) => o.layer.key(k, false),
            Msg::Char(c) => o.layer.char_unit(c),
            _ => o.layer.forward(m, o.scale),
        }
        let acts: Vec<Act> = o.acts.borrow_mut().drain(..).collect();
        for a in acts {
            let Some(o) = self.open.as_ref() else { break };
            match a {
                Act::Month(d) => self.month(d),
                Act::Dnd => {
                    let on = !o.ui.get_dnd();
                    o.ui.set_dnd(on); // at once; the next read confirms it
                    worker(move || notifications::set_dnd(on));
                }
                Act::Dismiss(-1) => {
                    self.fold(|_| true);
                    fetch(Some(Vec::new()));
                }
                Act::Dismiss(i) => {
                    let Some(ids) = o.lines.get(i as usize).map(|l| l.ids.clone()) else { continue };
                    self.fold(|n| ids.contains(&n.id));
                    fetch(Some(ids));
                }
                // No access: Windows' page that grants it.
                Act::Open(-1) => {
                    core::launch("ms-settings:privacy-notifications".into());
                    close = true;
                }
                // The foot: Windows' own panel, for its buttons and replies.
                Act::Open(-2) => {
                    core::launch("ms-actioncenter:".into());
                    close = true;
                }
                // What Windows' click does (its link, the app's own), else the app; it's done
                // with, as in Windows.
                Act::Open(i) => {
                    let Some(l) = o.lines.get(i as usize) else { continue };
                    press(l, l.extra.as_ref().and_then(|e| e.launch.clone()), None);
                    fetch(Some(l.ids.clone()));
                    close = true;
                }
                Act::Typing => {
                    o.layer.take_focus();
                    o.layer.activate();
                }
                // A quick reply: the app takes it, the notification goes (the panel stays).
                Act::Reply(i, t) => {
                    let Some(l) = o.lines.get(i as usize) else { continue };
                    let ids = l.ids.clone();
                    press(l, l.extra.as_ref().and_then(|e| e.reply.as_ref()).map(|r| toast::Go::App(r.args.clone())), Some(t));
                    self.fold(|n| ids.contains(&n.id));
                    fetch(Some(ids));
                }
                Act::Fold(i) => {
                    let Some(&id) = o.lines.get(i as usize).and_then(|l| l.ids.first()) else { continue };
                    let on = !self.folded.remove(&id);
                    if on {
                        self.folded.insert(id);
                    }
                    let Some(o) = self.open.as_ref() else { break };
                    if let Some(mut row) = o.rows.row_data(i as usize) {
                        row.folded = on;
                        o.rows.set_row_data(i as usize, row);
                    }
                }
                Act::Press(i, k) => {
                    let Some(l) = o.lines.get(i as usize) else { continue };
                    if let Some((_, go)) = l.extra.as_ref().and_then(|e| e.buttons.get(k as usize).cloned()) {
                        press(l, Some(go), None);
                        fetch(Some(l.ids.clone()));
                        close = true;
                    }
                }
                Act::Menu(0, row) => {
                    if let Some(a) = o.lines.get(row as usize).map(|l| l.aumid.clone()).filter(|a| !a.is_empty()) {
                        worker(move || notifications::set_app_enabled(&a, false));
                    }
                }
                Act::Menu(..) => {
                    core::launch("ms-settings:notifications".into());
                    close = true;
                }
                Act::Launch(u) => {
                    core::launch(u);
                    close = true;
                }
                Act::Unstack(i) => {
                    if let Some(l) = o.lines.get(i as usize) {
                        self.unstacked.insert(l.aumid.clone());
                        self.refill = true;
                    }
                }
            }
        }
        if close {
            self.close();
        }
    }

    /// The notifications `gone` were removed: they fold away now (the next read drops them).
    fn fold(&mut self, gone: impl Fn(&Note) -> bool) {
        self.notes.retain(|n| !gone(n));
        let Some(o) = &self.open else { return };
        let keep: Vec<u32> = self.notes.iter().map(|n| n.id).collect();
        for (r, l) in o.lines.iter().enumerate() {
            if !l.ids.iter().any(|id| keep.contains(id))
                && let Some(mut row) = o.rows.row_data(r)
            {
                row.gone = true;
                o.rows.set_row_data(r, row);
            }
        }
    }

    /// The weeks `2 d` weeks from the ones shown (0: draw them); a change slides them by two rows.
    fn month(&mut self, d: i32) {
        let Some(o) = self.open.as_mut() else { return };
        o.start += 14 * d as i64;
        // Named after the month of the 4th row's first day (the one most rows are in).
        let (ty, tm, _) = civil(o.start + 21);
        let cur = clock::month(&o.lang, ty, tm);
        let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
        let today = days(t.wYear, t.wMonth, t.wDay);
        let cells: Vec<DayCell> = (0..70)
            .map(|k| {
                let n = o.start - 14 + k;
                let (y, m, day) = civil(n);
                DayCell { day: day as i32, inside: (y, m) == (ty, tm), now: n == today }
            })
            .collect();
        let ui = &o.ui;
        ui.set_date_line(clock::today(&o.lang).0.into());
        ui.set_month_title(cur.title.into());
        ui.set_heads(ModelRc::new(VecModel::from(cur.heads.iter().map(SharedString::from).collect::<Vec<_>>())));
        ui.set_cells(ModelRc::new(VecModel::from(cells)));
        if d != 0 {
            o.turn = Some((Instant::now(), d.signum() as f32));
            o.ui.set_shift(d.signum() as f32 * TURN_PX);
        }
    }

    /// The list from `notes`: a heading per app (in the order of its newest), its notifications under it.
    fn fill(&mut self, apps: &mut Apps) {
        let Some(o) = self.open.as_mut() else { return };
        let es = crate::lang::is_es(&o.lang);
        let t = crate::lang::tr(es);
        // Folds of notifications that are gone go too.
        self.folded.retain(|id| self.notes.iter().any(|n| n.id == *id));
        o.ui.set_empty_link(self.denied);
        o.ui.set_empty(if !self.denied { t("No new notifications", "No hay notificaciones nuevas") } else { t("Z LAG Dock can't read your notifications. Click to allow it in Windows' settings.", "Z LAG Dock no puede leer las notificaciones. Haz clic para permitirlo en la configuración de Windows.") }.into());
        let mut order: Vec<&str> = Vec::new();
        for n in &self.notes {
            if !order.contains(&n.aumid.as_str()) {
                order.push(&n.aumid);
            }
        }
        let px = (20.0 * o.scale).round() as u32;
        let (mut rows, mut lines) = (Vec::new(), Vec::new());
        for a in order {
            let group: Vec<&Note> = self.notes.iter().filter(|n| n.aumid == a).collect();
            let key = if a.is_empty() { String::new() } else { format!("shell:AppsFolder\\{a}") };
            let icon = if key.is_empty() { Image::default() } else { apps.icon(&key) };
            let has_icon = icon.size().width > 0;
            // Not in the Apps folder (Windows Security...): the toast's own logo.
            let img = match &group[0].logo {
                _ if has_icon => resample::square(&icon, px),
                Some(l) => resample::square(&Image::from_rgba8(SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(&l.2, l.0, l.1)), px),
                None => Image::default(),
            };
            rows.push(NoteRow { head: true, app: group[0].app.as_str().into(), img, ..Default::default() });
            lines.push(Line { ids: group.iter().map(|n| n.id).collect(), aumid: a.to_string(), key: key.clone(), has_icon, extra: None });
            // More than one and not unstacked: the newest shows, the others stack under it ("+N").
            let stacked = if self.unstacked.contains(a) { 0 } else { group.len() - 1 };
            let shown = group.len() - stacked;
            for n in group.into_iter().take(shown) {
                let title = n.lines.first().cloned().unwrap_or_else(|| n.app.clone());
                let body = n.lines.iter().skip(1).cloned().collect::<Vec<_>>().join("\n");
                let e = &n.extra;
                // The picture at the card's width: the list's and the card's padding off the panel's.
                let (pic, ratio) = match &e.pic {
                    Some(p) => {
                        let w = ((o.width - 16.0 - 22.0) * o.scale).round() as u32;
                        let h = ((p.1 as f32 * w as f32 / p.0 as f32).round() as u32).max(1);
                        (Image::from_rgba8(resample::resize(&p.2, p.0, p.1, w, h)), p.1 as f32 / p.0 as f32)
                    }
                    None => (Image::default(), 0.0),
                };
                let buttons: Vec<SharedString> = e.buttons.iter().map(|b| SharedString::from(b.0.as_str())).collect();
                // Something to fold: a picture, buttons, a reply box or more than a line of text.
                let more = ratio > 0.0 || !buttons.is_empty() || e.reply.is_some() || body.contains('\n') || body.chars().count() > 48;
                let folded = more && self.folded.contains(&n.id);
                let (hint, send) = e.reply.as_ref().map(|r| (r.hint.as_str().into(), r.send.as_str().into())).unwrap_or_default();
                rows.push(NoteRow { title: title.into(), body: body.into(), time: clock::stamp(&o.lang, &n.when).into(), pic, ratio, buttons: ModelRc::new(VecModel::from(buttons)), hint, send, more, folded, stack: stacked as i32, ..Default::default() });
                lines.push(Line { ids: vec![n.id], aumid: a.to_string(), key: key.clone(), has_icon: true, extra: Some(e.clone()) });
            }
        }
        o.rows.set_vec(rows);
        o.lines = lines;
        // The foot only while some notification has parts that only Windows' panel can press.
        let held = self.notes.iter().any(|n| n.extra.held);
        o.ui.set_foot(if held { t("Some buttons are only in the Windows panel. Click to open it.", "Algunos botones solo están en el panel de Windows. Haz clic para abrirlo.") } else { "" }.into());
    }

    /// App icons arrived (app.rs `refresh_tiles`): the headings that had none get theirs.
    pub fn icons(&mut self, apps: &mut Apps) {
        let Some(o) = &mut self.open else { return };
        let px = (20.0 * o.scale).round() as u32;
        for (r, l) in o.lines.iter_mut().enumerate() {
            if l.has_icon || l.key.is_empty() {
                continue;
            }
            let img = apps.icon(&l.key);
            if img.size().width > 0
                && let Some(mut row) = o.rows.row_data(r)
            {
                l.has_icon = true;
                row.img = resample::square(&img, px);
                o.rows.set_row_data(r, row);
            }
        }
    }

    /// Each frame. `on`: Z LAG Dock's panel is the one in use (its list is kept current meanwhile).
    pub fn frame(&mut self, apps: &mut Apps, on: bool) {
        // The list changed (or was never read): read it again, open or not.
        let n = notifications::changes();
        if on && (!self.asked || n != self.seen) {
            (self.asked, self.seen) = (true, n);
            fetch(None);
        }
        if let Some(list) = LIST.lock().unwrap_or_else(|e| e.into_inner()).take() {
            self.primed = true;
            self.denied = list.is_none();
            let list = list.unwrap_or_default();
            let first = self.open.as_ref().is_some_and(|o| !o.got);
            if list != self.notes || first {
                self.notes = list;
                self.fill(apps);
            }
            if let Some(o) = &mut self.open {
                o.got = true;
                o.ui.set_dnd(notifications::dnd().unwrap_or(false));
            }
        }
        if let Some((d, since)) = &mut self.dying {
            d.pour_on();
            d.layer.render();
            if d.pour.as_ref().map_or(since.elapsed() >= Duration::from_millis(280), |p| p.1.g.gone()) {
                self.dying = None;
            }
        }
        if std::mem::take(&mut self.refill) {
            self.fill(apps);
        }
        let Some(o) = &mut self.open else { return };
        // The month sliding in: ease-out from `TURN_PX` away, faded, to rest.
        if let Some((at, dir)) = o.turn {
            let t = (at.elapsed().as_secs_f32() / TURN.as_secs_f32()).min(1.0);
            let left = (1.0 - t).powi(3);
            o.ui.set_shift(dir * TURN_PX * left);
            if t >= 1.0 {
                o.turn = None;
            }
        }
        // The list got shorter (dismissed, read again): keep the offset inside it.
        let max = o.ui.get_max_scroll().max(0.0);
        if o.scroll > max {
            o.scroll = max;
            o.ui.set_scroll(max);
        }
        o.pour_on();
        o.layer.render();
        // In at once with the list kept current; else once the first read is there.
        if o.fresh && (o.got || self.primed || o.since.elapsed() >= READY_WAIT) {
            o.fresh = false;
            o.ui.set_shown(true);
            o.shown_at = Some(Instant::now());
        }
        // In: from now on a change of size animates.
        if o.shown_at.is_some_and(|t| t.elapsed() >= Duration::from_millis(300)) {
            o.shown_at = None;
            o.ui.set_live(true);
        }
    }

    /// The refresh rate to animate at while something moves (None: still).
    pub fn animating(&self) -> Option<u32> {
        self.open.as_ref().filter(|o| o.fresh || o.pour.as_ref().is_some_and(|p| p.1.g.moving()) || o.turn.is_some() || o.shown_at.is_some() || o.layer.win.has_active_animations()).map(|o| o.hz).or(self.dying.as_ref().map(|d| d.0.hz))
    }
}

/// Days since 1970-01-01 of a date (proleptic Gregorian; H. Hinnant's `days_from_civil`).
pub(crate) fn days(y: u16, m: u16, d: u16) -> i64 {
    let (m, d) = (m as i64, d as i64);
    let y = y as i64 - (m <= 2) as i64;
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

/// The date of a day count from [`days`].
pub(crate) fn civil(z: i64) -> (u16, u16, u16) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    ((yoe + era * 400 + (m <= 2) as i64) as u16, m as u16, d as u16)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The panel out of the bell's island as PNGs, with invented notifications (`start_shots` tells how
    /// to run it): on its way, there, going back.
    #[test]
    #[ignore = "writes pictures, for a person to look at"]
    fn notify_shots() {
        crate::settings_app::headless::in_memory();
        let mut apps = Apps::new(64);
        let now = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
        let note = |id: u32, app: &str, title: &str, body: &str| Note { id, stamp: 0, app: app.into(), aumid: String::new(), lines: vec![title.into(), body.into()], when: now, logo: None, extra: Default::default() };
        let few = vec![note(1, "Correo", "Jane Doe", "¿Quedamos el jueves para ver los planos?")];
        let many: Vec<Note> = (0..9).map(|i| Note { aumid: format!("app{i}"), ..note(i, ["Correo", "Calendario", "Mensajes"][i as usize % 3], "Reunión con ACME", "Sala 2, dentro de quince minutos.\nLleva el portátil y el presupuesto.") }).collect();
        // Its name, the island (left, right) and where the bell is, ms since the click (under 0: since the
        // one that closes it), the bar at the top, the notifications, with the calendar.
        for (name, (left, right, x), ms, top, notes, calendar) in [
            ("1", (1700, 1904, 1720), 40, false, &few, true),
            ("2", (1700, 1904, 1720), 90, false, &few, true),
            ("3", (1700, 1904, 1720), 160, false, &few, true),
            ("open", (1700, 1904, 1720), 2000, false, &few, true),
            ("back", (1700, 1904, 1720), -70, false, &few, true),
            ("last-1", (1500, 1560, 1530), -130, false, &few, true),
            ("last-2", (1500, 1560, 1530), -170, false, &few, true),
            ("last-3", (1500, 1560, 1530), -210, false, &few, true),
            ("last-4", (1500, 1560, 1530), -260, false, &few, true),
            ("last-5", (1700, 1904, 1720), -170, false, &few, true),
            ("last-6", (1700, 1904, 1720), -210, false, &few, true),
            ("many", (1700, 1904, 1720), 2000, false, &many, true),
            ("none", (900, 940, 920), 2000, false, &vec![], true),
            ("top", (1700, 1904, 1720), 2000, true, &few, true),
            ("list", (1300, 1904, 1500), 2000, false, &many[..2].to_vec(), false),
        ] {
            let s = Settings { lang: "es".into(), notify_calendar: calendar, ..zlagdock_core::settings::parse(None) };
            crate::ui::set_panel_look(&s);
            let mon = RECT { left: 0, top: 0, right: 1920, bottom: 1080 };
            let (bar, rect) = if top { (RECT { bottom: 48, ..mon }, RECT { left, right, top: 6, bottom: 42 }) } else { (RECT { top: 1032, ..mon }, RECT { left, right, top: 1038, bottom: 1074 }) };
            let from = Origin { dock: HWND::default(), rect, radius: 17.0, bg: slint::Color::from_rgb_u8(24, 25, 30) };
            let edge = if top { Position::Top } else { Position::Bottom };
            let mut n = Notify { notes: notes.clone(), primed: true, asked: true, seen: notifications::changes(), ..Default::default() };
            n.show(&mut apps, bar, Some((Seg::Tray, from, x)), &menu::At { dock: "main".into(), mon, scale: 1.0, hz: 60, up: !top, edge }, &s);
            for _ in 0..25 {
                slint::platform::update_timers_and_animations();
                n.frame(&mut apps, true);
                std::thread::sleep(Duration::from_millis(16));
            }
            let mut now = Instant::now();
            let mut go = |n: &mut Notify, ms: i32| {
                for _ in 0..ms / 8 {
                    now += Duration::from_millis(8);
                    n.pour_step(now);
                }
            };
            go(&mut n, if ms < 0 { 2000 } else { ms });
            if ms < 0 {
                n.close();
                go(&mut n, -ms);
            }
            for _ in 0..3 {
                slint::platform::update_timers_and_animations();
                n.frame(&mut apps, true);
            }
            let o = n.open.as_ref().or(n.dying.as_ref().map(|d| &d.0)).unwrap();
            crate::popups::pour::tests::picture(&format!("notify-{name}"), (1920, 1080), bar, Some(rect), &o.layer);
        }
    }

    #[test]
    fn dates() {
        assert_eq!(days(1970, 1, 1), 0);
        assert_eq!(days(2026, 12, 1) - days(2026, 11, 30), 1);
        assert_eq!(days(2024, 3, 1) - days(2024, 2, 28), 2); // leap year
        for n in [-1, 0, 59, 20_000, 20_788] {
            let (y, m, d) = civil(n);
            assert_eq!(days(y, m, d), n);
        }
        assert_eq!(civil(days(2027, 1, 4)), (2027, 1, 4));
    }
}
