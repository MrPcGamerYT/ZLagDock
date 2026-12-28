//! The app: owns the docks (one per monitor) and the feature modules, routes core events and
//! window input to them, and runs the loop. Idle = blocked in the kernel with no timer; frames
//! are paced at the monitor's refresh only while something animates.
//!
//! Where each feature plugs in (each keeps to its own module):
//! - apps/ ........... `Event::Windows` / `Foreground`, `Action::Click`
//! - bar/magnify.rs, bar/glass.rs ... `Dock::step`, `Event::Wallpaper`, `glass::colors`
//! - tray.rs ......... `Event::Tray`, `Event::Sound` (the muted-microphone icon, the volume beside
//!   its icon); its icons taken out onto the bar are widget cards it draws (`sync_tray`)
//! - awake.rs ........ the bar menu's `Cmd::Switch`, the tray's clicks
//! - widgets/ ........ every event goes through `widgets.on_event`; `Settings::widgets`
//! - popups/ ......... `Action::Menu`, `Action::Hover`, `Action::Start`
//! - bar/arrange.rs .. moving the bar's pieces: `Action::Arrange`, `arrange_poll`
use crate::apps::Apps;
use crate::bar::dock::{self, Action, Dock, MenuAt, TrayWhat};
use crate::platform::{self, Button, Msg, Sleeper};
use crate::popups::pour::Pours;
use crate::popups::{banners, charms, folder, menu, notify, osd, preview, quick, start, switcher};
use crate::tray;
use crate::widgets::{self, WIn};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::UI::WindowsAndMessaging::*;
use zlagdock_core::bus::Event;
use zlagdock_core::settings::{self, Position, Settings};
use zlagdock_core::shell::{apps, debloat, flyouts, taskbar};
use zlagdock_core::sources::wallpaper;

pub struct Args {
    /// Own the shell: hide the taskbar, reserve the appbar strips, take the tray. Off with --dev-overlay.
    pub shell: bool,
    /// --lift <px>: logical px away from the screen edge.
    pub lift: f32,
    /// --sweep-after <s> --sweep-secs <s>: synthetic hover back and forth, for measuring.
    pub sweep_after: Option<f32>,
    pub sweep_secs: f32,
    /// --frame-times: print what each frame took while something moves.
    pub frame_times: bool,
    /// --quit-after <s>: exit by itself (tests).
    pub quit_after: Option<f32>,
}

pub struct App {
    args: Args,
    start: Instant,
    settings: Arc<Settings>,
    docks: Vec<Dock>,
    apps: Apps,
    tray: tray::Tray,
    widgets: widgets::Registry,
    menu: menu::Menu,
    preview: preview::Preview,
    /// Our own Start menu (`startMenu` other than "windows").
    start_menu: start::Start,
    /// Our own notifications panel (`notifyPanel: "Z LAG Dock"`).
    notify: notify::Notify,
    /// Our own notification banners (`notifyBanners: "Z LAG Dock"`, shell mode only: Windows' go off).
    banners: banners::Banners,
    /// The charms bar (`charms`, Win+C).
    charms: charms::Charms,
    /// Z LAG Dock's Alt+Tab (`altTab`).
    switcher: switcher::Switcher,
    /// A folder of the bar opened as a panel (`folderOpen: "panel"`).
    folder_pop: folder::FolderPanel,
    /// The on-screen indicator (volume keys, microphone, switches).
    osd: osd::Osd,
    last: Instant,
    animating: bool,
    /// The frames come every other refresh (a growing bubble too heavy for each).
    halved: bool,
    /// Frames in a row that didn't fit in the display's.
    late: u8,
    /// The hidden icons' panel was up in the last frame.
    tray_up: bool,
    /// A template is held on the bar: it shows, even if it hides by itself.
    peeked: bool,
    /// The last time music's waves came ([`App::rides`]).
    waved: Option<Instant>,
    displays: Option<DisplayChange>,
    /// Explorer's own window. TaskbarCreated alone is also sent on DPI changes.
    explorer: Option<HWND>,
    /// The quick editor ([`App::editor`]) is open: (widget id, the dock its panel is held open on).
    quick: Option<(String, String)>,
    /// The quick widget editor (popups/quick).
    editor: quick::QuickEditor,
}

/// Windows can report a mode switch in steps. Wait for a quiet moment, with a deadline
/// so a continuous stream of notifications can't leave the docks at the old resolution.
struct DisplayChange {
    first: Instant,
    last: Instant,
    retries: u8,
}

impl DisplayChange {
    fn wait(&self, now: Instant) -> Duration {
        let quiet = self.last + Duration::from_millis(250 << self.retries);
        quiet
            .min(self.first + Duration::from_secs(1))
            .saturating_duration_since(now)
    }
}

impl App {
    pub fn new(args: Args) -> Self {
        let s = settings::get();
        crate::ui::set_panel_look(&s);
        zlagdock_core::shell::explorer::set(s.shell_transparency);
        settings::watch();
        apps::watch_start();
        wallpaper::watch();
        let mut widgets = widgets::Registry::default();
        widgets.sync(&s);
        let mons = dock::monitors();
        let scale = mons.iter().map(|m| m.scale).fold(1.0, f32::max);
        let mut app = App {
            explorer: if args.shell {
                taskbar::explorer_tray()
            } else {
                None
            },
            tray: tray::Tray::new(args.shell, scale),
            args,
            start: Instant::now(),
            apps: Apps::new(icon_px(&s, 1.0)),
            settings: s,
            docks: Vec::new(),
            widgets,
            menu: Default::default(),
            preview: Default::default(),
            start_menu: Default::default(),
            notify: Default::default(),
            banners: Default::default(),
            charms: Default::default(),
            switcher: Default::default(),
            folder_pop: Default::default(),
            osd: Default::default(),
            last: Instant::now(),
            animating: false,
            halved: false,
            late: 0,
            tray_up: false,
            peeked: false,
            waved: None,
            displays: None,
            quick: None,
            editor: Default::default(),
        };
        app.tray.set_style(&app.settings);
        app.notify.set_events(notify::listen());
        if app.settings.notify_panel == "Z LAG Dock" || app.settings.notify_banners == "Z LAG Dock"
        {
            // Desktop apps' toast activators are on their Start shortcuts: read now, not with a first toast.
            std::thread::spawn(|| {
                unsafe {
                    _ = windows::Win32::System::Com::CoInitializeEx(
                        None,
                        windows::Win32::System::Com::COINIT_MULTITHREADED,
                    )
                };
                zlagdock_core::sources::toast::warm();
            });
        }
        if app.args.shell {
            if app.settings.notify_banners != "Z LAG Dock" {
                // Windows' own again (after a crash or a kill): they come back unless taken now.
                banners::give_back();
            }
            // With Z LAG Dock's banners, Windows' stay off as they already were: giving them back
            // here only opened a gap where a banner could slip through while the first read ran.
            debloat::set(debloat::opts(&app.settings)); // Windows' own Start, search... lightened
            app.banners.set(&app.settings);
            banners::set_sound(&app.settings);
        }
        app.sync_docks(mons);
        crate::keyhook::set(app.settings.start_menu != "windows");
        if app.settings.start_menu != "windows" {
            zlagdock_core::shell::startdata::watch_windows_pins(); // "Pin to Start" on a desktop icon
            zlagdock_core::shell::winsettings::refresh(); // Windows' settings, read before the first search
        }
        start::crawl(&app.settings); // Z LAG Dock's own search folders, read in the background
        app.start_menu.warm(&app.settings, scale); // its apps and their icons too
        crate::keyhook::set_charms(app.settings.charms && !app.settings.charms_items.is_empty());
        crate::keyhook::set_notes(app.settings.notify_panel == "Z LAG Dock");
        crate::keyhook::set_volume_keys(app.settings.osd_volume);
        crate::keyhook::set_tabs(&app.settings);
        crate::keyhook::set_numbers(app.args.shell && app.settings.win_numbers);
        app
    }

    fn display_changed(&mut self) {
        let now = Instant::now();
        self.displays
            .get_or_insert(DisplayChange {
                first: now,
                last: now,
                retries: 0,
            })
            .last = now;
        if self.args.shell {
            taskbar::begin_display_change();
        }
    }

    fn settle_displays(&mut self) -> Option<Duration> {
        let wait = self.displays.as_ref()?.wait(Instant::now());
        if !wait.is_zero() {
            return Some(wait);
        }
        let retries = self.displays.take()?.retries;
        self.sync_docks(dock::monitors());
        if let Some(change) = &mut self.displays {
            // A disconnected session can stay headless. After a few attempts the next
            // display or reconnect notification will wake us even with no dock windows.
            if retries < 2 {
                change.retries = retries + 1;
                return Some(change.wait(Instant::now()));
            }
            self.displays = None;
            if self.args.shell {
                taskbar::end_display_change();
            }
            return None;
        }
        // Once per batch, after every work area is in place (also used by floating panels).
        self.widgets.on_event(&Event::Displays);
        self.sync_widgets();
        None
    }

