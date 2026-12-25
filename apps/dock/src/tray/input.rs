//! The tray's input: hovering, clicking and dragging icons, on the bar and in the panel.
use super::*;
use std::sync::Mutex;
use windows::core::BOOL;
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITORINFOEXW, MONITOR_DEFAULTTONEAREST};
use windows::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClassNameW, GetWindowRect, GetWindowThreadProcessId, HWND_TOPMOST, IsWindow, IsWindowVisible, PostMessageW, SetWindowPos,
    SWP_NOACTIVATE, SWP_NOSIZE, WM_CLOSE,
};

impl Tray {
    pub(super) fn slot_at(&self, x: f32) -> Option<&Slot> {
        let g = self.look.slot_gap / 2.0;
        self.row.iter().find(|s| x >= s.x - g && x < s.x + s.a + g)
    }

    /* ---------------- input ---------------- */

    /// The pointer on a dock's tray row (see `Action::Tray`). Some: a right click on one of
    /// Explorer's icons, app.rs shows ZLagDock's menu for it.
    pub fn input(&mut self, d: &mut Dock, ev: TrayIn) -> Option<System> {
        if !self.live {
            return None;
        }
        let np = self.pinned.len();
        let m = self.slot_at(ev.x).map(|s| s.m);
        match ev.what {
            TrayWhat::Move => {
                d.ui.set_tray_hot(m.map_or(-1, |m| m as i32));
                self.close_t.stop(); // back on the bar
                self.move_press(ev.screen);
                // Not while a button is held (a press, a drag): nothing pops up meanwhile.
                if self.press.is_none() {
                    let id = m.filter(|&m| m < np).and_then(|m| self.pinned.get(m)).map(|&i| self.items[i].id.clone());
                    self.hover_icon(id, &d.tray_ctx());
                }
            }
            TrayWhat::Out => {
                d.ui.set_tray_hot(-1);
                self.hover_icon(None, &d.tray_ctx());
                if self.panel.is_some() {
                    self.close_later();
                }
            }
            TrayWhat::Down(Button::Left) => {
                self.forget_tip();
                self.dismiss_menu();
                if let Some(m) = m {
                    let id = self.pinned.get(m).map(|&i| self.items[i].id.clone()).unwrap_or_default();
                    self.press = Some(Press { id, src: Src::Bar, ctx: d.tray_ctx(), start: ev.screen, moved: false });
                    d.set_tray_grab(true);
                }
            }
            TrayWhat::Down(_) => {
                self.forget_tip();
                self.dismiss_menu();
            }
            TrayWhat::Up(Button::Left) => {
                d.set_tray_grab(false);
                self.from = m.filter(|&m| m == np && self.panel.is_none()).and_then(|_| d.island_at(ev.screen.x)).map(|(s, o, _)| (s, o));
                self.release(ev.screen);
            }
            TrayWhat::Up(Button::Right) => {
                if let Some(&i) = m.filter(|&m| m < np).and_then(|m| self.pinned.get(m)) {
                    let id = self.items[i].id.clone();
                    return self.right_click(&id, &d.tray_ctx());
                }
            }
            TrayWhat::Up(Button::Middle) => {
                if let Some(&i) = m.and_then(|m| self.pinned.get(m)) {
                    self.middle_click(&self.items[i].id.clone(), &d.tray_ctx());
                }
            }
            TrayWhat::Wheel(d) => {
                if let Some(&i) = m.and_then(|m| self.pinned.get(m)) {
                    self.wheel(&self.items[i].id, d);
                }
            }
        }
        None
    }

    /// A press hides the hovered icon's tooltip (and the pending one) until the pointer moves to
    /// another icon, as Windows does.
    pub(super) fn forget_tip(&mut self) {
        self.unpop();
        self.tip_t.stop();
        self.tip_next = None;
        if self.tip.as_ref().is_some_and(|t| t.bar) {
            self.tip = None;
        }
    }

    /// Input on the panel's window.
    pub fn owns(&self, h: windows::Win32::Foundation::HWND) -> bool {
        self.panel.as_ref().is_some_and(|p| p.layer.hwnd == h)
    }

