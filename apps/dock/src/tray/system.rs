//! The system icons Z LAG Dock draws itself (network, volume, battery, Bluetooth, microphone, keep
//! awake, keyboard, the bell): their state, pictures and tooltips.
use super::*;

impl Tray {
    /// Network and battery (Explorer's, when it registers them, are left out: `on_changed`), the volume when it
    /// doesn't either (it does on some PCs only, or its picture can't be read), and Bluetooth and the
    /// bell, which Windows 11 draws inside its own taskbar; redrawn when their state changes.
    pub(super) fn made(&mut self, raw: &[core::RawItem]) -> Vec<core::RawItem> {
        let has = |id: &str| raw.iter().any(|r| r.id.eq_ignore_ascii_case(id));
        let mut out = Vec::new();
        if has(VOLUME) {
            self.vol_icon = None;
        } else {
            let key = (sysicons::volume_waves(self.vol), self.vol_muted);
            if self.vol_icon.as_ref().is_none_or(|(o, _)| *o != key) {
                self.vol_icon = Some((key, sysicons::volume_icon(key.0, key.1)));
            }
            if let Some((_, icon)) = &self.vol_icon {
                out.push(core::RawItem { key: VOLUME.into(), id: VOLUME.into(), tip: volume_tip(self.vol, self.vol_muted, self.es), icon: icon.clone() });
            }
        }
        // The network: always Z LAG Dock's (Explorer's is left out, `on_changed`).
        {
            // The kind now (cheap); the details from the last worker reading, if it's of that kind.
            let n = sysicons::net();
            let d = NET_NOW.lock().unwrap_or_else(|e| e.into_inner()).clone().filter(|d| d.kind == n);
            self.read_net(if d.is_none() { NET_RETRY } else { NET_EVERY });
            let key = (n, d.as_ref().and_then(|d| d.bars));
            if self.net.as_ref().is_none_or(|(o, _)| *o != key) {
                self.net = Some((key, sysicons::net_icon(key.0, key.1)));
            }
            if let Some((_, icon)) = &self.net {
                out.push(core::RawItem { key: NETWORK.into(), id: NETWORK.into(), tip: net_tip(n, d.as_ref(), self.es), icon: icon.clone() });
            }
        }
        if !has(POWER) {
            let (inside, tint) = (self.bat_look.text == IconText::Inside, self.bat_look.tint);
            let old = self.bat.take();
            self.bat = sysicons::battery().map(|b| {
                // What the picture depends on (charging or full: the same bolt; the tooltip says which).
                let key = (b.pct, b.plugged, b.saver, inside, tint);
                match old {
                    Some((o, i, _)) if o == key => (o, i, b),
                    _ => (key, sysicons::battery_icon(b.pct, b.plugged, b.saver, inside, tint), b),
                }
            });
            if let Some((_, icon, b)) = &self.bat {
                out.push(core::RawItem { key: POWER.into(), id: POWER.into(), tip: battery_tip(b, self.es), icon: icon.clone() });
            }
        }
        // Bluetooth, while the PC has a radio (`bt_changed`: none before the first reading).
        let bt = *BT_NOW.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(b) = bt
            && let Some(on) = b.radio
        {
            use sysicons::Bt;
            let st = match (on, b.connected) {
                (false, _) => Bt::Off,
                (true, 0) => Bt::On,
                _ => Bt::Connected,
            };
            if self.bt.as_ref().is_none_or(|(o, _)| *o != st) {
                self.bt = Some((st, sysicons::bluetooth_icon(st)));
            }
            if let Some((_, icon)) = &self.bt {
                let tip = format!("Bluetooth: {}", crate::widgets::bluetooth::status(on, b.connected, self.es));
                out.push(core::RawItem { key: BLUETOOTH.into(), id: BLUETOOTH.into(), tip, icon: icon.clone() });
            }
        }
        // The bell: always (unless set otherwise), or while something waits or Do not disturb is on, or
        // only with Do not disturb.
        let n = NOTE_NOW.lock().unwrap_or_else(|e| e.into_inner()).unwrap_or_default();
        let waiting = n.count.is_some_and(|c| c > 0);
        if n.dnd || (!self.bell_look.dnd_only && (self.bell_look.always || waiting)) {
            use sysicons::Bell;
            let st = if n.dnd {
                Bell::Dnd
            } else if waiting && !self.bell_look.count {
                Bell::Full
            } else {
                // Nothing waits, or their number shows in a badge over the outline.
                Bell::Empty
            };
            if self.bell.as_ref().is_none_or(|(o, _)| *o != st) {
                self.bell = Some((st, sysicons::bell_icon(st)));
            }
            if let Some((_, icon)) = &self.bell {
                out.push(core::RawItem { key: NOTIFY.into(), id: NOTIFY.into(), tip: bell_tip(n, self.es), icon: icon.clone() });
            }
        }
        // The input language, while the PC has several layouts (as Windows' indicator): the user's
        // text for the layout, or its code with the keyboard under it when a language has several.
        match keyboard::now() {
            Some(l) => {
                let (top, bottom) = self.kbd_text(&l);
                let key = format!("{top}\n{bottom}");
                if self.kbd.as_ref().is_none_or(|(k, _)| *k != key) {
                    self.kbd = Some((key, sysicons::text_icon(&top, &bottom)));
                }
                if let Some((_, icon)) = &self.kbd {
                    let next = !self.opens_on_click("keyboard") && self.sys.get("keyboard").is_none_or(|c| c.click == "flyout");
                    out.push(core::RawItem { key: KEYBOARD.into(), id: KEYBOARD.into(), tip: kbd::tip(&l, next, self.es), icon: icon.clone() });
                }
            }
            None => self.kbd = None,
        }
        // Z LAG Dock's status icons, while their state is on or always, as set (the same pixels each
        // time: nothing redraws).
        let status = |id: &str, icon: &core::Rgba, tip: &str| core::RawItem { key: id.into(), id: id.into(), tip: tip.into(), icon: icon.clone() };
        if self.always("mic") || ((self.mic_muted || !self.mic_apps.is_empty()) && !self.by_privacy) {
            let icon = if self.mic_muted { &*MIC_ICON } else { &*MIC_ON_ICON };
            out.push(status(MIC, icon, &mic_tip(self.mic_muted, &self.mic_apps, self.es)));
        }
        let awake = crate::awake::on();
        if awake || self.always("awake") {
            // Until when, if it ends by itself; what a click does, if it turns it on or off.
            let click = !self.opens_on_click("awake") && self.sys.get("awake").is_none_or(|c| c.click == "flyout");
            out.push(status(AWAKE, if awake { &*AWAKE_ICON } else { &*AWAKE_OFF_ICON }, &crate::awake::tip(click, self.es)));
        }
        out
    }