    /// Reconcile one snapshot, keeping existing windows even on a DPI change. The primary
    /// keeps its role, secondary windows can move when another display changes resolution.
    fn sync_docks(&mut self, mut mons: Vec<dock::Monitor>) {
        if mons.is_empty() {
            // A remote adapter can briefly leave no usable monitors. Keep the last good layout.
            self.display_changed();
            return;
        }
        let mut recreated = false;
        if self.args.shell {
            taskbar::begin_display_change();
            if let Some(tray) = taskbar::explorer_tray() {
                recreated = self.explorer.replace(tray) != Some(tray);
                taskbar::sync_explorer(recreated);
            }
        }
        self.tray
            .set_scale(mons.iter().map(|m| m.scale).fold(1.0, f32::max));
        if self.settings.monitors == "primary" && mons.iter().any(|m| m.key == "main") {
            mons.retain(|m| m.key == "main");
        }
        let views_changed = mons.len() != self.docks.len()
            || mons
                .iter()
                .zip(&self.docks)
                .any(|(m, d)| m.key != d.mon.key);
        let resized = mons
            .iter()
            .zip(&self.docks)
            .any(|(m, d)| m.rect != d.mon.rect || m.scale != d.mon.scale);
        if views_changed || resized {
            self.tray.close();
            self.widgets.close();
            self.close_popups();
            let scale = mons.iter().map(|m| m.scale).fold(1.0, f32::max);
            self.apps.set_icon_px(icon_px(&self.settings, scale));
            if views_changed {
                self.apps.set_docks(&mons);
            } else {
                self.apps.update_origins(&mons);
            }
        }
        let mut old = std::mem::take(&mut self.docks);
        for m in mons {
            if let Some(i) = old.iter().position(|d| m.matches(&d.mon)) {
                let mut d = old.remove(i);
                d.update_monitor(m, &self.settings, recreated);
                if views_changed || resized {
                    d.set_tiles(&self.apps);
                }
                self.docks.push(d);
            } else {
                let mut d = Dock::new(
                    m,
                    &self.settings,
                    &self.apps,
                    self.args.shell,
                    self.args.lift,
                );
                apps::watch_fullscreen(d.hwnd().0 as isize);
                self.widgets.apply(&d.ui);
                d.set_widgets(self.widgets.layout());
                self.tray.apply(&d.ui);
                d.set_tray_width(self.tray.width());
                self.docks.push(d);
            }
        }
        drop(old); // only unplugged monitors relinquish their appbars and fullscreen watches
        if self.args.shell {
            taskbar::end_display_change();
        }
        self.widgets
            .set_seen(self.docks.iter().any(|d| !d.covered()));
        apps::wake(); // check fullscreen against the new bounds
    }

    pub fn on_event(&mut self, e: Event) {
        if matches!(e, Event::MediaLevels { .. }) {
            self.waved = Some(Instant::now());
        }
        self.widgets.on_event(&e); // each widget writes its own row
        self.sync_widgets();
        if let Event::Foreground(_) = e {
            self.widgets.foreground();
            self.tray.foreground(); // an app's tray menu may have closed
            self.sync_tray(); // the language indicator may have been redrawn
        }
        match e {
            // The active-app mark.
            Event::Foreground(h) => {
                self.switcher.note(h);
                if self.apps.set_active(h) {
                    self.refresh_tiles();
                }
            }
            Event::Windows => {
                // Windows sometimes puts a new window over the bar, and with it over all that opens there.
                self.docks
                    .iter()
                    .filter(|d| !d.covered())
                    .for_each(|d| crate::platform::unbury(d.hwnd()));
                if self.apps.refresh() {
                    self.refresh_tiles();
                }
                if let Some((key, fid)) = self.apps.take_panel() {
                    let i = self
                        .apps
                        .view(&key)
                        .iter()
                        .position(|t| t.folder.as_deref() == Some(fid.as_str()));
                    if let Some(i) = i.filter(|_| !self.folder_pop.is_open_for(&fid)) {
                        self.folder_panel(key, i, fid, true);
                    }
                }
                self.folder_pop.gone();
            }
            Event::Fullscreen { dock, full } => {
                if let Some(d) = self.docks.iter_mut().find(|d| d.hwnd().0 as isize == dock) {
                    d.set_full(full);
                }
                let seen = self.docks.iter().any(|d| !d.covered());
                self.widgets.set_seen(seen);
                if full && (!seen || !own_popup_elsewhere(dock)) {
                    self.close_popups();
                }
            }
            Event::Settings(s) => self.settings_changed(s),
            Event::Tray => {
                self.tray.on_changed();
                self.sync_tray();
            }
            // The muted-microphone status icon, the volume beside its icon.
            Event::Sound(n) => {
                self.tray.sound_changed(&n);
                self.sync_tray();
                let at = self.osd_place();
                self.osd.sound(&n, at, &self.settings); // the microphone muted or unmuted
            }
            Event::Taskband => {
                if self.apps.set_bands() {
                    for d in &mut self.docks {
                        d.set_tiles(&self.apps);
                    }
                }
            }
            Event::Wallpaper => {
                if crate::bar::glass::wallpaper_changed() {
                    for d in &mut self.docks {
                        d.refresh_glass(true);
                    }
                }
            }
            // A media session changed (only pushed while some media watcher runs): the open
            // previews' transport buttons follow.
            Event::Media(_) => self.preview.media_changed(&self.settings),
            // The rest only concern widgets (above).
            _ => {}
        }
    }