    /// Input on the panel's window; Some as in [`Tray::input`].
    pub fn panel_msg(&mut self, m: Msg) -> Option<System> {
        let Some(p) = &mut self.panel else { return None };
        let (k, base) = (p.ctx.scale, p.layer.pos);
        let (dx, dy) = (p.rect.left - base.x, p.rect.top - base.y); // where what's in it starts
        let screen = |x: i32, y: i32| POINT { x: base.x + x, y: base.y + y };
        let lk = self.look;
        let cell = |x: i32, y: i32, n: usize| lk.cell_at((x - dx) as f32 / k, (y - dy) as f32 / k, n);
        let mut new_tip: Option<Option<(String, usize)>> = None;
        let mut on: Option<Option<String>> = None; // the icon under the pointer, for its app
        match m {
            Msg::Move(x, y) => {
                let hot = cell(x, y, p.list.len());
                on = Some(hot.map(|i| p.list[i].clone()));
                if hot != p.hot {
                    p.hot = hot;
                    p.ui.set_hot(hot.map_or(-1, |i| i as i32));
                    new_tip = Some(hot.and_then(|i| self.items.iter().find(|it| it.id == p.list[i]).map(|it| (it.tip.clone(), i))));
                }
                self.close_t.stop();
                self.move_press(screen(x, y));
            }
            Msg::Leave => {
                p.hot = None;
                p.ui.set_hot(-1);
                new_tip = Some(None);
                on = Some(None);
                self.close_later();
            }
            Msg::Down(Button::Left, x, y) => {
                let id = cell(x, y, p.list.len()).map(|i| p.list[i].clone());
                let ctx = p.ctx;
                self.forget_tip();
                self.dismiss_menu();
                if let Some(id) = id {
                    self.press = Some(Press { id, src: Src::Panel, ctx, start: screen(x, y), moved: false });
                }
            }
            Msg::Down(..) => {
                self.forget_tip();
                self.dismiss_menu();
            }
            // Windows 7's "Customize...": ZLagDock's own tray settings.
            Msg::Up(Button::Left, _, y) if lk.win7 && self.press.is_none() && y as f32 / k >= p.layer.size.cy as f32 / k - lk.foot + 8.0 => {
                self.close();
                crate::settings_proc::open_settings(Some("tray"));
            }
            Msg::Up(Button::Left, x, y) => self.release(screen(x, y)),
            Msg::Up(Button::Right, x, y) => {
                if let Some(id) = cell(x, y, p.list.len()).map(|i| p.list[i].clone()) {
                    let ctx = p.ctx;
                    return self.right_click(&id, &ctx);
                }
            }
            Msg::Up(Button::Middle, x, y) => {
                if let Some(id) = cell(x, y, p.list.len()).map(|i| p.list[i].clone()) {
                    let ctx = p.ctx;
                    self.middle_click(&id, &ctx);
                }
            }
            Msg::Wheel(d, x, y) => {
                if let Some(id) = cell(x, y, p.list.len()).map(|i| p.list[i].clone()) {
                    self.wheel(&id, d);
                }
            }
            _ => {}
        }
        if let Some(on) = on.filter(|_| self.press.is_none()) {
            self.tell_hover(on.as_deref());
        }
        if let Some(mut t) = new_tip {
            // The app may show something of its own there instead, once the pointer rests.
            if let Some((_, j)) = t
                && let Some(pn) = &self.panel
                && let Some(key) = self.items.iter().find(|it| it.id == pn.list[j]).map(|it| it.key.clone())
                && core::own_tip(&key)
            {
                t = None;
                let (l, u, r, b) = self.cell_box(pn, j);
                if self.press.is_none() {
                    self.rest_next = Some((key, RECT { left: l as i32, top: u as i32, right: r as i32, bottom: b as i32 }));
                    let f = self.flags.clone();
                    self.tip_t.start(TimerMode::SingleShot, Duration::from_millis(TIP_MS), move || f.tip.set(true));
                }
            }
            self.set_tip(t);
        }
        None
    }