    /// `Event::Sound`: whether the microphone in use is muted now and who uses it (its status
    /// icon), and the volume (beside its icon, if asked).
    pub fn sound_changed(&mut self, n: &volume::Sound) {
        let muted = n.mic_muted == Some(true);
        let vol = Some((n.volume * 100.0).round().clamp(0.0, 100.0) as u8);
        let label = self.vol_look.text != IconText::None && (vol != self.vol || n.muted != self.vol_muted);
        // The volume icon made here: its waves, its mute and its tooltip follow.
        let own = vol != self.vol || n.muted != self.vol_muted;
        self.vol = vol;
        self.vol_muted = n.muted;
        if muted != self.mic_muted || n.mic_apps != self.mic_apps || label || own {
            self.mic_muted = muted;
            self.mic_apps = n.mic_apps.clone();
            self.on_changed();
        }
    }

    /// What icon `s`'s menu turns on or off, as it is now: the microphone muted, keep awake on, Do
    /// not disturb on.
    pub fn state_on(&self, s: System) -> bool {
        match s {
            System::Mic => self.mic_muted,
            System::Awake => crate::awake::on(),
            System::Notifications => notifications::dnd().unwrap_or(false),
            _ => false,
        }
    }

    /// Keep awake was turned on or off (app.rs, after the bar's menu): its icon comes or goes.
    /// (`frame` also sees any change through `awake::version`.)
    pub fn awake_changed(&mut self) {
        self.awake_gen = crate::awake::version();
        self.on_changed();
    }