    pub fn on_msg(&mut self, h: HWND, m: Msg) {
        // None of Z LAG Dock's windows takes the focus on a click, so Windows doesn't close its flyout.
        if matches!(m, Msg::Down(..)) {
            flyouts::press();
        }
        // Over a fullscreen app the bar stays while the pointer is on Z LAG Dock: re-check once it's off.
        if matches!(m, Msg::Leave) {
            apps::wake();
        }
        match m {
            Msg::Displays => self.display_changed(),
            Msg::TaskbarCreated => {
                // Our own tray asks apps to resend their icons with the very same message.
                // Check the actual window even during startup, when our broadcasts overlap.
                if self.args.shell && taskbar::explorer_tray() != self.explorer {
                    self.display_changed();
                }
            }
            Msg::Dpi(dpi) => {
                if self
                    .docks
                    .iter()
                    .any(|d| d.hwnd() == h && (d.mon.scale * 96.0).round() as u32 != dpi)
                {
                    self.display_changed();
                }
            }
            Msg::Power => {
                self.tray.power_changed(); // the battery icon: plugged in, the bolt, its level
                self.sync_tray();
                self.widgets.on_event(&Event::Power);
                self.sync_widgets();
            }
            // A fullscreen app opened / closed on this appbar's monitor (also browser F11, which
            // window events miss), or another bar moved or left (`taskbar::unstack`): re-check now.
            Msg::Appbar => apps::wake(),
            // Resume from sleep / clock changed: the clock re-reads the time now.
            Msg::TimeChanged => {
                self.widgets.wake_due(Instant::now(), true);
                self.sync_widgets();
            }
            _ if self.editor.owns(h) => {
                if let Some(out) = self.editor.msg(m) {
                    self.editor_out(out);
                }
            }
            _ if self.widgets.owns(h) => {
                self.widgets.pop_msg(h, m); // a widget's popover, or a floating panel
                self.sync_widgets();
            }
            _ if self.tray.owns(h) => {
                // The hidden-icons panel.
                if let Some(s) = self.tray.panel_msg(m) {
                    if let Some(at) = self.dock_at_cursor().map(|d| at_for(d, &self.settings)) {
                        self.system_menu(s, at, false);
                    }
                }
                // An icon there whose click opens its panel (sound...).
                self.sync_widgets();
                if let Some((slot, r)) = self
                    .tray
                    .take_click_panel()
                    .and_then(|(name, r)| Some((self.widgets.hosted_slot(name)?, r)))
                    && let Some(a) = self.dock_at_cursor().map(|d| d.tray_anchor(r))
                {
                    self.widgets.toggle(slot, a);
                }
                self.sync_tray();
            }
            // The context menu and the previews popup.
            _ if self.menu.owns(h) => {
                let picked = self.menu.msg(m);
                // A menu of Start's app rows is gone: Start closes after a pick (not after a pin
                // change, which it shows), else gets the focus back.
                let pin = matches!(
                    picked,
                    Some((
                        menu::Cmd::StartPin(..) | menu::Cmd::PinApp(..) | menu::Cmd::TileSize(..),
                        _
                    ))
                );
                if !self.menu.is_open() {
                    self.start_menu.menu_done(picked.is_some() && !pin);
                    self.folder_pop.menu_done(picked.is_some());
                }
                match picked {
                    Some((menu::Cmd::Classic, dock)) => self.open_start(&dock),
                    Some((menu::Cmd::Quick(id), dock)) => self.quick_edit(id, dock),
                    Some((cmd, dock)) => {
                        let awake = matches!(cmd, menu::Cmd::Switch(menu::Switch::Awake, _));
                        if cmd.run(&mut self.apps, &dock) {
                            self.refresh_tiles();
                        }
                        if pin {
                            self.start_menu.reload_pins(&mut self.apps);
                        }
                        if awake {
                            self.tray.awake_changed(); // its cup comes or goes
                            self.sync_tray();
                        }
                    }
                    None => {}
                }
            }
            _ if self.start_menu.owns(h) => {
                // A right click on an app or a file: its context menu.
                match self.start_menu.msg(m, &mut self.apps) {
                    Some(start::Ctx::App(key, name)) => self.start_app_menu(&key, &name),
                    Some(start::Ctx::File(path, name)) => self.start_file_menu(&path, &name),
                    None => {}
                }
                // Windows 8.1's Start screen covers the bar: the pointer at the screen's edge
                // brings the bar up over it (its Start button, open apps, tray).
                if self.start_menu.take_peek() == Some(true) {
                    self.docks.iter().for_each(|d| d.raise());
                }
            }
            _ if self.notify.owns(h) => self.notify.msg(m),
            _ if self.folder_pop.owns(h) => {
                // Over an app with its previews open, the wheel is theirs, as over its tile.
                if let Msg::Wheel(delta, ..) = m {
                    self.preview
                        .wheel_on_panel(self.folder_pop.hovered(), delta);
                }
                match self.folder_pop.msg(m) {
                    Some(folder::Ask::Open(_, Some(w))) => apps::activate(w),
                    Some(folder::Ask::Open(app, None)) => apps::launch_tile(app),
                    // A right click on an app: the menu it has on the bar.
                    Some(folder::Ask::Menu((app, name, _, wins))) => {
                        let Some(at) = self.dock_at_cursor().map(|d| at_for(d, &self.settings))
                        else {
                            return;
                        };
                        let img = self.apps.icon(&app);
                        let items =
                            app_menu(&self.apps, &self.settings, &app, &name, img, true, &wins);
                        self.preview.hide();
                        self.menu.show(items, at, &self.settings);
                    }
                    Some(folder::Ask::Out(app, p)) => self.carry(&app, p),
                    Some(folder::Ask::In) => self.carry_end(true),
                    Some(folder::Ask::Drop) => self.carry_end(false),
                    Some(folder::Ask::Order(id, order)) => {
                        self.apps.order_folder(&id, &order);
                        self.refresh_tiles();
                    }
                    // Its windows' previews, as over its tile on the bar.
                    Some(folder::Ask::Hover(on)) => {
                        if !self.menu.is_open()
                            && let Some(d) = self
                                .docks
                                .iter()
                                .find(|d| Some(d.mon.key.as_str()) == self.folder_pop.dock())
                        {
                            self.preview.hover_panel(&self.settings, d, on);
                        }
                    }
                    None => {}
                }
            }
            _ if self.charms.owns(h) => {
                if let Some(id) = self.charms.msg(m) {
                    self.charm(id);
                }
            }
            _ if self.switcher.owns(h) => self.switcher.msg(h, m),
            _ if self.banners.owns(h) => self.banners.msg(m),
            _ if self.preview.owns(h) => self.preview.msg(m, &self.settings),
            _ if self.osd.owns(h) => self.osd.msg(m),
            _ => {
                // A press anywhere else on Z LAG Dock closes them (the dock never takes the
                // focus, so the menu wouldn't notice).
                if matches!(m, Msg::Down(..)) {
                    self.close_popups();
                }
                let Some(d) = self.docks.iter_mut().find(|d| d.hwnd() == h) else {
                    return;
                };
                // Over an app's icon with its previews open, the wheel is theirs (its volume).
                if let Msg::Wheel(delta, x, y) = m
                    && !d.pans()
                    && let Some(i) = d.app_at(x, y)
                    && self.preview.wheel_on_tile(&self.apps, d, i, delta)
                {
                    return;
                }
                if d.passing(m) {
                    self.widgets.pressed();
                    return;
                }
                let at = at_for(d, &self.settings);
                let act = d.on_msg(m);
                // With a bubble grown, on letting go: closing it moves what's under the press.
                let press = if self.widgets.grown_up() {
                    matches!(m, Msg::Up(..))
                } else {
                    matches!(m, Msg::Down(..))
                };
                if press && !matches!(act, Some(Action::Widget(Some(_), _))) {
                    self.widgets.pressed();
                }
                // The dock raises itself when the pointer enters it, over the part of the Start menu
                // that reaches down into its window (Windows 10's sits flush on the bar): put Start back on top.
                // The previews (and the name label, drawn in the dock's own window: Start doesn't
                // go over it unless it sits on the bar) still go over Start.
                if self.start_menu.is_open() {
                    self.start_menu.raise();
                    self.preview.raise();
                }
                match act {
                    // A click may move the active mark; a drag reorders live, saves on drop.
                    Some(Action::Click(i)) => {
                        let key = d.mon.key.clone();
                        self.click(key, i);
                    }
                    Some(Action::Start) if self.settings.start_menu != "windows" => {
                        self.start_menu.toggle(
                            &mut self.apps,
                            d.tray_ctx().bar,
                            d.start_origin(),
                            d.start_x(),
                            &at,
                            &self.settings,
                        )
                    }
                    Some(Action::Start) => apps::start_menu(),
                    Some(Action::ShowDesktop) => apps::toggle_desktop(),
                    Some(Action::Reorder(from, to)) => {
                        self.apps.reorder(&d.mon.key, from, to);
                        d.set_tiles(&self.apps);
                    }
                    Some(Action::Drop(Some((from, onto))))
                        if self.apps.merge(&d.mon.key, from, onto) =>
                    {
                        self.refresh_tiles()
                    }
                    Some(Action::Drop(_)) => self.apps.save(),
                    Some(Action::Files(files, at)) => {
                        self.preview.drag_hover(&self.apps, &self.settings, d, None);
                        if self.apps.pin_files(&d.mon.key, &files, at) {
                            self.refresh_tiles();
                        }
                    }
                    Some(Action::Menu(on)) => {
                        let es = crate::lang::is_es(&self.settings.lang);
                        let items = match on {
                            MenuAt::App(i) => self
                                .apps
                                .view(&d.mon.key)
                                .get(i)
                                .filter(|t| !t.leaving)
                                .map_or_else(Vec::new, |t| {
                                    if let Some(f) =
                                        t.folder.as_deref().and_then(|id| self.apps.folder(id))
                                    {
                                        return menu::folder_items(
                                            es,
                                            f,
                                            &t.name,
                                            crate::apps::inner(t.img.clone(), t.room),
                                            t.open,
                                            self.apps.folder_panel(),
                                        );
                                    }
                                    let wins: Vec<_> =
                                        t.wins.iter().map(|w| (w.hwnd, w.title.clone())).collect();
                                    app_menu(
                                        &self.apps,
                                        &self.settings,
                                        &t.app,
                                        &t.name,
                                        crate::apps::inner(t.img.clone(), t.room),
                                        t.inside.is_some(),
                                        &wins,
                                    )
                                }),
                            MenuAt::Start => menu::start_items(es, &self.settings),
                            MenuAt::Bar => menu::dock_items(es, &self.settings, menu::Quick::now()),
                        };
                        self.preview.hide();
                        self.menu.show(items, at, &self.settings);
                    }
                    Some(Action::StartHover) => {
                        if !self.menu.is_open() && !self.start_menu.is_open() {
                            let ctx = d.tray_ctx();
                            let k = ctx.scale;
                            let icon = self.settings.icon_size;
                            let w = (icon * k).round() as i32;
                            let x = d.start_x();
                            let bar = ctx.bar;
                            let at = RECT {
                                left: x,
                                top: bar.top,
                                right: x + w,
                                bottom: bar.bottom,
                            };
                            let text = if crate::lang::is_es(&self.settings.lang) {
                                "Menú de inicio".to_string()
                            } else {
                                "Start menu".to_string()
                            };
                            self.tray.show_bar_tip(text, at, ctx);
                        }
                    }
                    Some(Action::Hover(i)) => {
                        self.tray.hide_bar_tip();
                        if !self.menu.is_open() {
                            self.apps.hover(&d.mon.key, i);
                        }
                        if !self.menu.is_open() && !self.start_menu.is_open() {
                            self.preview.hover(&self.apps, &self.settings, d, i);
                        }
                    }
                    // A drag held on an app brings its window up, on "show desktop" the desktop.
                    Some(Action::DragHover(on)) => {
                        if on.is_none() || (!self.menu.is_open() && !self.start_menu.is_open()) {
                            self.preview.drag_hover(&self.apps, &self.settings, d, on);
                        }
                    }
                    Some(Action::Tray(mut t)) => {
                        // With a menu up, hovering wakes nothing under it (tooltips, panels), as on Windows.
                        if self.menu.is_open() && matches!(t.what, TrayWhat::Move) {
                            t.what = TrayWhat::Out;
                        }
                        let press = matches!(t.what, TrayWhat::Down(_));
                        let menu = self.tray.input(d, t);
                        // Volume / battery: their popover is a widget's (widgets/mod.rs `HOSTED`).
                        if let Some(h) = self.tray.take_hover() {
                            match h.and_then(|(name, r)| Some((self.widgets.hosted_slot(name)?, r)))
                            {
                                Some((slot, r)) => self.widgets.input(
                                    d.hwnd(),
                                    Some(slot),
                                    Some(d.tray_anchor(r)),
                                    WIn::Move(-1.0, -1.0),
                                ),
                                None => self.widgets.input(d.hwnd(), None, None, WIn::Leave),
                            }
                        }
                        // An icon whose click opens its panel: open it over the icon, or close it.
                        if let Some((slot, r)) = self
                            .tray
                            .take_click_panel()
                            .and_then(|(name, r)| Some((self.widgets.hosted_slot(name)?, r)))
                        {
                            self.widgets.toggle(slot, d.tray_anchor(r));
                        }
                        if press
                            && let Some(slot) = self
                                .tray
                                .hovered_panel()
                                .and_then(|n| self.widgets.hosted_slot(n))
                        {
                            self.widgets.input(
                                d.hwnd(),
                                Some(slot),
                                None,
                                WIn::Down(Button::Left, -1.0, -1.0),
                            ); // a click closes it
                        }
                        if let Some(s) = menu {
                            self.system_menu(s, at, false);
                        }
                    }
                    Some(Action::Widget(slot, ev)) => {
                        let ev = if self.menu.is_open() && matches!(ev, WIn::Move(..)) {
                            WIn::Leave
                        } else {
                            ev
                        };
                        let a = slot.and_then(|s| d.widget_anchor(s));
                        self.widgets.input(d.hwnd(), slot, a, ev);
                        // A tray icon taken out onto the bar: its tooltip, clicks, wheel and menu are
                        // the tray's, as on the row (its panel is the card's, above).
                        let sys = slot.and_then(|s| self.widgets.sys(s));
                        self.tray
                            .out_hover(sys.zip(a).map(|(n, a)| (n, a.card, d.tray_ctx())));
                        match (ev, sys) {
                            (WIn::Down(Button::Left, ..), Some(_)) => self.tray.out_press(),
                            (WIn::Up(Button::Left, ..), Some(n)) => self.tray.out_click(n),
                            (WIn::Wheel(z, ..), Some(n)) => self.tray.out_wheel(n, z),
                            (WIn::Up(Button::Right, ..), Some(n)) => {
                                if let Some(s) = tray::System::named(n) {
                                    self.system_menu(s, at, true);
                                }
                            }
                            // A right click: the widget's menu.
                            (WIn::Up(Button::Right, ..), None) => {
                                if let Some(id) = slot.and_then(|s| self.widgets.id(s)) {
                                    let items = menu::widget_items(
                                        crate::lang::is_es(&self.settings.lang),
                                        &self.settings,
                                        id,
                                    );
                                    self.preview.hide();
                                    self.menu.show(items, at, &self.settings);
                                }
                            }
                            _ => {}
                        }
                    }
                    // A piece of the bar dragged: a drop to save (the docks lay it out from `Event::Settings`).
                    Some(Action::Arrange(dock::Arranged::Start)) => self.drag_started(),
                    Some(Action::Arrange(dock::Arranged::Save(c))) => crate::bar::arrange::save(&c),
                    None => {}
                }
                self.sync_tray();
                self.sync_widgets();
            }
        }
    }