    /// Pointer moved (screen px) with the button held: the chevron slides, an icon starts a drag.
    pub(super) fn move_press(&mut self, p: POINT) {
        let Some(mut pr) = self.press.take() else { return };
        if !self.movable {
            self.press = Some(pr); // a click still opens the menu or starts the icon; nothing drags
            return;
        }
        let k = pr.ctx.scale;
        let (dx, dy) = ((p.x - pr.start.x) as f32, (p.y - pr.start.y) as f32);
        if pr.id.is_empty() {
            let along = if pr.ctx.edge.vertical() { dy } else { dx }; // the chevron slides along the bar
            if pr.moved || along.abs() >= DRAG_PX * k {
                if !pr.moved {
                    pr.moved = true;
                    self.close();
                }
                // Slot among the other slots whose middle is right of the pointer.
                let x = pr.ctx.along(p);
                let others: Vec<&Slot> = self.row.iter().filter(|s| s.m != self.pinned.len()).collect();
                let at = others.iter().position(|s| x < s.x + s.a / 2.0).unwrap_or(others.len()) as i32;
                if at != self.chevron_at {
                    self.chevron_at = at;
                    self.build_row();
                }
            }
        } else {
            if !pr.moved && dx.hypot(dy) >= DRAG_PX * k {
                pr.moved = true;
                if let Some(it) = self.items.iter().find(|i| i.id == pr.id) {
                    self.drag = Some((pr.id.clone(), ghost(it.img.clone(), k, p)));
                    self.sync_slots();
                    self.fill_panel();
                }
            }
            if let Some((_, g)) = &mut self.drag {
                let s = (GHOST * k).round() as i32;
                g.layer.place(POINT { x: p.x - s / 2, y: p.y - s / 2 }, SIZE { cx: s, cy: s }, k);
            }
        }
        self.press = Some(pr);
    }

    /// Left button up.
    pub(super) fn release(&mut self, p: POINT) {
        let Some(pr) = self.press.take() else { return };
        if pr.id.is_empty() {
            if pr.moved {
                self.save();
            } else if self.panel.is_some() {
                self.close();
            } else {
                self.open(pr.ctx);
            }
        } else if self.drag.is_some() {
            self.drop_icon(pr, p);
        } else {
            self.left_click(&pr.id, pr.src == Src::Panel, &pr.ctx);
        }
    }

    /// An icon was dragged and dropped at `p`.
    pub(super) fn drop_icon(&mut self, pr: Press, p: POINT) {
        let Some((id, _)) = self.drag.take() else { return };
        let mut rest: Vec<String> = self.pins.iter().filter(|x| **x != id).cloned().collect();
        if inside(&pr.ctx.bar, p) {
            // Before the first shown icon whose middle is right of the pointer, the dragged one aside
            // (by id: the pins also hold icons not shown now, so a count of shown ones is no index).
            let next = self
                .row
                .iter()
                .filter_map(|s| self.pinned.get(s.m).map(|&i| (s, &self.items[i].id)))
                .find(|(s, x)| **x != id && s.x + s.a / 2.0 >= pr.ctx.along(p))
                .and_then(|(_, x)| rest.iter().position(|r| r == x));
            rest.insert(next.unwrap_or(rest.len()), id);
            self.pins = rest;
        } else {
            self.pins = rest;
            // A status icon (or the bell) taken off the bar stays in the hidden icons (`pin_status`
            // skips those in `order`).
            if System::of(&id).and_then(System::auto_pin).is_some() && !self.order.contains(&id) {
                self.order.push(id.clone());
            }
            // Dropped inside the panel: that is where it lands in the panel's order.
            if let Some(pn) = self.panel.as_ref().filter(|pn| inside(&pn.rect, p)) {
                let cell = |j: usize| self.cell_box(pn, j);
                let others: Vec<(usize, &String)> = pn.list.iter().enumerate().filter(|(_, x)| **x != id).collect();
                let (px, py) = (p.x as f32, p.y as f32);
                let at = others
                    .iter()
                    .position(|&(j, _)| {
                        let (l, t, r, b) = cell(j);
                        py < t || (py <= b && px < (l + r) / 2.0)
                    })
                    .unwrap_or(others.len());
                let mut ids: Vec<String> = others.into_iter().map(|(_, x)| x.clone()).collect();
                ids.insert(at, id);
                self.order = ids;
            }
        }
        self.save();
        self.build_row();
        self.refresh_panel();
    }

    /// Writes only the tray's fields: apps/mod.rs keeps its own copy of the pins in the same file.
    pub(super) fn save(&self) {
        if let Err(e) = update_state(|s| (s.tray_pins, s.tray_order, s.chevron_at) = (self.pins.clone(), self.order.clone(), self.chevron_at)) {
            eprintln!("state.json: {e}");
        }
    }

