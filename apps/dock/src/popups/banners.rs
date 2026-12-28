//! Z LAG Dock's notification banners (`notifyBanners: "Z LAG Dock"`): what pops up as a notification
//! arrives, in place of Windows' banner, in a screen corner (`notifyCorner`) of the main monitor.
//!
//! - Windows' banners go off per app, as each app's "Show notification banners" switch does
//!   (core's `hide_banners`): the notifications still reach the notification center. Which apps
//!   Z LAG Dock switched is kept in state.json (`bannersOff`) and given back when the setting goes back
//!   to Windows and whenever Z LAG Dock stops ([`give_back`]: on exit, after a crash or a kill through
//!   `--restore-taskbar`, which the installer runs); the next start takes them again. An app that
//!   never notified has no switch yet: its first banner is Windows', then it's turned off.
//! - Arrivals cost nothing while none come: core's `subscribe` (notify.rs `listen`) is a kernel
//!   subscription (WNF) that wakes the loop as a notification comes or goes; only then the list is
//!   read on a worker thread and the new ids get a banner. Nothing polls.
//! - One banner at a time, as Windows; the others wait their turn (`QUEUE` at most). Each stays
//!   Windows' time (Ease of Access "Dismiss notifications after"), longer while the pointer is on it. None while Do not disturb is on, a fullscreen app or
//!   a presentation runs (Windows holds its own back then too), or Z LAG Dock's panel is open.
//! - A click, a button or a quick reply does what Windows' does (sources::toast `press`: its link,
//!   the app's own activator, else the app opens) and removes the notification; × only closes the
//!   banner (it stays in the notification center, as in Windows).
//!
//! One `Layered` window holds the stack, made with the first banner and dropped after the last
//! goes. It takes the focus only when its reply box is pressed (the keys go to the box, Escape
//! closes it; the banner stays while it has it). Its transparent rest lets the pointer through.
// ponytail: no "…" menu on a banner (mute the app, settings): the panel's heading has it.
use crate::apps::Apps;
use crate::bar::dock::Dock;
use crate::platform::{self, Layered, Msg, resample};
use crate::popups::menu;
use crate::ui::{Banner, BannersUi};
use zlagdock_core::settings::{self, Settings};
use zlagdock_core::shell::apps as core;
use zlagdock_core::sources::notifications::{self, Note};
use zlagdock_core::sources::toast;
use slint::{ComponentHandle, Image, Model, ModelRc, Rgba8Pixel, SharedPixelBuffer, SharedString, VecModel};
use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HWND, POINT, SIZE};

/// The banner's width (Windows 11's), and its distance from the bar and the screen's edges.
const W: f32 = 364.0;
const MARGIN: f32 = 12.0;
/// Windows 8.1's toast (`notifyBannerStyle: "win8"`): 385 x 90, flat against the screen's top right
/// corner (the shell's measured margin isn't known: none), no shadow room, at least 7 s on screen.
const W8: f32 = 385.0;
const MARGIN8: f32 = 0.0;
const STAY8: Duration = Duration::from_secs(7);
/// Transparent room around the stack, for the shadow (banners.slint `pad`).
const PAD: f32 = 14.0;
/// The window's height: room for the tallest banner (the rest of it is transparent).
const H: f32 = 600.0;
/// Notifications waiting for their banner (one shows at a time): the newest this many.
const QUEUE: usize = 3;
/// While the pointer is on the stack, every banner stays at least this much longer.
const HOVER_KEEP: Duration = Duration::from_secs(2);
/// A toast's callback can come before the list has it: read again this much later, at most
/// `RETRIES` times (the list can take a moment to show a notification that just arrived).
const RETRY: Duration = Duration::from_millis(400);
const RETRIES: u8 = 10;
/// A banner going out is removed after its animation.
const OUT: Duration = Duration::from_millis(300);

/// The worker's last read (None inside: Windows doesn't let Z LAG Dock read them).
static READ: Mutex<Option<Option<Vec<Note>>>> = Mutex::new(None);
/// A worker is reading the list now: only one at a time, so an older read can't replace a newer one.
static READING: AtomicBool = AtomicBool::new(false);