    /// "Customize widget…": the quick editor of widget `id` (popups/quick), beside its panel, which
    /// dock `dock` holds open until the editor closes. A type without one (none has today), or a
    /// widget not on that bar: Settings' page of it instead.
    fn quick_edit(&mut self, id: String, dock: String) {
        self.editor.close(); // another widget's: the panel held open moves to this one below
        let ported = self
            .settings
            .widgets
            .iter()
            .any(|w| w.id == id && quick::ported(&w.kind));
        let at = self
            .docks
            .iter()
            .find(|d| d.mon.key == dock)
            .map(|d| at_for(d, &self.settings));
        let r = if ported { self.pin(&id, &dock) } else { None };
        match (r, at) {
            (Some(r), Some(at)) if self.editor.show(&id, r, &at, &self.settings) => {
                self.quick = Some((id, dock))
            }
            _ => {
                self.quick_closed();
                crate::settings_proc::open_settings_at(Some("widgets"), Some(&id));
            }
        }
    }

    /// The quick editor closed: the panel it held open closes as a hovered one would.
    fn quick_closed(&mut self) {
        self.quick = None;
        self.widgets.unpin();
    }

    /// The quick editor closed; "Open in Settings": Settings on its widget.
    fn editor_out(&mut self, out: quick::Out) {
        self.quick_closed();
        if let quick::Out::Settings(id) = out {
            crate::settings_proc::open_settings_at(Some("widgets"), Some(&id));
        }
    }

    /// Hold widget `id`'s panel open on dock `dock` (one its bubble would grow into: only in the
    /// editor's Panel tab, the card is seen in the other); where the quick editor goes (None: no card there).
    fn pin(&mut self, id: &str, dock: &str) -> Option<windows::Win32::Foundation::RECT> {
        let slot = self.widgets.slot_of(id)?;
        let a = self
            .docks
            .iter()
            .find(|d| d.mon.key == dock)?
            .widget_anchor(slot)?;
        Some(self.widgets.pin(slot, a, !self.editor.on_panel()))
    }

    /// A piece of the bar is being dragged: nothing else stays up meanwhile.
    fn drag_started(&mut self) {
        self.close_popups();
        for d in &mut self.docks {
            self.widgets.input(d.hwnd(), None, None, WIn::Leave);
            self.tray.input(
                d,
                dock::TrayIn {
                    what: TrayWhat::Out,
                    x: 0.0,
                    screen: Default::default(),
                },
            );
        }
        self.widgets.close();
        self.tray.close();
        self.tray.out_hover(None);
    }

    /// Esc leaves a piece of the bar being dragged where it was (bar/arrange.rs' hook flags it).
    fn arrange_poll(&mut self) {
        let on = self.docks.iter().any(|d| d.arranging());
        crate::bar::arrange::set_active(on);
        if on && crate::bar::arrange::take_escape() {
            self.docks.iter_mut().for_each(|d| d.arr_cancel());
        }
    }

    /// A panel opened by a click is up: Esc, or a press on anything but it and the bar (whose own
    /// presses close it, `on_msg`), closes it (bar/arrange.rs' hooks flag them).
    fn panel_poll(&mut self) {
        if !self.widgets.held() {
            return;
        }
        let outside = crate::bar::arrange::take_click()
            .is_some_and(|h| !self.docks.iter().any(|d| d.hwnd() == h) && !self.widgets.owns(h));
        if crate::bar::arrange::take_escape() || outside {
            self.widgets.close();
        }
    }