    /// Panel cell `j` on screen (physical px): left, top, right, bottom.
    pub(super) fn cell_box(&self, pn: &Panel, j: usize) -> (f32, f32, f32, f32) {
        let (lk, k) = (self.look, pn.ctx.scale);
        let (c, r) = ((j % lk.cols) as f32, (j / lk.cols) as f32);
        let step = lk.cell + lk.cell_gap;
        let (l, t) = (pn.rect.left as f32 + (lk.pad + c * step) * k, pn.rect.top as f32 + (lk.pad + r * step) * k);
        (l, t, l + lk.cell * k, t + lk.cell * k)
    }

    /// Where icon `id` is on screen (physical px): its panel cell while the panel shows it, else
    /// its slot on the bar. Apps that place their menu by the icon ask for it (`tray_click`).
    pub(super) fn rect_of(&self, id: &str, ctx: &TrayCtx) -> Option<RECT> {
        let r = |(l, t, r, b): (f32, f32, f32, f32)| RECT { left: l.round() as i32, top: t.round() as i32, right: r.round() as i32, bottom: b.round() as i32 };
        if let Some(pn) = &self.panel
            && let Some(j) = pn.list.iter().position(|x| x == id)
        {
            return Some(r(self.cell_box(pn, j)));
        }
        let i = self.items.iter().position(|it| it.id == id)?;
        let m = self.pinned.iter().position(|&p| p == i)?;
        let s = self.row.iter().find(|s| s.m == m)?;
        Some(ctx.slot(s.x, s.a))
    }

    /// Where the bell is on the bar (None: not there).
    pub fn bell(&self, ctx: &TrayCtx) -> Option<RECT> {
        let id = &self.items.iter().find(|i| System::of(&i.id) == Some(System::Notifications))?.id;
        self.rect_of(id, ctx)
    }

    /* ---------------- clicks ---------------- */

    pub(super) fn left_click(&mut self, id: &str, from_panel: bool, ctx: &TrayCtx) {
        if let Some(s) = System::of(id) {
            // Windows 10 volume: a press closes the stock flyout if it is up; on the
            // panel-on-click route, show it here (the other route tries in run_click).
            if s == System::Volume && zlagdock_core::shell::is_win10() {
                let click = self.sys.get(s.name()).map(|c| c.click.clone()).unwrap_or_default();
                if matches!(click.as_str(), "panel" | "flyout" | "outputs") {
                    if stock_volume_close_if_open() {
                        if from_panel { self.close(); }
                        return;
                    }
                    if self.opens_on_click(s.name()) {
                        if let Some(r) = self.rect_of(id, ctx) && try_stock_volume(r) {
                            if from_panel { self.close(); }
                            return;
                        }
                        // Fall through: opens_on_click below opens our own panel.
                    }
                }
            }
            if self.opens_on_click(s.name()) {
                if !from_panel {
                    // Its panel, over it (app.rs, `take_click_panel`); the next click closes it.
                    self.forget_tip();
                    self.click_panel = self.rect_of(id, ctx).map(|r| (s.name(), r));
                    return;
                }
                // From the hidden icons, which close: its own click, or what it does by default.
                let c = self.sys.get(s.name()).cloned().unwrap_or_default();
                self.run_click(s, if c.click == "panel" { "flyout" } else { &c.click }, &c.command, self.rect_of(id, ctx));
                return self.close();
            }
            self.system_click(s, self.rect_of(id, ctx));
            if from_panel {
                self.close();
            }
            return;
        }
        let Some(key) = self.items.iter().find(|i| i.id == id).map(|i| i.key.clone()) else { return };
        let at = self.rect_of(id, ctx);
        let now = Instant::now();
        let dbl_ms = unsafe { GetDoubleClickTime() } as u64;
        let dbl = self.last_click.take().is_some_and(|(k, t)| k == key && now.duration_since(t) < Duration::from_millis(dbl_ms));
        if dbl {
            // What a real double click on the taskbar sends: the second press arrives as DBLCLK.
            self.click_t.stop();
            send(key, core::Click::Double, at);
            if from_panel {
                self.close();
            }
        } else {
            self.last_click = Some((key.clone(), now));
            send(key, core::Click::Left, at);
            if from_panel {
                // Many apps (Epic, SteelSeries...) open on double click: closing right away
                // would remove the icon before the second click lands.
                let f = self.flags.clone();
                self.click_t.start(TimerMode::SingleShot, Duration::from_millis(500), move || f.click.set(true));
            }
        }
    }