    /// Read the network's details again (name, signal, Internet: they block, so on a worker) when
    /// the last reading is `max_age` old; `frame` redraws when they come (`NET_NEW`).
    pub(super) fn read_net(&mut self, max_age: Duration) {
        if self.net_read.is_some_and(|t| t.elapsed() < max_age) || NET_BUSY.swap(true, Ordering::AcqRel) {
            return;
        }
        self.net_read = Some(Instant::now());
        std::thread::spawn(|| {
            unsafe { _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) }; // WinRT
            let d = network::now();
            *NET_NOW.lock().unwrap_or_else(|e| e.into_inner()) = Some(d);
            NET_BUSY.store(false, Ordering::Release);
            NET_NEW.store(true, Ordering::Release);
            _ = slint::invoke_from_event_loop(|| {}); // wake the loop
        });
    }

    /// The language indicator's text for layout `l` (its options' `labels`, keyboard.rs `label`).
    pub(super) fn kbd_text(&self, l: &keyboard::Layout) -> (String, String) {
        let labels = self.sys.get("keyboard").map(|c| kbd::labels(&c.opts)).unwrap_or_default();
        kbd::label(l, &labels)
    }
}

pub(super) const VOLUME: &str = "7820AE73-23E3-4229-82C1-E41CB67D5B9C";
pub(super) const NETWORK: &str = "7820AE74-23E3-4229-82C1-E41CB67D5B9C";
pub(super) const POWER: &str = "7820AE75-23E3-4229-82C1-E41CB67D5B9C";
/// "Safely remove hardware".
pub(super) const HARDWARE: &str = "7820AE78-23E3-4229-82C1-E41CB67D5B9C";
/// Explorer's Bluetooth icon, registered when Windows' "Show the Bluetooth icon in the
/// notification area" is on; dropped (`on_changed`): Z LAG Dock's own `BLUETOOTH` replaces it.
pub(super) const WIN_BLUETOOTH: &str = "6DA68F06-00F1-4E6E-8158-7F1FFD4F9DB9";
/// Z LAG Dock's status icons (made here, not GUIDs: no app can register these ids).
pub(super) const MIC: &str = "ZLagDock.mic";
pub(super) const AWAKE: &str = "ZLagDock.awake";
/// Z LAG Dock's drawings of Windows 11's Bluetooth icon and notifications bell (same: not GUIDs).
pub(super) const BLUETOOTH: &str = "ZLagDock.bluetooth";
pub(super) const NOTIFY: &str = "ZLagDock.notifications";
/// The input language indicator (Windows 11's, left of its other icons).
pub(super) const KEYBOARD: &str = "ZLagDock.keyboard";
pub(super) static MIC_ICON: LazyLock<core::Rgba> = LazyLock::new(sysicons::mic_muted_icon);
pub(super) static MIC_ON_ICON: LazyLock<core::Rgba> = LazyLock::new(|| sysicons::mic_icon(false));
pub(super) static AWAKE_ICON: LazyLock<core::Rgba> = LazyLock::new(|| sysicons::awake_icon(true));
pub(super) static AWAKE_OFF_ICON: LazyLock<core::Rgba> = LazyLock::new(|| sysicons::awake_icon(false));

/// Bluetooth's state and the notifications, from core's watcher threads (`bt_changed`,
/// `note_changed`): the last one, and a newer one waiting for `frame`.
pub(super) static BT_NOW: Mutex<Option<bluetooth::BtNow>> = Mutex::new(None);
pub(super) static BT_NEW: AtomicBool = AtomicBool::new(false);
pub(super) static NOTE_NOW: Mutex<Option<notifications::NotifyNow>> = Mutex::new(None);
pub(super) static NOTE_NEW: AtomicBool = AtomicBool::new(false);

pub(super) fn bt_changed(n: bluetooth::BtNow) {
    *BT_NOW.lock().unwrap_or_else(|e| e.into_inner()) = Some(n);
    BT_NEW.store(true, Ordering::Release);
    _ = slint::invoke_from_event_loop(|| {}); // wake the loop
}