/// Reads the list on a worker (`false`: a read is still running; ask again when it wakes the loop).
fn read() -> bool {
    if READING.swap(true, Ordering::AcqRel) {
        return false;
    }
    std::thread::spawn(|| {
        unsafe { _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
        let list = std::panic::catch_unwind(notifications::list).unwrap_or(None);
        *READ.lock().unwrap_or_else(|e| e.into_inner()) = Some(list);
        READING.store(false, Ordering::Release); // before waking: the next read may start at once
        _ = slint::invoke_from_event_loop(|| {});
    });
    true
}

/// Gives Windows its banners and its notification sound back (Z LAG Dock is stopping, or stopped
/// without doing it). Cheap when there's nothing to give back.
pub fn give_back() {
    let st = settings::load_state();
    if st.banners_off.is_empty() && !st.sound_taken {
        return;
    }
    notifications::show_banners(&st.banners_off);
    if st.sound_taken {
        notifications::set_sound(st.sound_was.as_deref());
    }
    _ = settings::update_state(|s| {
        s.banners_off.retain(|a| !st.banners_off.contains(a));
        (s.sound_taken, s.sound_was) = (false, None);
    });
}

/// The notification sound from the settings (at start and on every change): Windows' own value,
/// which it reads as each notification plays; nothing of Z LAG Dock's runs for it.
pub fn set_sound(s: &Settings) {
    let st = settings::load_state();
    let want = match s.notify_sound.as_str() {
        "" => {
            if st.sound_taken {
                notifications::set_sound(st.sound_was.as_deref());
                _ = settings::update_state(|s| (s.sound_taken, s.sound_was) = (false, None));
            }
            return;
        }
        "none" => String::new(),
        f => f.to_string(),
    };
    // Not remembered, not taken: Windows' couldn't be given back.
    if !st.sound_taken && settings::update_state(|s| (s.sound_taken, s.sound_was) = (true, notifications::sound())).is_err() {
        return;
    }
    if notifications::sound().as_deref() != Some(want.as_str()) {
        notifications::set_sound(Some(&want));
    }
}

/// Apps whose banners a worker turned off, for the main thread to remember.
static TAKEN: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Windows' banners off for every app with notification settings and every app Start lists (one
/// that never notified has no settings yet: made now, so its first notification is Z LAG Dock's too).
/// On a worker: the Apps folder takes ~100 ms.
fn take_all() {
    worker(|| {
        let apps = core::all_apps();
        let ids: Vec<&str> = apps.iter().filter_map(|a| a.1.strip_prefix("shell:AppsFolder\\")).collect();
        let changed = notifications::hide_banners(&ids);
        TAKEN.lock().unwrap_or_else(|e| e.into_inner()).extend(changed);
        _ = slint::invoke_from_event_loop(|| {});
    });
}

/// Windows' banners off for `apps`, remembered.
fn take_banners(apps: &[&str]) {
    remember(notifications::hide_banners(apps));
}

/// Remembers which apps' banners Z LAG Dock turned off.
fn remember(changed: Vec<String>) {
    if changed.is_empty() {
        return;
    }
    _ = settings::update_state(|st| {
        for a in changed {
            if !st.banners_off.contains(&a) {
                st.banners_off.push(a);
            }
        }
    });
}

/// Windows would hold a banner back now: Do not disturb, a fullscreen app (`full`: the bar hid for
/// one), a presentation, the screen locked. The shell's answer is 0 (none) while Z LAG Dock is the
/// taskbar, so only its explicit states count.
pub fn quiet(full: bool) -> bool {
    use windows::Win32::UI::Shell::{QUNS_BUSY, QUNS_NOT_PRESENT, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN, SHQueryUserNotificationState};
    full || notifications::dnd().unwrap_or(false) || unsafe { SHQueryUserNotificationState() }.is_ok_and(|q| [QUNS_NOT_PRESENT, QUNS_BUSY, QUNS_RUNNING_D3D_FULL_SCREEN, QUNS_PRESENTATION_MODE].contains(&q))
}

/// How long a banner stays: Windows' own setting (seconds), 5 by default; 7 s at least for
/// Windows 8.1's toast (`win8`: the standard toast's time).
fn stay(win8: bool) -> Duration {
    use windows::Win32::UI::WindowsAndMessaging::{SPI_GETMESSAGEDURATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW};
    let mut s = 5u32;
    unsafe { _ = SystemParametersInfoW(SPI_GETMESSAGEDURATION, 0, Some((&raw mut s).cast()), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)) };
    let d = Duration::from_secs(s.clamp(3, 300) as u64);
    if win8 { d.max(STAY8) } else { d }
}

