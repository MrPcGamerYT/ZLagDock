//! The bluetooth type (options/bluetooth.json): not a widget of its own but the tray's
//! Bluetooth icon (widgets/mod.rs `HOSTED`; its options are `traySystem.bluetooth.opts`). The icon
//! itself, in the tray or taken out onto the bar, is the tray's drawing (sysicons.rs
//! `bluetooth_icon`, its state from zlagdock_core::sources::bluetooth `watch`). This draws its hover
//! panel, with what the user picked: the state with an on / off switch, the connected devices (and
//! the paired ones, off by default) with their battery when Windows has it, and a link to Windows'
//! Bluetooth settings. Its view is ui/widgets/bluetooth.slint (`BluetoothPop`).
//! The devices are read on one worker thread per icon and answer through an `Inbox`: every `LIVE`
//! while the pointer is on the icon or its panel, never otherwise. The last reading stays between
//! openings, so the panel opens at its size and only then updates. Many devices go on in another
//! column after `devRows` (widgets/cols.rs `Grid`), the state and the link as wide as the panel.
use super::cols::{Room, foot, high, wide};
use super::schema::Schema;
use super::{Inbox, PopView, WIn, Widget, data};
use crate::lang::is_es;
use crate::ui::WData;
use zlagdock_core::settings::{Settings, WidgetInstance};
use zlagdock_core::shell::sysicons;
use zlagdock_core::sources::bluetooth::{self, BtDevice, BtKind};
use zlagdock_core::sources::toggles::{self, Toggle};
use std::sync::LazyLock;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};

/// This type's options (Settings reads the same file).
static OPTS: LazyLock<Schema> = LazyLock::new(|| Schema::parse(include_str!("options/bluetooth.json")));

/// This type's options.json (Settings' Tray page fills an icon's options in with it).
pub(crate) fn schema() -> &'static Schema {
    &OPTS
}

/// Read again this often while the pointer is on the icon or its panel.
const LIVE: Duration = Duration::from_secs(3);

/// Windows' Bluetooth settings.
const SETTINGS: &str = "ms-settings:bluetooth";

/// Panel layout, logical px (the network panel's sizes; `POP_W` is a devices column's width).
const POP_W: f32 = 252.0;
/// What the open panel keeps (cols.rs `Room`): the devices' columns.
const K_DEVS: usize = 0;
const HEAD_H: f32 = 40.0;
const ROW_H: f32 = 28.0;
const GAP: f32 = 10.0;

pub fn new(_inst: &WidgetInstance) -> Option<Box<dyn Widget>> {
    let (tx, rx) = channel();
    let w = BtW::make(tx, false);
    let i = w.inbox.clone();
    std::thread::spawn(move || worker(rx, i));
    Some(Box::new(w))
}

/// Settings' preview (widgets/mod.rs `Sample`): the panel on invented devices (a mouse and
/// headphones connected, a keyboard paired) and the icon as the tray draws it. No worker: nothing
/// reads the radio or the devices, or switches the radio (what it sends goes nowhere).
pub fn demo(_inst: &WidgetInstance) -> Box<dyn Widget> {
    Box::new(BtW { got: true, radio: Some(true), ..BtW::make(channel().0, true) })
}

enum Cmd {
    /// Read the radio and the devices (the paired ones too, their battery).
    Fetch { paired: bool, battery: bool },
    /// Turn the radio on / off, then read.
    Radio(bool, bool, bool),
}

struct Reading {
    radio: Option<bool>,
    devices: Vec<BtDevice>,
}

/// Ends when the widget (the Sender) is dropped.
fn worker(rx: Receiver<Cmd>, inbox: Inbox<Reading>) {
    unsafe { _ = CoInitializeEx(None, COINIT_MULTITHREADED) }; // WinRT: radios, devices
    while let Ok(first) = rx.recv() {
        let mut want = (false, false);
        for c in std::iter::once(first).chain(rx.try_iter()) {
            want = match c {
                Cmd::Fetch { paired, battery } => (paired, battery),
                Cmd::Radio(on, paired, battery) => {
                    _ = toggles::toggle_set(Toggle::Bluetooth, on);
                    (paired, battery)
                }
            };
        }
        let radio = toggles::bluetooth_radio();
        let devices = if radio == Some(true) { bluetooth::devices(want.0, want.1) } else { Vec::new() };
        inbox.put(Reading { radio, devices });
    }
}

/// The panel's parts (options' `hover`).
#[derive(Clone, Copy, Default)]
struct Hover {
    status: bool,
    devices: bool,
    paired: bool,
    /// Devices to a column.
    rows: usize,
    battery: bool,
    link: bool,
}

fn parse(opts: &serde_json::Value) -> Hover {
    let h = OPTS.read(opts).obj("hover");
    Hover { status: h.flag("status"), devices: h.flag("devices"), paired: h.flag("paired"), rows: h.num("devRows") as usize, battery: h.flag("battery"), link: h.flag("link") }
}