pub(super) fn note_changed(n: notifications::NotifyNow) {
    *NOTE_NOW.lock().unwrap_or_else(|e| e.into_inner()) = Some(n);
    NOTE_NEW.store(true, Ordering::Release);
    _ = slint::invoke_from_event_loop(|| {}); // wake the loop
}

/// The bell's tooltip: "3 notificaciones", "No hay notificaciones", "No molestar activado · 2
/// notificaciones"; "Centro de notificaciones" when Windows doesn't let Z LAG Dock count them.
pub(super) fn bell_tip(n: notifications::NotifyNow, es: bool) -> String {
    let t = crate::lang::tr(es);
    let count = match n.count {
        None => t("Notification center", "Centro de notificaciones").to_string(),
        Some(0) => t("No notifications", "No hay notificaciones").to_string(),
        Some(1) => t("1 notification", "1 notificación").to_string(),
        Some(c) => t("{n} notifications", "{n} notificaciones").replace("{n}", &c.to_string()),
    };
    let dnd = t("Do not disturb is on", "No molestar activado");
    match (n.dnd, n.count) {
        (true, Some(c)) if c > 0 => format!("{dnd} · {count}"),
        (true, _) => dnd.to_string(),
        (false, _) => count,
    }
}

/// The name Windows' icons and Z LAG Dock's status icons go by in the settings (`traySystem`).
pub(super) fn sys_name(id: &str) -> Option<&'static str> {
    SYS_IDS.into_iter().find(|(g, _)| id.eq_ignore_ascii_case(g)).map(|(_, n)| n)
}

/// Windows' icons and Z LAG Dock's status icons: (id, `traySystem` name).
pub(super) const SYS_IDS: [(&str, &str); 9] =
    [(VOLUME, "volume"), (NETWORK, "network"), (POWER, "power"), (HARDWARE, "hardware"), (MIC, "mic"), (AWAKE, "awake"), (BLUETOOTH, "bluetooth"), (NOTIFY, "notifications"), (KEYBOARD, "keyboard")];

/// The microphone icon's tooltip: who uses it, whether it's muted, what a click does.
pub(super) fn mic_tip(muted: bool, apps: &[String], es: bool) -> String {
    let t = crate::lang::tr(es);
    let text = match (muted, apps.is_empty()) {
        (true, true) => t("Microphone muted · click to unmute", "Micrófono silenciado · clic para activarlo"),
        (true, false) => t("Microphone muted ({who}) · click to unmute", "Micrófono silenciado ({who}) · clic para activarlo"),
        (false, true) => t("Microphone on · click to mute", "Micrófono activado · clic para silenciarlo"),
        (false, false) => t("{who} is using your microphone · click to mute", "{who} está usando el micrófono · clic para silenciarlo"),
    };
    text.replace("{who}", &apps.join(", "))
}

/// Mute or unmute the microphone in use (a call's, else the default), off the UI thread (COM);
/// `Event::Sound` then tells the tray.
pub(super) fn set_mic_muted(on: bool) {
    std::thread::spawn(move || volume::sound_set(volume::Target::Mic, None, None, Some(on)));
}

/// Setting `trayHover` as the .slint files take it.
pub fn shape(s: &str) -> i32 {
    match s {
        "square" => 1,
        "circle" => 2,
        "none" => 3,
        _ => 0,
    }
}

/// Explorer's own icons (their GUIDs are the same on every Windows). Windows 11's taskbar handles
/// their clicks itself (a right click forwarded to Explorer's icon does nothing), so Z LAG Dock does
/// what Windows 11 does: its flyouts by URI (no synthesized keystrokes) and its menus.
/// Plus Z LAG Dock's status icons, made here and shown while their state is on, as Windows shows its
/// own, or always (the microphone in use or muted: a click mutes / unmutes it; keep awake: a click
/// turns it on or off, and it has a panel); their menu is Z LAG Dock's too.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum System {
    Volume,
    Network,
    Power,
    Mic,
    Awake,
    /// Z LAG Dock's drawing of Windows 11's Bluetooth state (in its Quick Settings).
    Bluetooth,
    /// Z LAG Dock's drawing of Windows 11's notifications bell (after its clock).
    Notifications,
    /// Z LAG Dock's drawing of Windows 11's input language indicator ("ESP"): its click is set like the
    /// others' ("flyout", the default, moves to the next layout); its panel lists the layouts.
    Keyboard,
}

