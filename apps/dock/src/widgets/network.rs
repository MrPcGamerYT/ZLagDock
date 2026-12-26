//! The network type (options/network.json): not a widget of its own but the tray's network
//! icon (widgets/mod.rs `HOSTED`; its options are `traySystem.network.opts`). The icon itself, in
//! the tray or taken out onto the bar, is the tray's drawing (sysicons.rs `net_icon`, with the
//! connection's name beside it if asked: [`look`]). This draws its hover panel, with what the user
//! picked: the connection and its signal, the IPv4 address, the live speeds, buttons for Wi-Fi on /
//! off and Windows' Wi-Fi list, and a link to Windows' network settings. Its view is
//! ui/widgets/network.slint (`NetworkPop`).
//! Readings (zlagdock_core::sources::network, the Wi-Fi radio) run on one worker thread per icon and
//! answer through an `Inbox`: every `LIVE` while the pointer is on the icon or its panel. Nothing
//! runs otherwise (the registry never makes it `seen`: the tray draws the icon).
use super::cols::{foot, high, wide};
use super::schema::Schema;
use super::{IconLook, IconText, Inbox, PopView, WIn, Widget, data};
use crate::lang::is_es;
use crate::ui::WData;
use zlagdock_core::settings::{Settings, WidgetInstance};
use zlagdock_core::shell::sysicons::{self, Net};
use zlagdock_core::sources::network::{self, NetNow};
use zlagdock_core::sources::toggles::{self, Toggle};
use std::sync::LazyLock;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};

/// This type's options (Settings reads the same file).
static OPTS: LazyLock<Schema> = LazyLock::new(|| Schema::parse(include_str!("options/network.json")));

/// This type's options.json (Settings' Tray page fills an icon's options in with it).
pub(crate) fn schema() -> &'static Schema {
    &OPTS
}

/// Read again this often while seen (never, as the tray's icon: kept for a card of its own)...
const REFRESH: Duration = Duration::from_secs(15);
/// ...and this often while the pointer is on it or its panel.
const LIVE: Duration = Duration::from_secs(1);
/// Readings further apart than this give no speed (an average over minutes isn't "now").
const FRESH: Duration = Duration::from_secs(5);

/// Its network settings (the Wi-Fi list itself is core shell/flyouts::networks).
const SETTINGS: &str = "ms-settings:network";

/// Panel layout, logical px.
const POP_W: f32 = 252.0;
const HEAD_H: f32 = 40.0;
const ROW_H: f32 = 22.0;
const BTN_H: f32 = 32.0;
const GAP: f32 = 10.0;

pub fn new(_inst: &WidgetInstance) -> Option<Box<dyn Widget>> {
    let (tx, rx) = channel();
    let w = NetW::make(tx, false);
    let i = w.inbox.clone();
    std::thread::spawn(move || worker(rx, i));
    _ = w.tx.send(Cmd::Fetch);
    Some(Box::new(w))
}

/// Settings' preview (widgets/mod.rs `Sample`): the panel on an invented connection (Wi-Fi
/// "Home-WiFi", 3 bars, its speeds) and the icon as the tray draws it. No worker: nothing reads the
/// network or switches the radio (what it sends goes nowhere).
pub fn demo(_inst: &WidgetInstance) -> Box<dyn Widget> {
    let mut w = NetW::make(channel().0, true);
    w.n = Some(NetNow { kind: Net::Wifi, name: "Home-WiFi".into(), bars: Some(3), internet: Some(true), ipv4: Some("192.168.1.24".into()), ..Default::default() });
    (w.wifi, w.down, w.up) = (Some(true), Some(2_430_000.0), Some(85_400.0));
    Box::new(w)
}

enum Cmd {
    Fetch,
    /// Turn the Wi-Fi radio on / off, then read.
    Wifi(bool),
}

/// What the worker read. Speeds in bytes/s, None without a recent reading to compare with.
struct Reading {
    n: NetNow,
    wifi: Option<bool>,
    down: Option<f64>,
    up: Option<f64>,
}