struct BtW {
    o: Hover,
    es: bool,
    /// A reading came (else the panel shows placeholders of its final size).
    got: bool,
    /// The radio (None: this PC has none).
    radio: Option<bool>,
    devices: Vec<BtDevice>,
    tx: Sender<Cmd>,
    inbox: Inbox<Reading>,
    /// The pointer is on the icon (in the tray or taken out), or on the panel.
    hovered: bool,
    in_pop: bool,
    /// When to read again while hovered.
    next: Instant,
    /// Settings' preview ([`demo`]): its card the tray's icon.
    demo: bool,
    card: WData,
}

/// "activado · 2 dispositivos conectados", "desactivado" (lower case: the tray's tooltip puts
/// "Bluetooth: " before it; the panel capitalizes it).
pub fn status(on: bool, connected: u32, es: bool) -> String {
    // Through the translations (lang::tr): placeholders filled after the lookup.
    let t = crate::lang::tr(es);
    let state = if on { t("on", "activado") } else { t("off", "desactivado") };
    match (on, connected) {
        (false, _) | (true, 0) => state.to_string(),
        (true, 1) => t("{state} · 1 device connected", "{state} · 1 dispositivo conectado").replace("{state}", state),
        (true, n) => t("{state} · {n} devices connected", "{state} · {n} dispositivos conectados").replace("{state}", state).replace("{n}", &n.to_string()),
    }
}

/// The first letter upper case.
fn first_up(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or_else(String::new, |f| f.to_uppercase().chain(c).collect())
}

/// bluetooth.slint's `kind`.
fn kind_n(k: BtKind) -> f32 {
    match k {
        BtKind::Other => 0.0,
        BtKind::Audio => 1.0,
        BtKind::Keyboard => 2.0,
        BtKind::Mouse => 3.0,
        BtKind::Gamepad => 4.0,
        BtKind::Phone => 5.0,
        BtKind::Computer => 6.0,
    }
}

impl BtW {
    fn make(tx: Sender<Cmd>, demo: bool) -> BtW {
        BtW { o: Hover::default(), es: false, got: false, radio: None, devices: Vec::new(), tx, inbox: Inbox::new(), hovered: false, in_pop: false, next: Instant::now(), demo, card: data(0.0, &[], &[]) }
    }

    fn active(&self) -> bool {
        self.hovered || self.in_pop
    }

    fn want(&self) -> (bool, bool) {
        (self.o.paired, self.o.battery && (self.o.devices || self.o.paired))
    }

    fn fetch(&mut self) {
        let (paired, battery) = self.want();
        _ = self.tx.send(Cmd::Fetch { paired, battery });
        self.next = Instant::now() + LIVE;
    }

    /// The device rows (name, right-hand text, kind, state: 1 connected, 0 paired, -1 a note).
    fn rows(&self) -> Vec<(String, String, f32, f32)> {
        let (h, es) = (&self.o, self.es);
        if !(h.devices || h.paired) || self.radio == Some(false) {
            return Vec::new();
        }
        if !self.got {
            return vec![("…".into(), String::new(), 0.0, -1.0)];
        }
        let mut v: Vec<(String, String, f32, f32)> = self
            .devices
            .iter()
            .filter(|d| if d.connected { h.devices } else { h.paired })
            .map(|d| {
                let right = match (d.connected, d.battery.filter(|_| h.battery)) {
                    (true, Some(b)) => format!("{b}%"),
                    (true, None) => String::new(),
                    (false, _) => (if es { "Emparejado" } else { crate::lang::en("Paired") }).into(),
                };
                (d.name.clone(), right, kind_n(d.kind), if d.connected { 1.0 } else { 0.0 })
            })
            .collect();
        if v.is_empty() {
            let note = match (h.devices, es) {
                (true, true) => "Ningún dispositivo conectado",
                (true, false) => "No devices connected",
                (false, true) => "No hay dispositivos emparejados",
                (false, false) => "No paired devices",
            };
            v.push((note.into(), String::new(), 0.0, -1.0));
        }
        v
    }
}

impl Widget for BtW {
    fn configure(&mut self, inst: &WidgetInstance, s: &Settings) {
        self.o = parse(&inst.opts);
        self.es = is_es(&s.lang);
        if self.demo {
            let es = self.es;
            let dev = |name: &str, kind, connected, battery| BtDevice { name: name.into(), connected, kind, battery, charging: false, approx: false };
            self.devices = vec![
                dev(if es { "Ratón inalámbrico" } else { crate::lang::en("Wireless mouse") }, BtKind::Mouse, true, Some(80)),
                dev(if es { "Auriculares" } else { crate::lang::en("Headphones") }, BtKind::Audio, true, Some(55)),
                dev(if es { "Teclado" } else { crate::lang::en("Keyboard") }, BtKind::Keyboard, false, None),
            ];
            // As the tray's (`made`): on, with devices connected.
            self.card = crate::tray::sample_card(s, "bluetooth", sysicons::bluetooth_icon(sysicons::Bt::Connected), (String::new(), false, (0.0, 0.0)));
        } else if inst.place != zlagdock_core::settings::Place::Tray && self.card.w == 0.0 {
            // Taken out on the bar: the dimmed rune holds its bubble's place.
            self.card = crate::tray::sample_card(s, "bluetooth", sysicons::bluetooth_icon(sysicons::Bt::Off), (String::new(), false, (0.0, 0.0)));
        }
    }