    /// A left click on one of Windows' icons (or one taken out): what the user set for it (Windows'
    /// panel by default).
    /// The microphone's always mutes or unmutes it.
    pub(super) fn system_click(&mut self, s: System, anchor: Option<RECT>) {
        if s == System::Mic {
            return set_mic_muted(!self.mic_muted);
        }
        let c = self.sys.get(s.name()).cloned().unwrap_or_default();
        self.run_click(s, &c.click, &c.command, anchor);
    }

    /// Click `click` (a `SysIcon::click`) on Windows' icon `s`; `command` for "custom".
    pub(super) fn run_click(&mut self, s: System, click: &str, command: &str, anchor: Option<RECT>) {
        // Windows 10 volume: the stock flyout first (sndvol, no mouse, no taskbar);
        // when it does not appear, our own panel (the flyout ms-controlcenter: would
        // open on Windows 11 does not exist here). A second press closes it.
        if s == System::Volume {
            if self.win10_volume(click, anchor) {
                return;
            }
            if zlagdock_core::shell::is_win10() && matches!(click, "panel" | "flyout" | "outputs") {
                if let Some(r) = anchor {
                    self.click_panel = Some((s.name(), r));
                    return;
                }
            }
        }
        let open = |u: &str| zlagdock_core::shell::apps::launch(u.into());
        // This click's press closed Windows' Quick Settings (flyouts::press): don't open it again.
        let qs_closed = flyouts::pressed() == Some(Flyout::QuickSettings);
        match click {
            "none" => {}
            // Its panel: the bar's row asked app.rs (`left_click`); taken out, its card opens it
            // (widgets/mod.rs).
            "panel" => {}
            // The language: the next layout, as Alt+Shift.
            "flyout" if s == System::Keyboard => keyboard::next(),
            // Keep awake: off, or on for the time its options say.
            "flyout" if s == System::Awake => {
                if crate::awake::on() {
                    crate::awake::set(false);
                } else {
                    crate::awake::keep_for(crate::widgets::awake::click_for(self.opts("awake")));
                }
                self.on_changed();
            }
            // Do not disturb, Windows' own: the bell follows it (`note_changed`).
            "dnd" => {
                std::thread::spawn(|| notifications::set_dnd(!notifications::dnd().unwrap_or(false)));
            }
            "settings" => open(s.settings()),
            "mixer" => open("ms-settings:apps-volume"),
            // Quick Settings' sound outputs page; a second click closes it (see below).
            "outputs" if !qs_closed => open("ms-controlcenter:volume"),
            // A program or link; none typed yet: nothing (not the default click).
            "custom" => {
                if !command.trim().is_empty() {
                    open(command.trim());
                }
            }
            "battery" => open("ms-settings:batterysaver"),
            "mode" => {
                // The next power mode (efficiency → balanced → performance → ...), like Windows' slider.
                std::thread::spawn(|| {
                    if let Some(m) = battery::power_mode() {
                        let all = battery::PowerMode::ALL;
                        let i = all.iter().position(|&x| x == m).unwrap_or(0);
                        battery::set_power_mode(all[(i + 1) % all.len()]);
                    }
                });
            }
            "awake" => {
                crate::awake::toggle();
                self.on_changed(); // its cup comes or goes
            }
            "wifi" => {
                std::thread::spawn(|| {
                    unsafe { _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) }; // WinRT radios
                    if let Some(on) = toggles::wifi_radio()
                        && toggles::toggle_set(toggles::Toggle::Wifi, !on).is_ok()
                    {
                        crate::popups::osd::post(crate::popups::osd::Note::Toggle(crate::popups::osd::Kind::Wifi, !on));
                    }
                });
            }
            "wifisettings" => open("ms-settings:network-wifi"),
            // Windows' Wi-Fi list (Windows 11: Quick Settings on its Wi-Fi page); a second click
            // closes it, as for the panel below.
            "networks" if !qs_closed => open(crate::widgets::network::NETWORKS),
            "bluetooth" => {
                std::thread::spawn(|| {
                    unsafe { _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) }; // WinRT radios
                    if let Some(on) = toggles::bluetooth_radio()
                        && toggles::toggle_set(toggles::Toggle::Bluetooth, !on).is_ok()
                    {
                        crate::popups::osd::post(crate::popups::osd::Note::Toggle(crate::popups::osd::Kind::Bluetooth, !on));
                    }
                });
            }
            // Windows' "Add a device" (what Settings' Bluetooth & devices > Add device opens).
            "add" => open("ms-settings-connectabledevices:devicediscovery"),
            // The notification center; a second click closes it (the press does: flyouts::press).
            _ if s == System::Notifications && self.own_panel => crate::popups::notify::request(),
            _ if s == System::Notifications => {
                if flyouts::pressed() != Some(Flyout::Notifications) {
                    open(s.flyout());
                }
            }
            k @ ("mute" | "micmute") => {
                let target = if k == "mute" { volume::Target::Output } else { volume::Target::Mic };
                std::thread::spawn(move || {
                    if let Some(st) = volume::sound_state(false) {
                        let now = if target == volume::Target::Mic { st.mic_muted.unwrap_or(false) } else { st.muted };
                        volume::sound_set(target, None, None, Some(!now));
                    }
                });
            }
            // A second click: the press closed Windows' panel, don't open it again.
            _ if qs_closed => {}
            _ => open(s.flyout()),
        }
    }

    /// Some: one of Explorer's icons, whose menu is ZLagDock's (app.rs shows it).
    pub(super) fn right_click(&mut self, id: &str, ctx: &TrayCtx) -> Option<System> {
        if let Some(s) = System::of(id) {
            return Some(s);
        }
        if let Some(key) = self.items.iter().find(|i| i.id == id).map(|i| i.key.clone()) {
            send(key, core::Click::Right, self.rect_of(id, ctx));
            self.menu = Some(Instant::now());
        }
        None
    }

    /// Only apps' icons: Windows' own do nothing with it.
    fn middle_click(&mut self, id: &str, ctx: &TrayCtx) {
        if let Some(key) = self.items.iter().find(|i| i.id == id && System::of(id).is_none()).map(|i| i.key.clone()) {
            send(key, core::Click::Middle, self.rect_of(id, ctx));
        }
    }

    /// Clicking the dock or the panel while an app's menu is up closes the menu (the dock never
    /// takes focus, so the menu would never notice).
    pub(super) fn dismiss_menu(&mut self) {
        if self.menu.take().is_some() {
            std::thread::spawn(core::dismiss_menu);
        }
    }

    /// Windows 10 volume press (the clicks that open a panel or Windows' flyout):
    /// close the stock flyout if it is up, else show it over `anchor`. False: nothing
    /// was shown (not Windows 10, another click, or no window within ~500 ms).
    pub(super) fn win10_volume(&mut self, click: &str, anchor: Option<RECT>) -> bool {
        if !zlagdock_core::shell::is_win10() || !matches!(click, "panel" | "flyout" | "outputs") {
            return false;
        }
        if stock_volume_close_if_open() {
            return true;
        }
        anchor.is_some_and(try_stock_volume)
    }

    /* ---------------- the panel ---------------- */
}