enum Act {
    Open(i32),
    Dismiss(i32),
    Press(i32, i32),
    /// The "…" menu: the item picked, the banner's row.
    Menu(i32, i32),
    /// Its quick reply sent: its row, the text.
    Reply(i32, String),
    /// Its reply box was pressed: the window takes the keyboard.
    Typing,
}

/// One banner, beside its row of the model.
struct Item {
    id: u32,
    key: String,
    aumid: String,
    /// Shows the Apps folder's icon (else the toast's logo, or nothing until it's extracted).
    has_icon: bool,
    extra: std::sync::Arc<toast::Extra>,
    /// Goes out at.
    until: Instant,
    /// Drawn once at its start: comes in on the next frame.
    fresh: bool,
    gone: Option<Instant>,
}

struct Win {
    _ui: BannersUi,
    layer: Layered,
    rows: Rc<VecModel<Banner>>,
    acts: Rc<RefCell<Vec<Act>>>,
    hovered: bool,
    scale: f32,
    hz: u32,
    /// The app icon's size in px (Windows 7's balloon: 32).
    icon: f32,
}

#[derive(Default)]
pub struct Banners {
    on: bool,
    /// Notifications in the center at the last read (None: not read yet since switched on):
    /// (id, creation time), so a toast replacing another is new even if its id is the same.
    known: Option<HashSet<(u32, u64)>>,
    /// Read again then (a callback before the list had it), and how many tries it had.
    retry: Option<Instant>,
    retries: u8,
    /// A post found nothing new yet.
    waiting: bool,
    /// `notifications::changes()` when the list was last read.
    seen: u64,
    win: Option<Win>,
    /// The banner showing, and one going out.
    items: Vec<Item>,
    /// When the last automatic read happened (the poll fallback uses it).
    last_poll: Option<Instant>,
    /// A reply is being typed in the banner (it has the keyboard): it stays.
    typing: bool,
    queue: std::collections::VecDeque<Note>,
}

impl Banners {
    /// How often the list is re-read when Windows never raises the change flag.
    const POLL: Duration = Duration::from_secs(120);
    /// The same when Windows never said it would raise it ([`notifications::watched`]): a real
    /// fallback, so banners still come.
    const POLL_FAST: Duration = Duration::from_secs(1);

    /// The settings (at start and on every change): switch on or off.
    pub fn set(&mut self, s: &Settings) {
        let want = s.notify_banners == "Z LAG Dock";
        if want == self.on {
            return;
        }
        self.on = want;
        if want {
            // Banners off once the first read shows Z LAG Dock may read the list (else Windows' stay).
            self.known = None;
            self.seen = notifications::changes();
            read();
        } else {
            give_back();
            self.known = None;
            self.items.clear();
            self.queue.clear();
            self.win = None;
        }
    }

    pub fn owns(&self, h: HWND) -> bool {
        self.win.as_ref().is_some_and(|w| w.layer.hwnd == h)
    }

