//! The tray's input: hovering, clicking and dragging icons, on the bar and in the panel.
use super::*;

impl Tray {
    pub(super) fn slot_at(&self, x: f32) -> Option<&Slot> {
        let g = self.look.slot_gap / 2.0;
        self.row.iter().find(|s| x >= s.x - g && x < s.x + s.a + g)
    }

    /* ---------------- input ---------------- */

    /// The pointer on a dock's tray row (see `Action::Tray`). Some: a right click on one of
    /// Explorer's icons, app.rs shows Z LAG Dock's menu for it.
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
                    let id = m.filter(|&m| m < np).and_then(|m| self.pinned.get(m)).and_then(|&i| self.items.get(i)).map(|it| it.id.clone());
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
                    let id = self.pinned.get(m).and_then(|&i| self.items.get(i)).map(|it| it.id.clone()).unwrap_or_default();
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
                    let Some(it) = self.items.get(i) else { return None };
                    let id = it.id.clone();
                    return self.right_click(&id, &d.tray_ctx());
                }
            }
            TrayWhat::Up(Button::Middle) => {
                if let Some(&i) = m.and_then(|m| self.pinned.get(m)) {
                    if let Some(it) = self.items.get(i) {
                        let id = it.id.clone();
                        self.middle_click(&id, &d.tray_ctx());
                    }
                }
            }
            TrayWhat::Wheel(d) => {
                if let Some(&i) = m.and_then(|m| self.pinned.get(m)) {
                    if let Some(it) = self.items.get(i) {
                        let id = it.id.clone();
                        self.wheel(&id, d);
                    }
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
            // Windows 7's "Customize...": Z LAG Dock's own tray settings.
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
        // Where a drop pins again: the dock's whole length, a little inward of the bar (the tray
        // bubble alone was too small a target to drag an icon back onto).
        let (b, m) = (&pr.ctx.bar, &pr.ctx.mon);
        let zone = match pr.ctx.edge {
            Position::Bottom => RECT { left: m.left, right: m.right, top: b.top - 2 * (b.bottom - b.top), bottom: m.bottom },
            Position::Top => RECT { left: m.left, right: m.right, top: m.top, bottom: b.bottom + 2 * (b.bottom - b.top) },
            Position::Left => RECT { top: m.top, bottom: m.bottom, left: m.left, right: b.right + 2 * (b.right - b.left) },
            Position::Right => RECT { top: m.top, bottom: m.bottom, left: b.left - 2 * (b.right - b.left), right: m.right },
        };
        let in_panel = self.panel.as_ref().filter(|pn| inside(&pn.rect, p));
        // Dragged out of the hidden-icons panel: the panel stands over most of the dock zone, so
        // landing back on the bar itself (a little past it) is the way in; the rest of the panel
        // stays its own reorder, as before.
        let bar_in = match pr.ctx.edge {
            Position::Bottom => RECT { top: b.top - 10, ..*b },
            Position::Top => RECT { bottom: b.bottom + 10, ..*b },
            Position::Left => RECT { right: b.right + 10, ..*b },
            Position::Right => RECT { left: b.left - 10, ..*b },
        };
        let back_in = pr.src == Src::Panel && (inside(&bar_in, p) || in_panel.is_none());
        // Dropping onto the hidden-icons panel hides the icon instead of pinning it, even though the
        // panel sits inside the dock zone.
        let into_panel = in_panel.is_some() && pr.src == Src::Bar;
        if inside(&zone, p) && !into_panel && (pr.src != Src::Panel || back_in) {
            // Before the first shown icon whose middle is right of the pointer, the dragged one aside
            // (by id: the pins also hold icons not shown now, so a count of shown ones is no index).
            let next = self
                .row
                .iter()
                .filter_map(|s| self.pinned.get(s.m).and_then(|&i| self.items.get(i)).map(|it| (s, &it.id)))
                .find(|(s, x)| **x != id && s.x + s.a / 2.0 >= pr.ctx.along(p))
                .and_then(|(_, x)| rest.iter().position(|r| r == x));
            rest.insert(next.unwrap_or(rest.len()), id);
            self.pins = rest;
        } else {
            self.pins = rest;
            // An icon that pins itself on the bar by default stays in the hidden icons once taken
            // off (`pin_status` skips those in `order`).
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
            if self.opens_on_click(s.name()) {
                if !from_panel {
                    // Its panel, over it (app.rs, `take_click_panel`); the next click closes it.
                    self.forget_tip();
                    self.click_panel = self.rect_of(id, ctx).map(|r| (s.name(), r));
                    return;
                }
                // From the hidden icons, which close: its own click, or what it does by default.
                let c = self.sys.get(s.name()).cloned().unwrap_or_default();
                let eff = match self.sys.get(s.name()) {
                    Some(_) => zlagdock_core::settings::resolve_click(s.name(), &c.click),
                    None => zlagdock_core::settings::resolve_click(s.name(), "auto"),
                };
                // Its panel is this one: don't reopen Windows' over it when ours is the way.
                if &*eff != "panel" {
                    self.run_click(s, &eff, &c.command);
                } else {
                    // Our own panel, where the icon was (app.rs, after `panel_msg`).
                    self.click_panel = self.rect_of(id, ctx).map(|r| (s.name(), r));
                }
                return self.close();
            }
            self.system_click(s);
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
    pub(super) fn system_click(&mut self, s: System) {
        if s == System::Mic {
            return set_mic_muted(!self.mic_muted);
        }
        let c = self.sys.get(s.name()).cloned().unwrap_or_default();
        let eff = match self.sys.get(s.name()) {
            Some(_) => zlagdock_core::settings::resolve_click(s.name(), &c.click),
            None => zlagdock_core::settings::resolve_click(s.name(), "auto"),
        };
        self.run_click(s, &eff, &c.command);
    }

    /// Click `click` (a `SysIcon::click`) on Windows' icon `s`; `command` for "custom".
    pub(super) fn run_click(&mut self, s: System, click: &str, command: &str) {
        // "auto": what works on this Windows (core resolves it): Quick Settings where its links
        // are registered (24H2+), this icon's own panel below that, where they only error out.
        if click == "auto" {
            return self.run_click(s, &zlagdock_core::settings::resolve_click(s.name(), click), command);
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
            "outputs" if !qs_closed => flyouts::quick_settings("volume"),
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
            "networks" if !qs_closed => flyouts::networks(),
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
                    flyouts::notify_center();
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
            _ => match s {
                System::Volume => flyouts::quick_settings("volume"),
                System::Bluetooth => flyouts::quick_settings("bluetooth"),
                System::Network => flyouts::networks(),
                System::Mic => flyouts::quick_settings("volume"),
                _ => flyouts::quick_settings(""),
            },
        }
    }

    /// Some: one of Explorer's icons, whose menu is Z LAG Dock's (app.rs shows it).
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

    /* ---------------- the panel ---------------- */
}