impl System {
    pub(super) const ALL: [System; 8] = [System::Volume, System::Network, System::Power, System::Mic, System::Awake, System::Bluetooth, System::Notifications, System::Keyboard];

    pub(super) fn of(id: &str) -> Option<System> {
        const IDS: [(&str, System); 8] = [
            (VOLUME, System::Volume),
            (NETWORK, System::Network),
            (POWER, System::Power),
            (MIC, System::Mic),
            (AWAKE, System::Awake),
            (BLUETOOTH, System::Bluetooth),
            (NOTIFY, System::Notifications),
            (KEYBOARD, System::Keyboard),
        ];
        IDS.iter().find(|(g, _)| id.eq_ignore_ascii_case(g)).map(|&(_, s)| s)
    }

    /// One of Z LAG Dock's status icons.
    pub(super) fn status(self) -> bool {
        matches!(self, System::Mic | System::Awake)
    }

    /// Goes on the bar by itself the first time it shows (`pin_status`): Some(false) at the start
    /// of the pins, Some(true) at the end (the bell, as Windows 11 places it). Windows' everyday
    /// icons (sound, network, battery, Bluetooth) stay outside the hidden-icons panel by default,
    /// as they do on Windows' own taskbar; dragged into the panel they stay there (`drop_icon`).
    pub(super) fn auto_pin(self) -> Option<bool> {
        match self {
            System::Volume | System::Network | System::Power | System::Bluetooth => Some(false),
            s if s.status() => Some(false),
            System::Notifications => Some(true),
            // Windows 11 puts it first, before the network and volume.
            System::Keyboard => Some(false),
            _ => None,
        }
    }

    /// Left click. `ms-controlcenter:<page>` (ShellHost.exe) opens Quick Settings on that page,
    /// as Windows 11's own icons do. The bell: the notification center (Win + N). Only the first
    /// form: where it has no handler (Windows 11 23H2), `flyouts::quick_settings`'s quieter
    /// tries (`ms-actioncenter:controlcenter/<page>`, Win+A) are what clicks use.
    pub fn flyout(self) -> &'static str {
        match self {
            System::Bluetooth => "ms-controlcenter:bluetooth",
            System::Volume => "ms-controlcenter:volume",
            System::Notifications => "ms-actioncenter:",
            _ => "ms-controlcenter:",
        }
    }

    /// By its name in the settings.
    pub fn named(n: &str) -> Option<System> {
        System::ALL.into_iter().find(|s| s.name() == n)
    }

    /// The name in the settings (`traySystem`, Settings' Tray page).
    pub fn name(self) -> &'static str {
        match self {
            System::Volume => "volume",
            System::Network => "network",
            System::Power => "power",
            System::Mic => "mic",
            System::Awake => "awake",
            System::Bluetooth => "bluetooth",
            System::Notifications => "notifications",
            System::Keyboard => "keyboard",
        }
    }

    /// Its page in Windows' Settings.
    pub(super) fn settings(self) -> &'static str {
        match self {
            System::Volume | System::Mic => "ms-settings:sound",
            System::Network => "ms-settings:network",
            System::Power | System::Awake => "ms-settings:powersleep",
            System::Bluetooth => "ms-settings:bluetooth",
            System::Notifications => "ms-settings:notifications",
            System::Keyboard => "ms-settings:regionlanguage",
        }
    }
}

impl Tray {
    /// Icons never get the wheel (Explorer does it for the taskbar): over the volume one (in the
    /// tray or taken out), move the default output's volume by its step (its options' `wheel`,
    /// `wheelStep`). Off the UI thread (COM).
    pub(super) fn wheel(&self, id: &str, d: i32) {
        if let Some(s) = System::of(id) {
            self.wheel_sys(s, d);
        }
    }

    pub(super) fn wheel_sys(&self, s: System, d: i32) {
        let Some(step) = self.vol_look.wheel.filter(|_| d != 0 && s == System::Volume) else { return };
        std::thread::spawn(move || {
            if let Some(v) = volume::sound_state(false) {
                volume::sound_set(volume::Target::Output, None, Some(v.volume + step * d.signum() as f32), None);
            }
        });
    }
}