/* ---------------- Windows 10 stock volume flyout (sndvol) ---------------- */

/// The stock flyout window we opened (as `usize`, for `Send`), while it is up.
static STOCK_VOLUME: Mutex<Option<usize>> = Mutex::new(None);

fn stock_hwnd() -> Option<HWND> {
    let mut g = STOCK_VOLUME.lock().unwrap_or_else(|e| e.into_inner());
    let v = (*g)?;
    let h = HWND(v as *mut std::ffi::c_void);
    if unsafe { IsWindow(Some(h)) }.as_bool() && unsafe { IsWindowVisible(h) }.as_bool() {
        Some(h)
    } else {
        *g = None;
        None
    }
}

/// A press while the stock flyout is up: close it (WM_CLOSE, as its own Esc would).
/// Esc, click-away and idle are the flyout's own doing, and the next press finds the
/// tracked handle gone and starts over: no timer, no polling here.
fn stock_volume_close_if_open() -> bool {
    if let Some(h) = stock_hwnd() {
        unsafe { _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0)); }
        if let Ok(mut g) = STOCK_VOLUME.lock() {
            *g = None;
        }
        true
    } else {
        false
    }
}

/// `sndvol.exe -f 49825268` shows Windows 10's real volume flyout (SndVolSSO's window)
/// directly: no cursor move, no taskbar. Wait up to ~500 ms for its window (25 ms
/// steps, only right after the spawn), topmost it centered above the speaker icon.
fn try_stock_volume(anchor: RECT) -> bool {
    let exe = std::path::PathBuf::from(std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into()))
        .join(r"System32\sndvol.exe");
    if std::process::Command::new(&exe).arg("-f").arg("49825268").spawn().is_err() {
        return false;
    }
    for _ in 0..20 {
        if let Some(h) = volume_flyout_window() {
            anchor_volume_flyout(h, anchor);
            if let Ok(mut g) = STOCK_VOLUME.lock() {
                *g = Some(h.0 as usize);
            }
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    false
}

/// The flyout's window: a visible top-level window of class `VolumeControl`, or any
/// visible window of sndvol.exe / SndVolSSO.exe but the #-32770 volume mixer dialog.
fn volume_flyout_window() -> Option<HWND> {
    struct Q(Option<HWND>);
    unsafe extern "system" fn each(h: HWND, l: LPARAM) -> BOOL {
        let q = unsafe { &mut *(l.0 as *mut Q) };
        if q.0.is_some() || !unsafe { IsWindowVisible(h) }.as_bool() {
            return true.into();
        }
        let mut buf = [0u16; 64];
        let n = unsafe { GetClassNameW(h, &mut buf) };
        let class = if n > 0 { String::from_utf16_lossy(&buf[..n as usize]) } else { String::new() };
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
        let exe = exe_name(pid).unwrap_or_default();
        let flyout = class.eq_ignore_ascii_case("VolumeControl")
            || (class != "#32770" && (exe.eq_ignore_ascii_case("sndvol.exe") || exe.eq_ignore_ascii_case("sndvolsso.exe")));
        if flyout {
            q.0 = Some(h);
            return false.into();
        }
        true.into()
    }
    let mut q = Q(None);
    unsafe { _ = EnumWindows(Some(each), LPARAM(&raw mut q as isize)); }
    q.0
}

fn exe_name(pid: u32) -> Option<String> {
    let p = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    let mut buf = [0u16; 260];
    let mut n = buf.len() as u32;
    let ok = unsafe { QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, windows::core::PWSTR(buf.as_mut_ptr()), &mut n) }.is_ok();
    unsafe { _ = CloseHandle(p); }
    if !ok {
        return None;
    }
    let s = String::from_utf16_lossy(&buf[..n as usize]);
    s.rsplit('\\').next().map(str::to_string)
}