/// Ends when the widget (the Sender) is dropped.
fn worker(rx: Receiver<Cmd>, inbox: Inbox<Reading>) {
    unsafe { _ = CoInitializeEx(None, COINIT_MULTITHREADED) }; // WinRT: profiles, radios
    let mut prev: Option<(NetNow, Instant)> = None;
    while let Ok(first) = rx.recv() {
        for c in std::iter::once(first).chain(rx.try_iter()) {
            if let Cmd::Wifi(on) = c {
                _ = toggles::toggle_set(Toggle::Wifi, on);
            }
        }
        let n = network::now();
        let at = Instant::now();
        let (down, up) = match &prev {
            Some((p, t)) if n.luid != 0 && p.luid == n.luid && at.duration_since(*t) <= FRESH && n.rx >= p.rx && n.tx >= p.tx => {
                let s = at.duration_since(*t).as_secs_f64().max(0.001);
                (Some((n.rx - p.rx) as f64 / s), Some((n.tx - p.tx) as f64 / s))
            }
            _ => (None, None),
        };
        prev = Some((n.clone(), at));
        inbox.put(Reading { n, wifi: toggles::wifi_radio(), down, up });
    }
}

/// The panel's parts (options' `hover`).
#[derive(Clone, Copy, Default)]
struct Hover {
    status: bool,
    ip: bool,
    speed: bool,
    wifi: bool,
    networks: bool,
    link: bool,
}

#[derive(Clone, Copy, Default)]
struct Opts {
    hover: Hover,
}

/// The network icon's look (tray.rs draws it, in the tray and taken out): option `text` (none,
/// name: the connection's name beside it).
pub(super) fn look(opts: &serde_json::Value) -> IconLook {
    let name = OPTS.read(opts).str("text") == "name";
    IconLook { text: if name { IconText::Beside } else { IconText::None }, ..IconLook::default() }
}

fn parse(opts: &serde_json::Value) -> Opts {
    let o = OPTS.read(opts);
    let h = o.obj("hover");
    Opts {
        hover: Hover { status: h.flag("status"), ip: h.flag("ip"), speed: h.flag("speed"), wifi: h.flag("wifi"), networks: h.flag("networks"), link: h.flag("link") },
    }
}

struct NetW {
    o: Opts,
    es: bool,
    /// The last reading (None: none yet).
    n: Option<NetNow>,
    /// The Wi-Fi radio (None: this PC has none).
    wifi: Option<bool>,
    down: Option<f64>,
    up: Option<f64>,
    tx: Sender<Cmd>,
    inbox: Inbox<Reading>,
    /// A dock shows a card of it (as the tray's icon, never: the tray draws it).
    seen: bool,
    /// The pointer is on the card (or the tray icon), or on the panel.
    hovered: bool,
    in_pop: bool,
    /// When to read again.
    next: Instant,
    /// Settings' preview ([`demo`]): its card the tray's icon.
    demo: bool,
    card: WData,
}

/// `s` with its first letter in upper case, the rest as it is ("Excellent signal": `capitalize`
/// would make each word's).
fn first_up(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

/// The Wi-Fi's signal in a word (lower case), from 0 to 4 bars. The tray's tooltip says it too.
pub fn signal(bars: u8, es: bool) -> &'static str {
    let i = match bars {
        0 | 1 => 0,
        2 => 1,
        3 => 2,
        _ => 3,
    };
    if es { ["débil", "regular", "buena", "excelente"][i] } else { ["weak", "fair", "good", "excellent"][i] }
}

/// Bytes/s as "85 KB/s", "2.4 MB/s" ("2,4 MB/s" in Spanish).
fn rate(b: f64, es: bool) -> String {
    let (v, u) = if b >= 1e9 {
        (b / 1e9, "GB/s")
    } else if b >= 1e6 {
        (b / 1e6, "MB/s")
    } else {
        (b / 1e3, "KB/s")
    };
    let s = if u == "KB/s" || v >= 100.0 { format!("{v:.0} {u}") } else { format!("{v:.1} {u}") };
    if es { s.replace('.', ",") } else { s }
}

/// 0 offline, 1 Wi-Fi, 2 cable (network.slint's `kind`).
fn kind_n(k: Net) -> u8 {
    match k {
        Net::Off => 0,
        Net::Wifi => 1,
        Net::Wired => 2,
    }
}