    /// Input on its window: the pointer on a banner keeps them all; clicks run here. While a
    /// reply is typed it has the keyboard: the keys go to its box, Escape closes it.
    pub fn msg(&mut self, m: Msg) {
        use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
        let Some(w) = self.win.as_mut() else { return };
        let mut esc = false;
        match m {
            Msg::Move(..) => w.hovered = true,
            Msg::Leave => w.hovered = false,
            Msg::Key(k) if k == u32::from(VK_ESCAPE.0) => esc = true,
            Msg::Key(k) => w.layer.key(k, true),
            Msg::KeyUp(k) => w.layer.key(k, false),
            Msg::Char(c) => w.layer.char_unit(c),
            Msg::Deactivate => self.typing = false,
            _ => {}
        }
        w.layer.forward(m, w.scale);
        let mut acts: Vec<Act> = w.acts.borrow_mut().drain(..).collect();
        if esc {
            acts.extend((0..self.items.len() as i32).map(Act::Dismiss));
        }
        for a in acts {
            // The banner, and what it does: (its part, what was typed); None: it only goes.
            let (i, go) = match a {
                Act::Menu(k, i) => {
                    match (k, self.items.get(i as usize).map(|it| it.aumid.clone())) {
                        (0, Some(a)) if !a.is_empty() => worker(move || notifications::set_app_enabled(&a, false)),
                        (0, _) => {}
                        _ => core::launch("ms-settings:notifications".into()),
                    }
                    (i, None)
                }
                Act::Dismiss(i) => (i, None),
                Act::Typing => {
                    if let Some(w) = &self.win {
                        w.layer.take_focus();
                        w.layer.activate();
                    }
                    self.typing = true;
                    continue;
                }
                // Its own (where Windows' click goes), else the app.
                Act::Open(i) => (i, Some((self.items.get(i as usize).and_then(|it| it.extra.launch.clone()), None))),
                Act::Press(i, k) => (i, Some((self.items.get(i as usize).and_then(|it| it.extra.buttons.get(k as usize).map(|b| b.1.clone())), None))),
                Act::Reply(i, t) => (i, Some((self.items.get(i as usize).and_then(|it| it.extra.reply.as_ref()).map(|r| toast::Go::App(r.args.clone())), Some(t)))),
            };
            let Some(it) = self.items.get(i as usize) else { continue };
            if let Some((go, text)) = go {
                let (aumid, key, e, id) = (it.aumid.clone(), it.key.clone(), it.extra.clone(), it.id);
                worker(move || {
                    toast::press(&aumid, &key, &e, go.as_ref(), text.as_deref());
                    // Done with, as in Windows.
                    notifications::remove(Some(id));
                });
            }
            self.out(i as usize);
        }
    }

    /// Banner `i` goes out.
    fn out(&mut self, i: usize) {
        let (Some(it), Some(w)) = (self.items.get_mut(i), &self.win) else { return };
        if it.gone.is_none() {
            it.gone = Some(Instant::now());
            if let Some(mut r) = w.rows.row_data(i) {
                r.gone = true;
                w.rows.set_row_data(i, r);
            }
        }
    }

    /// Each frame. `docks`: where the main monitor and its bar are; `panel_open`: Z LAG Dock's
    /// notifications panel shows them already.
    pub fn frame(&mut self, apps: &mut Apps, s: &Settings, docks: &[Dock], panel_open: bool) {
        let now = Instant::now();
        let n = notifications::changes();
        // A fallback: if Windows never raises the change flag (no WNF on this build), re-read
        // often. Banners would otherwise never come up. Cheap: it is a flag.
        let poll = if notifications::watched() { Self::POLL } else { Self::POLL_FAST };
        if self.on && self.last_poll.is_none() {
            self.last_poll = Some(now);
        } else if self.on && now.duration_since(self.last_poll.unwrap_or(now)) >= poll {
            self.last_poll = Some(now);
            if n == self.seen {
                self.read_now(n);
            }
        }
        if self.on && (n != self.seen || self.retry.is_some_and(|t| now >= t)) {
            if n != self.seen {
                self.retries = 0;
            }
            self.read_now(n);
        }
        let taken = std::mem::take(&mut *TAKEN.lock().unwrap_or_else(|e| e.into_inner()));
        if self.on {
            remember(taken);
        } else if !taken.is_empty() {
            notifications::show_banners(&taken); // switched back meanwhile
        }
        if let Some(list) = READ.lock().unwrap_or_else(|e| e.into_inner()).take()
            && self.on
        {
            self.arrived(list, docks, panel_open);
        }
        // Their time: kept while the pointer is on them or a reply is typed.
        let hovered = self.typing || self.win.as_ref().is_some_and(|w| w.hovered);
        for i in 0..self.items.len() {
            if hovered {
                self.items[i].until = self.items[i].until.max(now + HOVER_KEEP);
            } else if now >= self.items[i].until {
                self.out(i);
            }
        }
        // Gone ones leave the model once their animation is over.
        while let Some(i) = self.items.iter().position(|it| it.gone.is_some_and(|t| t.elapsed() >= OUT)) {
            self.items.remove(i);
            if let Some(w) = &self.win {
                w.rows.remove(i);
            }
        }
        self.next(apps, s, docks, panel_open);
        if self.items.is_empty() {
            self.win = None;
            self.typing = false;
            return;
        }
        let Some(w) = self.win.as_mut() else { return };
        w.layer.render();
        // Drawn once out of place: now they come in.
        for (i, it) in self.items.iter_mut().enumerate().filter(|(_, it)| it.fresh) {
            it.fresh = false;
            if let Some(mut r) = w.rows.row_data(i) {
                r.shown = true;
                w.rows.set_row_data(i, r);
            }
        }
    }