/// Centered above the speaker icon (below it for a top bar), inside the icon's
/// monitor work area, topmost, without activating it.
fn anchor_volume_flyout(h: HWND, a: RECT) {
    let mut r = RECT::default();
    if unsafe { GetWindowRect(h, &mut r) }.is_err() {
        return;
    }
    let (w, ht) = (r.right - r.left, r.bottom - r.top);
    if w <= 0 || ht <= 0 {
        return;
    }
    let mut work = a;
    let mon = unsafe { MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST) };
    let mut mi = MONITORINFOEXW {
        monitorInfo: MONITORINFO { cbSize: std::mem::size_of::<MONITORINFOEXW>() as u32, ..Default::default() },
        ..Default::default()
    };
    let _ = unsafe { GetMonitorInfoW(mon, &raw mut mi as *mut MONITORINFO) };
    if mi.monitorInfo.rcWork.right > mi.monitorInfo.rcWork.left {
        work = mi.monitorInfo.rcWork;
    }
    let x = ((a.left + a.right) / 2 - w / 2).clamp(work.left, (work.right - w).max(work.left));
    let mut y = a.top - ht - 8;
    if y < work.top {
        y = a.bottom + 8;
    }
    let y = y.clamp(work.top, (work.bottom - ht).max(work.top));
    unsafe { _ = SetWindowPos(h, Some(HWND_TOPMOST), x, y, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE); }
}