/// The panel's title and the line under it.
fn head(n: &NetNow, wifi: Option<bool>, es: bool) -> (String, String) {
    let state = match (n.internet == Some(false), es) {
        (true, true) => "Sin acceso a Internet",
        (true, false) => "No Internet access",
        (false, true) => "Conectado",
        (false, false) => "Connected",
    };
    match n.kind {
        Net::Off => {
            let why = match (wifi, es) {
                (Some(false), true) => "El Wi-Fi está desactivado",
                (Some(false), false) => "Wi-Fi is off",
                (Some(true), true) => "Elige una red Wi-Fi para conectarte",
                (Some(true), false) => "Pick a Wi-Fi network to connect",
                (None, true) => "Conecta un cable de red",
                (None, false) => "Plug in a network cable",
            };
            ((if es { "Sin conexión" } else { crate::lang::en("Not connected") }).into(), why.into())
        }
        Net::Wifi => {
            let name = if n.name.is_empty() { "Wi-Fi".to_string() } else { n.name.clone() };
            let sig = n.bars.map(|b| if es { format!("Señal {}", signal(b, true)) } else { first_up(&crate::lang::en("{signal} signal").replace("{signal}", crate::lang::en(signal(b, false)))) });
            (name, sig.map_or_else(|| state.to_string(), |s| format!("{s} · {state}")))
        }
        Net::Wired => {
            let name = if n.name.is_empty() { "Ethernet".to_string() } else { n.name.clone() };
            (name, format!("{} · {state}", if es { "Por cable" } else { crate::lang::en("Wired") }))
        }
    }
}

fn launch(uri: &str) {
    zlagdock_core::shell::apps::launch(uri.into());
}

impl NetW {
    fn make(tx: Sender<Cmd>, demo: bool) -> NetW {
        NetW { o: Opts::default(), es: false, n: None, wifi: None, down: None, up: None, tx, inbox: Inbox::new(), seen: !demo, hovered: false, in_pop: false, next: Instant::now() + REFRESH, demo, card: data(0.0, &[], &[]) }
    }

    /// The pointer is on the card / icon or the panel: read live.
    fn active(&self) -> bool {
        self.hovered || self.in_pop
    }

    fn fetch(&mut self) {
        _ = self.tx.send(Cmd::Fetch);
        self.next = Instant::now() + if self.active() { LIVE } else { REFRESH };
    }

    /// The panel's rows (label, value), in order (offline: none).
    fn rows(&self) -> Vec<(String, String)> {
        let (h, es) = (&self.o.hover, self.es);
        let mut v = Vec::new();
        let Some(n) = self.n.as_ref().filter(|n| n.kind != Net::Off) else { return v };
        if h.ip {
            v.push(((if es { "Dirección IPv4" } else { crate::lang::en("IPv4 address") }).into(), n.ipv4.clone().unwrap_or_else(|| "—".into())));
        }
        if h.speed {
            let r = |x: Option<f64>| x.map_or_else(|| "…".to_string(), |b| rate(b, es));
            v.push(((if es { "Descarga" } else { crate::lang::en("Download") }).into(), r(self.down)));
            v.push(((if es { "Subida" } else { crate::lang::en("Upload") }).into(), r(self.up)));
        }
        v
    }

    /// Off the card and the panel: what only mattered while hovered stops.
    fn left(&mut self) {
        if !self.active() {
            self.down = None;
            self.up = None;
        }
    }
}

impl Widget for NetW {
    fn configure(&mut self, inst: &WidgetInstance, s: &Settings) {
        self.o = parse(&inst.opts);
        self.es = is_es(&s.lang);
        if let Some(n) = self.n.as_ref().filter(|_| self.demo) {
            // As the tray's (`made`, `label_of`): the arcs for its signal, its name beside them.
            let text = if look(&inst.opts).text != IconText::None { n.name.clone() } else { String::new() };
            self.card = crate::tray::sample_card(s, "network", sysicons::net_icon(n.kind, n.bars), (text, false, (0.0, 0.0)));
        }
        if inst.place != zlagdock_core::settings::Place::Tray && self.card.w == 0.0 {
            // Taken out on the bar before the first reading: the icon as the tray draws it now.
            self.card = crate::tray::sample_card(s, "network", sysicons::net_icon(sysicons::net(), None), (String::new(), false, (0.0, 0.0)));
        }
    }

    /// No card of its own: the tray draws the icon (Settings' preview: its picture, [`demo`]).
    fn view(&self) -> WData {
        self.card.clone()
    }

    fn next_wake(&self) -> Option<Instant> {
        let timed = (self.seen || self.active()).then_some(self.next);
        [self.inbox.due(), timed].into_iter().flatten().min()
    }

    fn on_wake(&mut self) -> bool {
        let mut changed = false;
        if let Some(r) = self.inbox.take() {
            self.n = Some(r.n);
            self.wifi = r.wifi;
            self.down = r.down;
            self.up = r.up;
            changed = self.active();
        }
        if (self.seen || self.active()) && Instant::now() >= self.next {
            self.fetch();
        }
        changed
    }