    /// Read the list if no read is running; `seen` is `changes()` now.
    fn read_now(&mut self, seen: u64) {
        if read() {
            self.seen = seen;
            self.retry = None;
            self.waiting = true;
        }
    }

    /// A read came: banners for the notifications that weren't there before.
    fn arrived(&mut self, list: Option<Vec<Note>>, docks: &[Dock], panel_open: bool) {
        // A change asked for this read: an empty answer is worth another look shortly.
        let asked = std::mem::take(&mut self.waiting);
        self.retry = None;
        let Some(list) = list else {
            // Windows won't let us read the notifications (a hardened app, a policy, no permission):
            // its banners stay, and Z LAG Dock shows nothing. Say it, so it can be reported.
            eprintln!("banners: the notification center can't be read: Windows' banners stay");
            return;
        };
        eprintln!("banners: {} in the center, {} already known", list.len(), self.known.as_ref().map_or(0, |k| k.len()));
        let key = |n: &Note| (n.id, n.stamp);
        let ids: HashSet<(u32, u64)> = list.iter().map(key).collect();
        let Some(known) = self.known.replace(ids) else {
            take_all(); // the first read: from now on they're Z LAG Dock's
            return;
        };
        // Oldest first: their turn.
        let new: Vec<&Note> = list.iter().filter(|n| !known.contains(&key(n))).rev().collect();
        if new.is_empty() {
            // Nothing new yet: the list can lag the change Windows sent (the toast is posted
            // first). Ask again a few times, so a notification in the center gets its banner.
            if asked && self.retries < RETRIES {
                self.retries += 1;
                self.retry = Some(Instant::now() + RETRY);
            }
            return;
        }
        self.retries = 0;
        // An app's first notification: Windows showed its banner (it had no switch yet); not again.
        let fresh: Vec<&str> = new.iter().map(|n| n.aumid.as_str()).filter(|a| !a.is_empty()).collect();
        if !fresh.is_empty() {
            let off = settings::load_state().banners_off;
            let fresh: Vec<&str> = fresh.into_iter().filter(|a| !off.iter().any(|o| o == a)).collect();
            if !fresh.is_empty() {
                take_banners(&fresh);
            }
        }
        // Held back (as Windows does) or already in the panel: no banner.
        let full = docks.iter().find(|d| d.mon.key == "main").or(docks.first()).is_some_and(|d| d.fullscreen());
        if panel_open || quiet(full) {
            return;
        }
        // One at a time, as Windows: the rest wait their turn (the newest few).
        self.queue.extend(new.into_iter().cloned());
        while self.queue.len() > QUEUE {
            self.queue.pop_front();
        }
    }

    /// The next waiting notification comes in, once the last banner is gone.
    fn next(&mut self, apps: &mut Apps, s: &Settings, docks: &[Dock], panel_open: bool) {
        if !self.items.is_empty() {
            return;
        }
        let Some(n) = self.queue.pop_front() else { return };
        let Some(d) = docks.iter().find(|d| d.mon.key == "main").or(docks.first()) else { return };
        if panel_open || quiet(d.fullscreen()) {
            self.queue.clear();
            return;
        }
        let w = self.win.get_or_insert_with(|| open(d, s));
        let (row, item) = banner(&n, apps, w.scale, w.icon, if s.banner_template == "compact" { 300.0 } else { W }, Instant::now() + stay(s.notify_banner_style == "win8"));
        self.items.push(item);
        w.rows.push(row);
    }