/// How often the network icon's details are read again, and sooner when the connection changed
/// under the last reading (or there is none yet).
pub(super) const NET_EVERY: Duration = Duration::from_secs(10);
pub(super) const NET_RETRY: Duration = Duration::from_secs(2);
/// The network's details, read on a worker (`Tray::read_net`): the last reading, a newer one
/// waiting for `frame`, a read under way.
pub(super) static NET_NOW: Mutex<Option<network::NetNow>> = Mutex::new(None);
pub(super) static NET_NEW: AtomicBool = AtomicBool::new(false);
pub(super) static NET_BUSY: AtomicBool = AtomicBool::new(false);

/// The network icon's tooltip: "Home-WiFi\nWi-Fi, excellent signal", "Ethernet\nConnected by
/// cable", with "No Internet access" under either when it's so; "Not connected". `d`: the last
/// details, used when they're of the connection the PC has now (else the kind alone).
pub(super) fn net_tip(kind: sysicons::Net, d: Option<&network::NetNow>, es: bool) -> String {
    use crate::widgets::network::signal;
    use sysicons::Net;
    let t = crate::lang::tr(es);
    let d = d.filter(|d| d.kind == kind);
    let line = match (kind, d.and_then(|d| d.bars)) {
        (Net::Off, _) => return t("Not connected", "Sin conexión").into(),
        // The signal's word: "excellent", "excelente" (its English one translated here).
        (Net::Wifi, Some(b)) => t("Wi-Fi, {signal} signal", "Wi-Fi, señal {signal}").replace("{signal}", if es { signal(b, true) } else { crate::lang::en(signal(b, false)) }),
        (Net::Wifi, None) => t("Connected over Wi-Fi", "Conectado por Wi-Fi").to_string(),
        (Net::Wired, _) => t("Connected by cable", "Conectado por cable").to_string(),
    };
    let mut s = match d.map(|d| d.name.as_str()).filter(|n| !n.is_empty()) {
        Some(name) => format!("{name}\n{line}"),
        None => line,
    };
    if d.and_then(|d| d.internet) == Some(false) {
        s.push('\n');
        s.push_str(t("No Internet access", "Sin acceso a Internet"));
    }
    s
}

/// The battery icon's tooltip: "Battery: 87% (charging)", "..., 3 h 20 min left", and energy
/// saver when it's on (it turns the icon amber). Same words as the battery panel's status line.
/// The volume icon's tooltip (when Z LAG Dock makes it): "Volumen: 45%", "Volumen: silenciado".
pub(super) fn volume_tip(pct: Option<u8>, muted: bool, es: bool) -> String {
    let t = crate::lang::tr(es);
    match (pct, muted) {
        (_, true) => t("Volume: muted", "Volumen: silenciado").into(),
        (Some(p), false) => t("Volume: {n}%", "Volumen: {n}%").replace("{n}", &p.to_string()),
        (None, false) => t("Volume", "Volumen").into(),
    }
}

pub(super) fn battery_tip(b: &sysicons::BatteryNow, es: bool) -> String {
    let t = crate::lang::tr(es);
    let state = match (b.charging, b.plugged, b.left) {
        (true, ..) => t(" (charging)", " (cargando)").to_string(),
        (false, true, _) if b.pct >= 99 => t(" (fully charged)", " (cargada)").to_string(),
        (false, true, _) => t(" (plugged in, not charging)", " (enchufada, sin cargar)").to_string(),
        (false, false, Some(s)) => t(", {t} left", ", quedan {t}").replace("{t}", &hours(s)),
        _ => String::new(),
    };
    let saver = if b.saver { t(" · energy saver", " · ahorro de energía") } else { "" };
    format!("{}: {}%{state}{saver}", t("Battery", "Batería"), b.pct)
}

/// "3 h 20 min", "45 min".
pub(super) fn hours(s: u32) -> String {
    let (h, m) = (s / 3600, s % 3600 / 60);
    if h > 0 { format!("{h} h {m} min") } else { format!("{m} min") }
}