    /// No card of its own: the tray draws the icon (Settings' preview: its picture, [`demo`]).
    fn view(&self) -> WData {
        self.card.clone()
    }

    fn next_wake(&self) -> Option<Instant> {
        [self.inbox.due(), self.active().then_some(self.next)].into_iter().flatten().min()
    }

    fn on_wake(&mut self) -> bool {
        let mut changed = false;
        if let Some(r) = self.inbox.take() {
            self.got = true;
            self.radio = r.radio;
            self.devices = r.devices;
            changed = self.active();
        }
        if self.active() && Instant::now() >= self.next {
            self.fetch();
        }
        changed
    }

    fn input(&mut self, ev: WIn) -> bool {
        match ev {
            WIn::Move(..) if !self.hovered => {
                self.hovered = true;
                if !self.in_pop {
                    self.fetch();
                }
                false
            }
            WIn::Leave => {
                self.hovered = false;
                false
            }
            // Clicks are the tray icon's (tray.rs `system_click`).
            _ => false,
        }
    }

    fn pop(&self, room: &Room) -> Option<PopView> {
        if self.got && self.radio.is_none() {
            return None; // no Bluetooth (the icon is hidden then anyway)
        }
        let (h, es) = (&self.o, self.es);
        let rows = self.rows();
        // The devices `devRows` to a column. The panel can't get too tall for one column (8 rows
        // at most: some 310 px), so its sections never flow into two (cols.rs `flow`).
        let grid = room.grid(K_DEVS, rows.len(), h.rows);
        let w = wide(grid.width(POP_W));
        let mut y = 0.0;
        let mut sec = |on: bool, hgt: f32| {
            if !on {
                return -1.0;
            }
            let at = y;
            y += hgt + GAP;
            at
        };
        let head_y = sec(h.status, HEAD_H);
        let rows_y = sec(!rows.is_empty(), grid.rows as f32 * ROW_H);
        let link_y = foot(sec(h.link, super::FOOT_H));
        let height = (y - GAP).max(0.0);
        if height <= 0.0 {
            return None;
        }
        let on = self.radio.unwrap_or(false);
        let connected = self.devices.iter().filter(|d| d.connected).count() as u32;
        let sub = if self.got { first_up(&status(on, connected, es)) } else { "…".into() };
        let mut s: Vec<String> = vec!["Bluetooth".into(), sub, (if es { "Configuración de Bluetooth y dispositivos" } else { crate::lang::en("Bluetooth & devices settings") }).into()];
        let glyph = match (on, connected) {
            (false, _) => 0.0,
            (true, 0) => 1.0,
            _ => 2.0,
        };
        let switch = if self.got { f32::from(u8::from(on)) } else { -1.0 };
        let mut n = vec![head_y, glyph, switch, rows_y, rows.len() as f32, link_y, grid.rows as f32, grid.col_w(w)];
        for (name, right, kind, state) in rows {
            s.push(name);
            s.push(right);
            n.push(kind);
            n.push(state);
        }
        let refs: Vec<&str> = s.iter().map(String::as_str).collect();
        Some(PopView { d: data(w, &refs, &n), w, h: high(height) })
    }

    fn pop_input(&mut self, ev: WIn) -> bool {
        match ev {
            WIn::Move(..) if !self.in_pop => {
                self.in_pop = true;
                if !self.hovered {
                    self.fetch();
                }
                false
            }
            WIn::Leave => {
                self.in_pop = false;
                false
            }
            _ => false,
        }
    }

    fn pop_action(&mut self, id: &str, _v: f32) -> bool {
        match id {
            "radio" => {
                // Shown at once; the worker switches the radio and reads back.
                let Some(on) = self.radio else { return false };
                self.radio = Some(!on);
                let (paired, battery) = self.want();
                _ = self.tx.send(Cmd::Radio(!on, paired, battery));
                self.next = Instant::now() + LIVE;
                true
            }
            "settings" => {
                zlagdock_core::shell::apps::launch(SETTINGS.into());
                false
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texts() {
        assert_eq!(status(true, 2, true), "activado · 2 dispositivos conectados");
        assert_eq!(status(true, 1, false), "on · 1 device connected");
        assert_eq!((status(true, 0, true), status(false, 3, false)), ("activado".into(), "off".into()));
        assert_eq!(first_up("activado · 1 dispositivo conectado"), "Activado · 1 dispositivo conectado");
    }

    #[test]
    fn schema_defaults() {
        let h = parse(&serde_json::Value::Null);
        // Paired devices that aren't connected: off, as Windows' Quick Settings lists only connected ones.
        assert!(h.status && h.devices && !h.paired && h.battery && h.link);
        assert_eq!(h.rows, 5);

    }
}