    /// App icons arrived (app.rs `refresh_tiles`): a banner that had none gets its own.
    pub fn icons(&mut self, apps: &mut Apps) {
        let Some(w) = &self.win else { return };
        // (Windows 8.1's toast shows its tile's icon at 40 px; the others' late icons stay 20.)
        let px = ((if w.icon > 32.0 { w.icon } else { 20.0 }) * w.scale).round() as u32;
        for (i, it) in self.items.iter_mut().enumerate() {
            if it.has_icon || it.key.is_empty() {
                continue;
            }
            let img = apps.icon(&it.key);
            if img.size().width > 0
                && let Some(mut r) = w.rows.row_data(i)
            {
                it.has_icon = true;
                r.img = resample::square(&img, px);
                w.rows.set_row_data(i, r);
            }
        }
    }

    /// The refresh rate to animate at while something moves (None: still).
    pub fn animating(&self) -> Option<u32> {
        let w = self.win.as_ref()?;
        (self.items.iter().any(|it| it.fresh || it.gone.is_some()) || w.layer.win.has_active_animations()).then_some(w.hz)
    }

    /// When the loop must wake for a banner's time, a second read or the fallback poll.
    pub fn next_wake(&self) -> Option<Instant> {
        let poll = (self.on && self.last_poll.is_some()).then(|| {
            let period = if notifications::watched() { Self::POLL } else { Self::POLL_FAST };
            self.last_poll.unwrap_or_else(Instant::now) + period
        });
        self.items.iter().filter(|it| it.gone.is_none()).map(|it| it.until).chain(self.retry).chain(poll).min()
    }
}