    /// A live settings change (Settings, the bar's menu, the quick editor): apply what changed on
    /// the UI thread. A panic while applying one is logged and the dock keeps running with the
    /// new settings, instead of the dock crashing and the watchdog starting it again.
    fn settings_changed(&mut self, s: Arc<Settings>) {
        crate::crash::mark("applying a live settings change");
        let applied = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.apply_live(s)));
        if applied.is_err() {
            crate::crash::note("a live settings change failed; the new settings stay");
        }
        crate::crash::mark("");
    }

    /// A live settings change: the new settings go in first, then what changed is applied.
    fn apply_live(&mut self, s: Arc<Settings>) {
        // Previews are built from the old settings. The menu stays: its quick toggles
        // (menu.rs `Cmd::Set`) are what changed them, and it already shows the new state.
        let old = self.settings.clone();
        let new_start = old.start_menu != s.start_menu;
        let moved = old.position != s.position;
        let mons = old.monitors != s.monitors;
        self.settings = s;
        self.preview.hide();
        // The bar goes to another edge: what's open by it would stay where it was.
        if moved {
            self.close_popups();
        }
        if mons {
            self.display_changed();
        }
        self.apply_settings(&old, new_start);
    }

    /// The body of a live settings change; `old` is what was in use before it. Each step is
    /// marked for the hang note, so a stop shows which part was running.
    fn apply_settings(&mut self, old: &Settings, new_start: bool) {
        crate::crash::mark("live settings: look");
        crate::ui::set_panel_look(&self.settings);
        zlagdock_core::shell::explorer::set(self.settings.shell_transparency);
        if self.settings.start_menu == "windows" {
            self.start_menu.close();
        }
        if self.settings.notify_panel != "Z LAG Dock" {
            self.notify.close();
        }
        // Not for a template held on the bar: Windows' banners and Start would go and come back.
        // Only what changed: the rest would just do the same work again on every slider tick.
        crate::crash::mark("live settings: shell extras");
        if self.args.shell && !zlagdock_core::presets::peeking() {
            if self.settings.notify_banners != old.notify_banners {
                self.banners.set(&self.settings);
            }
            if debloat::opts(&self.settings) != debloat::opts(old) {
                debloat::set(debloat::opts(&self.settings));
            }
            if self.settings.notify_sound != old.notify_sound {
                banners::set_sound(&self.settings);
            }
        }
        crate::crash::mark("live settings: keys and search");
        crate::keyhook::set(self.settings.start_menu != "windows");
        if self.settings.start_menu != "windows" {
            zlagdock_core::shell::startdata::watch_windows_pins();
            if new_start {
                zlagdock_core::shell::winsettings::refresh();
            }
        }
        start::crawl(&self.settings); // read again only if its folders or rules changed
        crate::keyhook::set_charms(self.settings.charms && !self.settings.charms_items.is_empty());
        crate::keyhook::set_notes(self.settings.notify_panel == "Z LAG Dock");
        crate::keyhook::set_volume_keys(self.settings.osd_volume);
        crate::keyhook::set_tabs(&self.settings);
        crate::keyhook::set_numbers(self.args.shell && self.settings.win_numbers);
        self.osd.settings(&self.settings);
        if !self.settings.charms {
            self.charms.close();
        }
        crate::crash::mark("live settings: apps");
        self.apps.set_settings(&self.settings);
        let scale = self.docks.iter().map(|d| d.mon.scale).fold(1.0, f32::max);
        self.apps.set_icon_px(icon_px(&self.settings, scale));
        if new_start {
            self.start_menu.warm(&self.settings, scale);
        }
        crate::crash::mark("live settings: widgets");
        self.widgets.sync(&self.settings);
        crate::crash::mark("live settings: tray");
        self.tray.set_style(&self.settings);
        // Icons taken out or back: their cards get the tray's pictures before the layout.
        if let Some(g) = self.tray.take_glyphs() {
            self.widgets.set_glyphs(g);
        }
        crate::crash::mark("live settings: docks");
        for d in &mut self.docks {
            d.configure(&self.settings);
            d.set_tiles(&self.apps);
        }
        crate::crash::mark("live settings: finish");
        self.peeked = zlagdock_core::presets::peeking();
        if self.peeked {
            self.docks.iter_mut().for_each(Dock::reveal);
        }
        self.sync_widgets();
        // The quick editor changed it: its panel follows the card (moved, wider, back on).
        if let Some((id, dock)) = self.quick.clone() {
            self.pin(&id, &dock);
        }
        // The editor shows it too (Undo, a change from Settings); its widget gone, it closes.
        if let Some(out) = self.editor.settings(&self.settings) {
            self.editor_out(out);
        }
    }

    /// The tray row's width changed: every dock makes room for it. Its icons taken out onto the
    /// bar changed: their cards redraw (and the docks lay them out again if a width changed).
    fn sync_tray(&mut self) {
        if let Some(w) = self.tray.take_width() {
            for d in &mut self.docks {
                d.set_tray_width(w);
            }
        }
        if let Some(g) = self.tray.take_glyphs() {
            self.widgets.set_glyphs(g);
            self.sync_widgets();
        }
    }

    /// A widget's width (or the widget list) changed: every dock lays its cards out again.
    fn sync_widgets(&mut self) {
        let left = self.widgets.take_left();
        if let Some(l) = self.widgets.take_layout() {
            for d in &mut self.docks {
                d.leave(&left);
                d.set_widgets(l);
            }
        }
    }

    /// The apps changed (windows, active mark, icons): every dock updates its tiles.
    fn refresh_tiles(&mut self) {
        for d in &mut self.docks {
            d.set_tiles(&self.apps);
        }
        self.preview.sync(&self.apps);
        self.switcher.sync(&mut self.apps, &self.settings);
        self.start_menu.icons(&mut self.apps); // its rows' icons arrive this way too
        self.notify.icons(&mut self.apps); // and its headings'
        self.banners.icons(&mut self.apps); // and the banner's
        self.folder_pop.sync(&mut self.apps); // and the folder panel's, with its apps' windows
    }

    /// A click on app tile `i` of dock `key`, or Win and its number.
    fn click(&mut self, key: String, i: usize) {
        // Folders that open as a panel: over the folder, not on the bar.
        let folder = self
            .apps
            .view(&key)
            .get(i)
            .and_then(|t| t.folder.clone())
            .filter(|_| self.apps.folder_panel());
        if let Some(fid) = folder {
            self.folder_panel(key, i, fid.to_string(), false);
        } else if self.apps.click(&key, i) {
            self.refresh_tiles();
        }
    }

    /// Win+1 to Win+0 (keyhook.rs): the bar's button `i`, on the pointer's monitor.
    fn number_key(&mut self, i: usize) {
        self.close_popups();
        let Some(key) = self.reveal_at_cursor(|_| false) else {
            return;
        };
        let Some(i) = self
            .apps
            .view(&key)
            .iter()
            .enumerate()
            .filter(|(_, t)| !t.leaving)
            .nth(i)
            .map(|(i, _)| i)
        else {
            return;
        };
        if self.apps.view(&key)[i].is_folder() {
            self.reveal_at_cursor(|_| true);
        }
        self.click(key, i);
    }

    /// The dock of the pointer's monitor, brought back if it's tucked away and `when` says so: something opens on it.
    fn reveal_at_cursor(&mut self, when: impl Fn(&Settings) -> bool) -> Option<String> {
        let key = self.dock_at_cursor()?.mon.key.clone();
        if when(&self.settings) {
            self.docks
                .iter_mut()
                .filter(|d| d.mon.key == key)
                .for_each(Dock::reveal);
        }
        Some(key)
    }

    /// The clock or the bell asked for our notifications panel: toggle it on the pointer's dock.
    fn toggle_notify(&mut self) {
        let mut p = POINT::default();
        unsafe { _ = GetCursorPos(&mut p) };
        let Some((at, bar, from)) = self.dock_at_cursor().map(|d| {
            (
                at_for(d, &self.settings),
                d.tray_ctx().bar,
                d.island_at(p.x),
            )
        }) else {
            return;
        };
        self.notify
            .toggle(&mut self.apps, bar, from, &at, &self.settings);
    }

    /// Win+N (keyhook.rs): our notifications panel, our other popups gone. Out of the island of
    /// what opens it (the bell, else the clock), as with a click there.
    fn notify_key(&mut self) {
        if self.notify.is_open() {
            return self.notify.close();
        }
        self.close_popups();
        self.reveal_at_cursor(|_| true);
        let Some(d) = self.dock_at_cursor() else {
            return;
        };
        let (at, ctx) = (at_for(d, &self.settings), d.tray_ctx());
        let card = |kind: &str| {
            self.settings
                .widgets
                .iter()
                .filter(|w| w.kind == kind)
                .find_map(|w| Some(d.widget_anchor(self.widgets.slot_of(&w.id)?)?.card))
        };
        let r = self
            .tray
            .bell(&ctx)
            .or_else(|| card("notifications"))
            .or_else(|| card("clock"));
        let from = d.island_at(r.map_or(ctx.left, |r| (r.left + r.right) / 2));
        self.notify
            .show(&mut self.apps, ctx.bar, from, &at, &self.settings);
    }

    /// Our Start menu over dock `key`'s Start tile (from the tile's context menu).
    fn open_start(&mut self, key: &str) {
        let Some(d) = self.docks.iter_mut().find(|d| d.mon.key == key) else {
            return;
        };
        d.reveal();
        let at = at_for(d, &self.settings);
        self.start_menu.show(
            &mut self.apps,
            d.tray_ctx().bar,
            d.start_origin(),
            d.start_x(),
            &at,
            &self.settings,
        );
    }

    /// The context menu of an app row in our Start menu, at the pointer (below it when it fits).
    fn start_app_menu(&mut self, key: &str, name: &str) {
        let Some(at) = self.dock_at_cursor().map(|d| menu::At {
            up: false,
            ..at_for(d, &self.settings)
        }) else {
            return;
        };
        let img = self.apps.icon(key);
        let items = menu::start_app_items(
            crate::lang::is_es(&self.settings.lang),
            key,
            name,
            img,
            &self.apps,
        );
        self.menu.show(items, at, &self.settings);
    }

    /// The context menu of a file or folder among Start's search results, as the app rows'.
    fn start_file_menu(&mut self, path: &str, name: &str) {
        let Some(at) = self.dock_at_cursor().map(|d| menu::At {
            up: false,
            ..at_for(d, &self.settings)
        }) else {
            return;
        };
        let img = self.apps.icon(path);
        // Pinned as a file dropped on the bar is (a shortcut by its program): to Start and the taskbar alike.
        let pins = zlagdock_core::shell::apps::pin_target(path).map(|(key, n)| {
            let on_bar = self.apps.is_pinned(&key);
            (key, n, on_bar)
        });
        let items = menu::start_file_items(
            crate::lang::is_es(&self.settings.lang),
            path,
            name,
            img,
            pins,
        );
        self.menu.show(items, at, &self.settings);
    }

    /// The Win key alone (keyhook.rs): toggle our Start menu on the dock of the pointer's monitor.
    fn start_key(&mut self) {
        if self.start_menu.is_open() {
            return self.start_menu.close();
        }
        if let Some(key) = self.dock_at_cursor().map(|d| d.mon.key.clone()) {
            self.open_start(&key);
        }
    }

    /// Win+C (keyhook.rs): toggle the charms bar on the pointer's monitor. Our other popups go.
    fn toggle_charms(&mut self) {
        if !self.settings.charms {
            return;
        }
        let Some(at) = self.dock_at_cursor().map(|d| at_for(d, &self.settings)) else {
            return;
        };
        if !self.charms.is_open() {
            self.close_popups();
        }
        self.charms.toggle(&at, &self.settings);
    }

    /// A key of Z LAG Dock's Alt+Tab (keyhook.rs): on the pointer's monitor, our other popups gone.
    fn tab_key(&mut self, ask: crate::keyhook::Tab) {
        let new = !self.switcher.is_open();
        if new {
            self.reveal_at_cursor(Settings::islands); // it comes out of its island
        }
        let Some((at, bar, from)) = self.dock_at_cursor().map(|d| {
            (
                at_for(d, &self.settings),
                (!d.hidden).then(|| d.tray_ctx().bar),
                d.apps_island().filter(|_| new),
            )
        }) else {
            return crate::keyhook::tabs_closed();
        };
        if new {
            self.close_popups();
        }
        self.switcher
            .key(ask, &mut self.apps, &self.settings, &at, bar, from);
    }

    /// A charm was picked (its bar is closed): Start is the Win key's (ours or Windows'), the others
    /// open a Windows page (popups/charms.rs `run`).
    fn charm(&mut self, id: &str) {
        match id {
            "start" if self.settings.start_menu != "windows" => self.start_key(),
            "start" => apps::start_menu(),
            _ => charms::run(id),
        }
    }

    /// Where the on-screen indicator shows: over the bar of the pointer's monitor.
    fn osd_place(&self) -> Option<osd::Place> {
        let d = self.dock_at_cursor()?;
        let bar = (!d.hidden).then(|| d.tray_ctx().bar);
        Some(osd::Place {
            mon: d.mon.rect,
            scale: d.mon.scale,
            hz: d.mon.hz,
            bar,
            edge: d.edge(),
        })
    }

    /// The dock of the pointer's monitor (else the first).
    fn dock_at_cursor(&self) -> Option<&Dock> {
        let mut p = windows::Win32::Foundation::POINT::default();
        unsafe { _ = GetCursorPos(&mut p) };
        let inside = |d: &&Dock| {
            (d.mon.rect.left..d.mon.rect.right).contains(&p.x)
                && (d.mon.rect.top..d.mon.rect.bottom).contains(&p.y)
        };
        self.docks.iter().find(inside).or(self.docks.first())
    }

    /// The menu of one of Explorer's tray icons (tray.rs `System`); `out`: it's taken out onto the bar.
    fn system_menu(&mut self, s: crate::tray::System, at: menu::At, out: bool) {
        self.preview.hide();
        self.menu.show(
            menu::system_items(
                crate::lang::is_es(&self.settings.lang),
                s,
                out,
                self.tray.state_on(s),
                self.tray.opens_on_click(s.name()),
            ),
            at,
            &self.settings,
        );
    }

    /// The context menu, the previews and the peek, our Start menu, the quick editor.
    fn close_popups(&mut self) {
        if self.editor.close() {
            self.quick_closed();
        }
        self.menu.close();
        self.preview.hide();
        self.start_menu.close();
        self.notify.close();
        self.charms.close();
        self.folder_pop.close();
        self.switcher.close();
    }

    /// A click on folder `fid` (app tile `i` of dock `key`) when folders open as a panel: open it
    /// over the folder, or close it. `hover`: the pointer rested on it instead (it opens, as a
    /// hover panel).
    fn folder_panel(&mut self, key: String, i: usize, fid: String, hover: bool) {
        if self.folder_pop.is_open_for(&fid) {
            return self.folder_pop.close();
        }
        if self.folder_pop.just_closed(&fid) {
            return;
        }
        let Some(d) = self.docks.iter().find(|d| d.mon.key == key) else {
            return;
        };
        let (Some(anchor), at) = (d.tile_anchor(i, 6.0), at_for(d, &self.settings)) else {
            return;
        };
        let from = d
            .island_at(anchor.x)
            .filter(|_| !crate::ui::flat(&self.settings))
            .map(|(s, o, _)| (s, o));
        let Some((title, tint)) = self
            .apps
            .view(&key)
            .get(i)
            .map(|t| (t.name.to_string(), t.tint))
        else {
            return;
        };
        let list = self
            .apps
            .folder_apps(&key, &fid, (folder::ICON * at.scale).round() as u32);
        self.preview.hide();
        self.menu.close();
        self.folder_pop.show(
            &fid,
            &title,
            tint,
            list,
            self.apps.active,
            anchor,
            from,
            &at,
            crate::lang::is_es(&self.settings.lang),
            hover,
        );
    }

    /// `app` is dragged out of the open folder panel, the pointer at screen point `p`: a tile dragged
    /// along the panel's bar.
    fn carry(&mut self, app: &str, p: POINT) {
        let Some(key) = self.folder_pop.dock().map(str::to_string) else {
            return;
        };
        let new = if self.apps.carrying() {
            None
        } else {
            self.apps.carry(&key, app)
        };
        if new.is_some() {
            self.preview.hide();
            self.refresh_tiles();
        }
        let Some(d) = self.docks.iter_mut().find(|d| d.mon.key == key) else {
            return;
        };
        if let Some(i) = new {
            d.grab(i);
        }
        if self.apps.carrying()
            && let Some(Action::Reorder(from, to)) = d.carry(p)
        {
            self.apps.reorder(&key, from, to);
            d.set_tiles(&self.apps);
        }
    }

    /// The app dragged out of a folder panel is let go on the bar (on another app or folder, into it),
    /// or goes `back` into its folder.
    fn carry_end(&mut self, back: bool) {
        self.preview.hide();
        if !self.apps.carrying() {
            return;
        }
        let onto = self
            .docks
            .iter_mut()
            .find_map(|d| Some((d.let_go()?, d.mon.key.clone())));
        self.apps.carry_end(back);
        if !back && !onto.is_some_and(|((from, onto), key)| self.apps.merge(&key, from, onto)) {
            self.apps.save();
        }
        self.refresh_tiles();
    }

    /// Music's waves came just now, and will again in a moment: what glides at their pace goes along
    /// with them instead of drawing frames of its own in between.
    fn rides(&self, now: Instant) -> bool {
        self.waved
            .is_some_and(|t| now - t < Duration::from_millis(50))
    }

    /// What pours panels out of the islands (Start and Alt+Tab go their own way).
    fn pours(&mut self) -> [&mut dyn Pours; 4] {
        [
            &mut self.notify,
            &mut self.widgets,
            &mut self.tray,
            &mut self.folder_pop,
        ]
    }

    /// Animate, draw what changed; how long the loop may sleep (None: until a message).
    fn frame(&mut self) -> Option<Duration> {
        let now = Instant::now();
        let t = (now - self.start).as_secs_f32();
        let Args {
            quit_after,
            sweep_after,
            sweep_secs,
            ..
        } = self.args;
        if quit_after.is_some_and(|q| t >= q) {
            unsafe { PostQuitMessage(0) };
        }
        let sweep = sweep_after
            .filter(|&s| t >= s && t < s + sweep_secs)
            .map(|s| ((t - s) * 2.0).sin());
        // First frame after idle: one refresh period, not the whole idle time.
        let fastest = self.docks.iter().map(|d| d.mon.hz).max().unwrap_or(60);
        let dt = if self.animating {
            (now - self.last).as_secs_f32().min(0.1)
        } else {
            1.0 / fastest as f32
        };
        self.last = now;

        // Due widgets first, so a card that changed width is laid out before this frame's step.
        self.widgets.wake_due(now, false);
        self.sync_widgets();
        if self.widgets.take_came() {
            self.docks.iter_mut().for_each(|d| d.glide(now));
        }
        let mut hz = 0;
        let start_open = self.start_menu.is_open();
        self.widgets.grow(now);
        self.start_menu.grow(now);
        self.switcher.grow(now);
        self.pours().into_iter().for_each(|p| p.pour_step(now));
        // What keeps on screen a bar that hides by itself.
        let busy = start_open
            || self.menu.is_open()
            || self.preview.is_open()
            || self.notify.is_open()
            || self.widgets.is_open()
            || self.tray.is_open()
            || self.folder_pop.is_open()
            || self.quick.is_some()
            || self.apps.carrying()
            || self.peeked
            || (self.switcher.is_open() && self.settings.islands());
        let mut tuck = None;
        let mut docks = std::mem::take(&mut self.docks);
        for d in &mut docks {
            tuck = [tuck, d.tuck(busy, now, dt)].into_iter().flatten().min();
            d.set_start_open(start_open);
            d.part(self.widgets.grown(d.hwnd()));
            let h = d.hwnd();
            let mut out: Vec<_> = self.switcher.poured(h).into_iter().collect();
            self.pours().into_iter().for_each(|p| p.poured(h, &mut out));
            d.pour(self.start_menu.poured(h), out);
            // The synthetic hover is on the primary dock only, like a real pointer.
            if d.step(dt, sweep.filter(|_| d.mon.key == "main")) {
                hz = hz.max(d.mon.hz);
            }
            self.widgets.follow(d);
            self.start_menu.follow(d);
            self.switcher.follow(d);
            self.pours().into_iter().for_each(|p| p.pour_follow(d));
        }
        self.docks = docks;
        let hidden: Vec<RECT> = self
            .docks
            .iter()
            .filter(|d| d.hidden)
            .map(|d| d.mon.rect)
            .collect();
        if !hidden.is_empty() {
            self.tray.clear_tip_if_hidden(&hidden);
        }
        slint::platform::update_timers_and_animations();
        // The hidden icons and another panel, never both: the one that came last stays.
        if self.tray.is_open()
            && (self.widgets.is_open()
                || self.start_menu.is_open()
                || self.notify.is_open()
                || self.folder_pop.is_open())
        {
            if self.tray_up {
                self.tray.close()
            } else {
                self.widgets.close()
            }
        }
        self.tray_up = self.tray.is_open();
        self.tray.frame(); // timer / mouse-hook flags, popups
        self.widgets.frame(); // popover timers, its window
        hz = hz.max(self.widgets.animating().unwrap_or(0));
        self.menu.frame();
        // The panel closed under a drag out of it (a key, the displays changed): nothing moves.
        if self.apps.carrying() && !self.folder_pop.dragging() {
            self.carry_end(true);
        }
        // The previews of a folder panel's app go with the panel, which waits for them.
        if self.preview.of_panel() && !self.folder_pop.is_open() {
            self.preview.hide();
        }
        self.preview.frame(&self.apps, &self.settings, &self.docks);
        self.folder_pop.hold(self.preview.of_panel());
        self.start_menu
            .panels(&mut self.widgets, &self.settings, &mut self.apps); // its blocks of widgets
        self.start_menu.frame(&mut self.apps);
        self.notify
            .frame(&mut self.apps, self.settings.notify_panel == "Z LAG Dock");
        self.charms.frame();
        self.switcher.frame(&mut self.apps, &self.settings);
        hz = hz.max(self.switcher.animating().unwrap_or(0));
        self.folder_pop.frame();
        hz = hz.max(self.folder_pop.animating().unwrap_or(0));
        if let Some(out) = self.editor.frame() {
            self.editor_out(out);
        }
        if self.editor.turned()
            && let Some((id, dock)) = self.quick.clone()
        {
            self.pin(&id, &dock);
            hz = hz.max(self.widgets.animating().unwrap_or(0));
        }
        hz = hz.max(self.editor.animating().unwrap_or(0));
        self.osd.frame();
        hz = hz.max(self.osd.animating().unwrap_or(0));
        self.banners.frame(
            &mut self.apps,
            &self.settings,
            &self.docks,
            self.notify.is_open(),
        );
        hz = hz.max(self.banners.animating().unwrap_or(0));
        hz = hz
            .max(self.menu.animating().unwrap_or(0))
            .max(self.preview.animating().unwrap_or(0))
            .max(self.start_menu.animating().unwrap_or(0))
            .max(self.notify.animating().unwrap_or(0))
            .max(self.charms.animating().unwrap_or(0));
        if self.tray.animating() {
            hz = hz.max(fastest);
        }
        self.sync_tray();
        for d in &mut self.docks {
            d.render();
            hz = hz.max(d.animating().unwrap_or(0));
        }
        if self.args.frame_times && hz > 0 {
            eprintln!(
                "{:.2} ms of work, {:.2} ms since the last frame",
                now.elapsed().as_secs_f32() * 1000.0,
                dt * 1000.0
            );
        }
        self.animating = hz > 0;
        // A bubble growing on a fast display (the whole bar moves with it, every pixel drawn here)
        // whose frames don't fit with some to spare: every other refresh until it arrives, even,
        // instead of missing one now and then. (One alone, the first, says nothing of the rest.)
        self.late = if now.elapsed().as_secs_f32() > 0.75 / fastest as f32 {
            self.late.saturating_add(1)
        } else {
            0
        };
        self.halved = (self.widgets.growing()
            || self.start_menu.growing()
            || self.switcher.growing()
            || self.pours().into_iter().any(|p| p.pouring()))
            && fastest >= 100
            && (self.halved || self.late > 3);

        // While something moves, the next frame at the display's next refresh (DwmFlush waits for
        // it): a refresh period slept after drawing came late by the drawing's time, every frame.
        // What asks for less than the display's rate sleeps until its own next frame instead.
        let mut wait = if hz >= fastest {
            unsafe { _ = windows::Win32::Graphics::Dwm::DwmFlush() };
            if self.halved {
                unsafe { _ = windows::Win32::Graphics::Dwm::DwmFlush() };
            }
            Some(Duration::ZERO)
        } else if hz > 0 {
            let ride = if hz <= 30 && self.rides(now) {
                1.5
            } else {
                1.0
            };
            Some(Duration::from_secs_f32(ride / hz as f32).saturating_sub(now.elapsed()))
        } else {
            slint::platform::duration_until_next_timer_update()
        };
        let mut until = |d: Option<Duration>| {
            if let Some(d) = d {
                wait = Some(wait.map_or(d, |w| w.min(d)));
            }
        };
        until(tuck);
        until(
            self.widgets
                .next_wake()
                .map(|w| w.saturating_duration_since(now)),
        );
        until(
            self.banners
                .next_wake()
                .map(|w| w.saturating_duration_since(now)),
        );
        until(
            self.switcher
                .next_wake()
                .map(|w| w.saturating_duration_since(now)),
        );
        until(
            self.osd
                .next_wake()
                .map(|w| w.saturating_duration_since(now)),
        );
        until(
            self.editor
                .next_wake()
                .map(|w| w.saturating_duration_since(now)),
        );
        // Pending test deadlines.
        for d in [sweep_after, sweep_after.map(|s| s + sweep_secs), quit_after]
            .into_iter()
            .flatten()
        {
            if d > t {
                until(Some(Duration::from_secs_f32(d - t)));
            }
        }
        wait
    }
}