    fn input(&mut self, ev: WIn) -> bool {
        match ev {
            WIn::Move(..) if !self.hovered => {
                self.hovered = true;
                self.fetch();
                false
            }
            WIn::Leave => {
                self.hovered = false;
                self.left();
                false
            }
            // Clicks are the tray icon's (tray.rs `system_click`).
            _ => false,
        }
    }

    fn pop(&self, _room: &super::Room) -> Option<PopView> {
        let n = self.n.as_ref()?;
        let (h, es) = (&self.o.hover, self.es);
        let rows = self.rows();
        // Both buttons need a Wi-Fi adapter.
        let wifi_btn = h.wifi && self.wifi.is_some();
        let list_btn = h.networks && self.wifi.is_some();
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
        let rows_y = sec(!rows.is_empty(), rows.len() as f32 * ROW_H);
        let btn_y = sec(wifi_btn || list_btn, BTN_H);
        let link_y = foot(sec(h.link, super::FOOT_H));
        let height = (y - GAP).max(0.0);
        if height <= 0.0 {
            return None;
        }
        let (title, sub) = head(n, self.wifi, es);
        let mut s: Vec<String> = vec![
            title,
            sub,
            "Wi-Fi".into(),
            (if es { "Redes Wi-Fi" } else { crate::lang::en("Wi-Fi networks") }).into(),
            (if es { "Configuración de red e Internet" } else { crate::lang::en("Network & Internet settings") }).into(),
        ];
        for (l, v) in &rows {
            s.push(l.clone());
            s.push(v.clone());
        }
        let wifi_n = match (wifi_btn, self.wifi) {
            (true, Some(true)) => 1.0,
            (true, _) => 0.0,
            (false, _) => -1.0,
        };
        let nums = [
            head_y,
            kind_n(n.kind) as f32,
            n.bars.map_or(-1.0, f32::from),
            rows_y,
            rows.len() as f32,
            btn_y,
            wifi_n,
            if list_btn { 1.0 } else { 0.0 },
            link_y,
        ];
        let refs: Vec<&str> = s.iter().map(String::as_str).collect();
        Some(PopView { d: data(wide(POP_W), &refs, &nums), w: wide(POP_W), h: high(height) })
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
                self.left();
                false
            }
            _ => false,
        }
    }

    fn pop_action(&mut self, id: &str, _v: f32) -> bool {
        match id {
            "wifi" => {
                // Shown at once; the worker switches the radio and reads back.
                let Some(on) = self.wifi else { return false };
                self.wifi = Some(!on);
                _ = self.tx.send(Cmd::Wifi(!on));
                true
            }
            "networks" => {
                zlagdock_core::shell::flyouts::networks();
                false
            }
            "settings" => {
                launch(SETTINGS);
                false
            }
            _ => false,
        }
    }

    fn seen(&mut self, on: bool) {
        let was = self.seen;
        self.seen = on;
        if on && !was {
            self.fetch(); // shown again: read now, not in REFRESH
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texts() {
        assert_eq!(rate(85_400.0, false), "85 KB/s");
        assert_eq!(rate(2_430_000.0, true), "2,4 MB/s");
        assert_eq!(rate(0.0, false), "0 KB/s");
        assert_eq!((signal(4, false), signal(3, true), signal(0, false)), ("excellent", "buena", "weak"));
        let wifi = NetNow { kind: Net::Wifi, name: "Home-WiFi".into(), bars: Some(4), internet: Some(true), ..Default::default() };
        assert_eq!(head(&wifi, Some(true), false), ("Home-WiFi".into(), "Excellent signal · Connected".into()));
        let lost = NetNow { kind: Net::Wired, name: "Ethernet".into(), internet: Some(false), ..Default::default() };
        assert_eq!(head(&lost, None, true).1, "Por cable · Sin acceso a Internet");
        assert_eq!(head(&NetNow::default(), Some(false), true).1, "El Wi-Fi está desactivado");
    }

    #[test]
    fn schema_defaults() {
        let o = parse(&serde_json::Value::Null);
        assert!(o.hover.status && o.hover.ip && o.hover.speed && o.hover.wifi && o.hover.networks && o.hover.link);
        // As the tray's icon always looked: nothing beside it.
        assert_eq!(look(&serde_json::Value::Null).text, IconText::None);
        assert_eq!(look(&serde_json::json!({ "text": "name" })).text, IconText::Beside);
    }
}