/// Run `f` on a worker thread with COM.
fn worker(f: impl FnOnce() + Send + 'static) {
    std::thread::spawn(move || {
        unsafe { _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
        f();
    });
}

/// The window in the corner of dock `d`'s monitor, clear of its bar.
fn open(d: &Dock, s: &Settings) -> Win {
    let (ui, win) = platform::create(|| BannersUi::new().unwrap());
    crate::ui::panel(&ui);
    ui.show().unwrap();
    // Windows 7's balloons: white, over the tray (whatever the corner).
    let win7 = s.notify_banner_style == "win7";
    // Windows 8.1's toast: always the top right (the corner setting doesn't apply), flat.
    let win8 = s.notify_banner_style == "win8";
    // The design template (Settings → Notifications → Banners): compact narrows the toast,
    // windows10 brings it to the bottom-right corner like Windows 10's.
    let compact = s.banner_template == "compact";
    use zlagdock_core::settings::Position;
    let bar_top = s.position == Position::Top;
    let bottom = if win7 { !bar_top } else if win8 { false } else if s.banner_template == "windows10" { true } else { !s.notify_corner.starts_with("top") };
    // Windows 7's balloon comes out of the tray: at the left beside a bar at the left edge.
    let left = (!win7 && !win8 && s.banner_template != "windows10" && s.notify_corner.ends_with("left")) || (win7 && s.position == Position::Left);
    if win7 {
        ui.global::<crate::ui::Panel>().set_radius(4.0);
    }
    ui.set_win7(win7);
    ui.set_win8(win8);
    let accent = crate::widgets::util::accent(s);
    ui.set_colors(if win8 { menu::toast_colors(accent) } else { menu::colors(win7 || crate::bar::glass::is_light(&s.glass), accent) });
    ui.set_bottom(bottom);
    ui.set_left(left);
    // No shadow, no margin in 8.1's: the window is the toast.
    let (margin, pad, wide) = if win8 { (MARGIN8, 0.0, W8) } else { (MARGIN, PAD, if compact { 300.0 } else { W }) };
    ui.set_pad(pad);
    let rows = Rc::new(VecModel::default());
    ui.set_rows(ModelRc::from(rows.clone()));
    let acts: Rc<RefCell<Vec<Act>>> = Default::default();
    let q = acts.clone();
    ui.on_open(move |i| q.borrow_mut().push(Act::Open(i)));
    let q = acts.clone();
    ui.on_dismiss(move |i| q.borrow_mut().push(Act::Dismiss(i)));
    let q = acts.clone();
    ui.on_press(move |i, k| q.borrow_mut().push(Act::Press(i, k)));
    let q = acts.clone();
    ui.on_reply(move |i, t| q.borrow_mut().push(Act::Reply(i, t.into())));
    let q = acts.clone();
    ui.on_typing(move || q.borrow_mut().push(Act::Typing));
    let q = acts.clone();
    let w = ui.as_weak();
    // The banner's row, read now: the menu closes (menu-row = -1) right after this.
    ui.on_menu_pick(move |k| q.borrow_mut().push(Act::Menu(k, w.upgrade().map_or(-1, |u| u.get_menu_row()))));
    let t = crate::lang::tr(crate::lang::is_es(&s.lang));
    ui.set_mute_label(t("Turn off all notifications for ", "Desactivar todas las notificaciones de ").into());
    ui.set_settings_label(t("Go to notification settings", "Ir a la configuración de notificaciones").into());
    let k = d.mon.scale;
    let px = |v: f32| (v * k).round() as i32;
    let (mon, bar) = (d.mon.rect, d.tray_ctx().bar);
    // The room between the screen's edges and the bar.
    let (top, bot) = match s.position {
        Position::Top => (bar.bottom, mon.bottom),
        Position::Bottom => (mon.top, bar.top),
        _ => (mon.top, mon.bottom),
    };
    let (lft, rgt) = match s.position {
        Position::Left => (bar.right, mon.right),
        Position::Right => (mon.left, bar.left),
        _ => (mon.left, mon.right),
    };
    let size = SIZE { cx: px(wide + 2.0 * pad), cy: px(H).min(bot - top) };
    let x = if left { lft + px(margin - pad) } else { rgt - px(margin - pad) - size.cx };
    let y = if bottom { bot - px(margin - pad) - size.cy } else { top + px(margin - pad) };
    let mut layer = Layered::new(win);
    layer.place(POINT { x, y }, size, k);
    layer.show(true);
    Win { _ui: ui, layer, rows, acts, hovered: false, scale: k, hz: d.mon.hz, icon: if win8 { 40.0 } else if win7 { 32.0 } else { 20.0 } }
}

/// A notification's banner (its row and its item), out of place until its next frame.
fn banner(n: &Note, apps: &mut Apps, scale: f32, icon_px: f32, bw: f32, until: Instant) -> (Banner, Item) {
    let key = if n.aumid.is_empty() { String::new() } else { format!("shell:AppsFolder\\{}", n.aumid) };
    let px = (icon_px * scale).round() as u32;
    let icon = if key.is_empty() { Image::default() } else { apps.icon(&key) };
    // Not in the Apps folder (Windows Security...): the toast's own logo.
    let img = match &n.logo {
        _ if icon.size().width > 0 => resample::square(&icon, px),
        Some(l) => resample::square(&Image::from_rgba8(SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(&l.2, l.0, l.1)), px),
        None => Image::default(),
    };
    let e = &n.extra;
    // The picture at the card's width (its padding off).
    let (pic, ratio) = match &e.pic {
        Some(p) => {
            let w = ((bw - 28.0) * scale).round() as u32;
            let h = ((p.1 as f32 * w as f32 / p.0 as f32).round() as u32).max(1);
            (Image::from_rgba8(resample::resize(&p.2, p.0, p.1, w, h)), p.1 as f32 / p.0 as f32)
        }
        None => (Image::default(), 0.0),
    };
    let title = n.lines.first().cloned().unwrap_or_else(|| n.app.clone());
    let body = n.lines.iter().skip(1).cloned().collect::<Vec<_>>().join("\n");
    let buttons: Vec<SharedString> = e.buttons.iter().map(|b| SharedString::from(b.0.as_str())).collect();
    let (hint, send) = e.reply.as_ref().map(|r| (r.hint.as_str().into(), r.send.as_str().into())).unwrap_or_default();
    let row = Banner { app: n.app.as_str().into(), img, title: title.into(), body: body.into(), pic, ratio, buttons: ModelRc::new(VecModel::from(buttons)), hint, send, shown: false, gone: false };
    (row, Item { id: n.id, key, aumid: n.aumid.clone(), has_icon: icon.size().width > 0, extra: e.clone(), until, fresh: true, gone: None })
}