/// The menu of an app, on the bar or in a folder's panel (`inside`: shown in a folder).
fn app_menu(
    apps: &Apps,
    s: &Settings,
    app: &str,
    name: &str,
    img: slint::Image,
    inside: bool,
    wins: &[(isize, String)],
) -> Vec<menu::Item> {
    let es = crate::lang::is_es(&s.lang);
    let mut m = menu::app_items(es, app, name, img, apps.is_pinned(app), wins, s);
    // Into a folder or out of it, with the pin rows: after Start's.
    let at = m
        .iter()
        .position(
            |it| matches!(it, menu::Item::Row(r) if matches!(r.cmd, Some(menu::Cmd::StartPin(..)))),
        )
        .map_or(m.len(), |k| k + 1);
    m.splice(
        at..at,
        menu::folder_app_rows(es, app, inside || apps.in_folder(app), &apps.folder_list()),
    );
    m
}

/// Where dock `d`'s menus and Start open.
fn at_for(d: &Dock, s: &Settings) -> menu::At {
    menu::At {
        dock: d.mon.key.clone(),
        mon: d.mon.rect,
        scale: d.mon.scale,
        hz: d.mon.hz,
        up: s.position == Position::Bottom,
        edge: d.edge(),
    }
}

/// Largest icon a dock, Alt + Tab or Start can show, physical px: what to extract (a smaller one, enlarged, is blurry).
fn icon_px(s: &Settings, scale: f32) -> i32 {
    let mag = if s.magnify {
        s.magnify_scale.max(1.0)
    } else {
        1.0
    };
    let tabs = if s.alt_tab {
        switcher::icon_size(s)
    } else {
        0.0
    };
    ((s.icon_size * mag).max(tabs).max(start::icon_size(s)) * scale).ceil() as i32
}

/// Until WM_QUIT.
pub fn run(mut app: App) {
    let sleeper = Sleeper::new();
    loop {
        // Slint's clock to now before the input: after a still moment it's still the last frame's,
        // and an animation that input starts (a wheel notch scrolling a list, a click expanding)
        // would start that far back and be over by the next frame: a jump instead of a glide.
        slint::platform::update_timers_and_animations();
        let mut msg = MSG::default();
        while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
            if msg.message == WM_QUIT {
                return;
            }
            unsafe {
                _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        for (h, m) in platform::take_msgs() {
            app.on_msg(h, m);
        }
        platform::drain(|e| app.on_event(e));
        if crate::keyhook::take() && app.settings.start_menu != "windows" {
            app.start_key();
        }
        // Windows' Start came up all the same (a Win the hook couldn't take, a touch gesture):
        // it was shut and has given the focus back, so Z LAG Dock's instead.
        if apps::take_start_shut()
            && app.settings.start_menu != "windows"
            && !app.start_menu.is_open()
        {
            app.start_key();
        }
        if notify::take_request() {
            app.toggle_notify();
        }
        if crate::keyhook::take_notes() {
            app.notify_key();
        }
        if let Some(i) = crate::keyhook::take_number() {
            app.number_key(i);
        }
        if crate::keyhook::take_charms() {
            app.toggle_charms();
        }
        for ask in crate::keyhook::take_tabs() {
            app.tab_key(ask);
        }
        // The volume keys (Z LAG Dock's while `osdVolume` is on), and what posted the indicator.
        if let Some((steps, mutes)) = crate::keyhook::take_volume() {
            let at = app.osd_place();
            app.osd.keys(steps, mutes, at, &app.settings);
        }
        for n in osd::take_posted() {
            let at = app.osd_place();
            app.osd.note(n, at, &app.settings);
        }
        // Space plays or pauses the player under the pointer (a preview's, the media widget), and
        // only there: the pointer must really be on one of Z LAG Dock's windows, whatever a widget
        // thinks (a panel closed under the pointer never heard it leave, and took every Space).
        crate::keyhook::set_space(
            app.settings.media_space
                && !app.start_menu.is_open()
                && (app.preview.hears_space() || app.widgets.hears_space())
                && crate::keyhook::pointer_on_dock(),
        );
        if crate::keyhook::take_space() {
            app.preview.space();
            app.widgets.space();
        }
        app.arrange_poll(); // Esc under a drag of the bar's pieces
        app.panel_poll(); // Esc / a press outside while a clicked panel is up
        if app.apps.take_icons() {
            app.refresh_tiles(); // icons the worker finished
        }
        let settle = app.settle_displays();
        let wait = app.frame();
        let wait = settle.map_or(wait, |s| Some(wait.map_or(s, |w| w.min(s))));
        sleeper.sleep(wait);
    }
}

/// True when the foreground window is one of Z LAG Dock's own popups on a different monitor from `dock`.
fn own_popup_elsewhere(dock: isize) -> bool {
    use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONEAREST, MonitorFromWindow};
    unsafe {
        let fg = GetForegroundWindow();
        if fg.is_invalid() {
            return false;
        }
        apps::is_own(fg)
            && MonitorFromWindow(fg, MONITOR_DEFAULTTONEAREST)
                != MonitorFromWindow(HWND(dock as _), MONITOR_DEFAULTTONEAREST)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Foundation::RECT;

    #[test]
    fn icons_are_extracted_for_the_biggest_place_they_show_in() {
        let with = |menu: &str, icon_size| {
            icon_px(
                &Settings {
                    start_menu: menu.into(),
                    icon_size,
                    magnify: false,
                    alt_tab: false,
                    ..Default::default()
                },
                1.5,
            )
        };
        assert_eq!(
            (
                with("windows", 16.0),
                with("full", 16.0),
                with("win8", 16.0),
                with("full", 60.0)
            ),
            (24, 72, 96, 90)
        );
    }

    #[test]
    fn display_bursts_settle_even_if_messages_keep_arriving() {
        let first = Instant::now();
        let mut change = DisplayChange {
            first,
            last: first,
            retries: 0,
        };
        assert_eq!(change.wait(first), Duration::from_millis(250));
        change.last += Duration::from_millis(180);
        assert_eq!(
            change.wait(first + Duration::from_millis(430)),
            Duration::ZERO
        );
        change.last = first + Duration::from_millis(980);
        assert_eq!(change.wait(change.last), Duration::from_millis(20));
        assert_eq!(change.wait(first + Duration::from_secs(1)), Duration::ZERO);
    }

    /// Run alone on an interactive desktop. Real layered windows, simulated monitor snapshots,
    /// no shell ownership or changes to the machine's display settings.
    #[test]
    #[ignore = "opens overlay windows and initializes the process-wide Slint platform"]
    fn mixed_dpi_overlay() {
        let dir =
            std::env::temp_dir().join(format!("Z LAG Dock-display-test-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        settings::set_dir(dir.clone());
        std::fs::write(
            settings::path(),
            r#"{"osdVolume":false,"mediaSpace":false,"startMenu":"windows","widgets":[]}"#,
        )
        .unwrap();
        unsafe {
            use windows::Win32::UI::HiDpi::*;
            _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            windows::Win32::System::Ole::OleInitialize(None).unwrap();
        }
        platform::init();
        let mut app = App::new(Args {
            shell: false,
            lift: 0.0,
            sweep_after: None,
            sweep_secs: 0.0,
            frame_times: false,
            quit_after: Some(5.0),
        });
        let mut main = dock::Monitor {
            rect: RECT {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1080,
            },
            key: "main".into(),
            device: "a".into(),
            scale: 1.0,
            hz: 144,
        };
        let mut side = dock::Monitor {
            rect: RECT {
                left: -2560,
                top: -360,
                right: 0,
                bottom: 1080,
            },
            key: "dock:-2560:-360".into(),
            device: "b".into(),
            scale: 1.5,
            hz: 60,
        };
        app.sync_docks(vec![main.clone(), side.clone()]);
        let ids = |app: &App| app.docks.iter().map(Dock::hwnd).collect::<Vec<_>>();
        let original = ids(&app);
        let check = |app: &mut App| {
            app.frame();
            for d in &app.docks {
                let mut r = RECT::default();
                unsafe { GetWindowRect(d.hwnd(), &mut r).unwrap() };
                let m = d.mon.rect;
                assert_eq!((r.left, r.right, r.bottom), (m.left, m.right, m.bottom));
                assert!(r.top >= m.top && r.top < m.bottom);
            }
        };
        check(&mut app);
        app.on_msg(HWND::default(), Msg::Dpi(144)); // an unrelated popup
        app.on_msg(original[1], Msg::Dpi(144)); // already placed at this scale
        assert!(app.displays.is_none());
        app.sync_docks(Vec::new());
        assert_eq!(ids(&app), original);
        main.rect = RECT {
            left: 0,
            top: 0,
            right: 1280,
            bottom: 720,
        };
        main.scale = 1.25;
        side.rect = RECT {
            left: 1280,
            top: 0,
            right: 5120,
            bottom: 2160,
        };
        side.scale = 2.0;
        side.key = "dock:1280:0".into();
        app.sync_docks(vec![main.clone(), side.clone()]);
        check(&mut app);
        assert_eq!(ids(&app), original);
        app.sync_docks(vec![main.clone()]);
        assert_eq!(ids(&app), [original[0]]);
        app.sync_docks(vec![main, side]);
        assert_eq!(ids(&app)[0], original[0]);
        check(&mut app);
        drop(app);
        // Discovering running apps can also cache shortcuts in this test's links folder.
        _ = std::fs::remove_dir_all(dir);
    }
}
