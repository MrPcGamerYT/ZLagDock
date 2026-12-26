//! Peripheral battery (options/peripherals.json): the connected mice, keyboards, headsets and
//! game controllers, over Bluetooth (with the battery Windows' Settings > Bluetooth & devices shows)
//! or on USB, wired or on their 2.4 GHz receiver (with the battery zlagdock_core::sources::receiver
//! asks them for), and their battery and charging wherever it can be read. The card: each device
//! that reports its battery, its kind and its percentage (in red at `LOW` or less), or only while
//! one is low (`onlyLow`); with none reporting, their kinds alone; with no device, nothing (no
//! card, no panel: the widget takes no room). The panel: one row per connected device (its kind, name, and when known a charging bolt,
//! battery bar and percentage) and a link to Windows' Bluetooth & devices settings in the footer.
//! Its view is ui/widgets/peripherals.slint.
//! The devices are read by zlagdock_core::sources::bluetooth `devices` (the Bluetooth widget's
//! reading), receiver `devices` and `pads`, on one worker thread per widget, answering through an
//! `Inbox`: when the widget becomes seen, when the pointer comes onto the card or the panel, when a
//! USB device is plugged in or out (receiver `watch`: Windows' device notification), and every
//! `POLL` while seen. Windows sends no event when a battery changes (Bluetooth's is a PnP device
//! property no WinRT watcher filter can select; a receiver's device only answers when asked), so
//! it's polled, slowly: a battery moves a percent in minutes.
//! A few headsets only tell it with their receiver in another mode (receiver `switched`): nothing is
//! changed on a device unless asked to, so they need an option on, `modeSwitch`.
use super::cols::{foot, high, wide};
use super::schema::Schema;
use super::{Inbox, PopView, WIn, Widget, data, text_w};
use crate::lang::{is_es, tr};
use crate::ui::WData;
use zlagdock_core::settings::{Settings, WidgetInstance};
use zlagdock_core::sources::bluetooth::{self, BtKind};
use zlagdock_core::sources::receiver;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};

/// This type's options (Settings reads the same file).
static OPTS: LazyLock<Schema> = LazyLock::new(|| Schema::parse(include_str!("options/peripherals.json")));

/// This type's options.json (the quick editor checks its edits against it).
pub(crate) fn schema() -> &'static Schema {
    &OPTS
}

/// Read again this often while the widget is seen (see the module's comment).
const POLL: Duration = Duration::from_secs(120);
/// The pointer coming onto the card or the panel reads again, unless a reading is this fresh.
const FRESH: Duration = Duration::from_secs(5);
/// A battery at this % or less is low: red, and what `onlyLow` waits for.
const LOW: u8 = 20;
/// The card's charging bolt: this × the glyph's size wide (peripherals.slint).
const BOLT: f32 = 0.375;

/// Windows' Bluetooth & devices settings (USB devices are listed there too).
const SETTINGS: &str = "ms-settings:bluetooth";

/// Panel layout, logical px (the Bluetooth panel's width).
const POP_W: f32 = 252.0;
const ROW_H: f32 = 32.0;
const GAP: f32 = 10.0;

pub fn new(_inst: &WidgetInstance) -> Option<Box<dyn Widget>> {
    let (tx, rx) = channel();
    let inbox = Inbox::new();
    let w = PeriW::make(receiver::watch(tx.clone()), tx, inbox.clone());
    let switch = w.switch.clone();
    std::thread::spawn(move || worker(rx, inbox, switch));
    Some(Box::new(w))
}

/// Settings' preview: invented devices (`sample`), in the UI's language. No worker, no USB watch,
/// no Bluetooth or receiver read: nothing receives its requests, and only `configure` runs.
pub fn demo(_inst: &WidgetInstance) -> Box<dyn Widget> {
    let mut w = PeriW::make(None, channel().0, Inbox::new());
    (w.demo, w.got) = (true, true);
    Box::new(w)
}

/// Settings' preview's devices, sorted by name as the worker's are.
fn sample(es: bool) -> Vec<Dev> {
    let t = tr(es);
    let dev = |name: &str, kind: BtKind, battery: u8| Dev { name: name.into(), kind, battery: Some(battery), charging: false, approx: false };
    vec![dev(t("Headphones", "Auriculares"), BtKind::Audio, 40), dev(t("Wireless mouse", "Ratón inalámbrico"), BtKind::Mouse, 76)]
}

/// One connected device.
#[derive(Clone, PartialEq, Debug)]
struct Dev {
    name: String,
    kind: BtKind,
    /// None: it can't be read.
    battery: Option<u8>,
    charging: bool,
    /// `battery` is only a level: shown as a word.
    approx: bool,
}

/// Ends when the widget (its Sender and its `receiver::watch`) is dropped. A burst of requests (a
/// device's collections arriving one by one) is one reading. `switch`: the option `modeSwitch`.
fn worker(rx: Receiver<()>, inbox: Inbox<Vec<Dev>>, switch: Arc<AtomicBool>) {
    unsafe { _ = CoInitializeEx(None, COINIT_MULTITHREADED) }; // WinRT: devices
    while rx.recv().is_ok() {
        std::thread::sleep(Duration::from_millis(300));
        while rx.try_recv().is_ok() {}
        let mut all = bluetooth::devices(false, true);
        all.extend(receiver::devices(switch.load(Ordering::Relaxed)));
        receiver::pads(&mut all);
        let mut devs: Vec<Dev> = all
            .into_iter()
            // Without a battery only what is a peripheral (not a connected phone or PC).
            .filter(|d| d.battery.is_some() || matches!(d.kind, BtKind::Audio | BtKind::Keyboard | BtKind::Mouse | BtKind::Gamepad))
            .map(|d| Dev { name: d.name, kind: d.kind, battery: d.battery, charging: d.charging, approx: d.approx })
            .collect();
        devs.sort_by_key(|d| d.name.to_lowercase());
        inbox.put(devs);
    }
}

/// Options (options/peripherals.json): the card's at the top level, the panel's in
/// `hover`. A missing key or a wrong type keeps its default.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
struct Opts {
    show_value: bool,
    only_low: bool,
    mode_switch: bool,
    devices: bool,
    link: bool,
}

fn parse(opts: &serde_json::Value) -> Opts {
    let o = OPTS.read(opts);
    let h = o.obj("hover");
    Opts { show_value: o.flag("showValue"), only_low: o.flag("onlyLow"), mode_switch: o.flag("modeSwitch"), devices: h.flag("devices"), link: h.flag("link") }
}

struct PeriW {
    o: Opts,
    es: bool,
    /// The bar's glass is light (dark text): the low percentage takes Windows' light-theme red.
    light: bool,
    /// The card's glyph and text sizes.
    sz: f32,
    fs: f32,
    /// A reading came.
    got: bool,
    devices: Vec<Dev>,
    /// Asks the worker for a reading when a USB device comes or goes.
    _plugged: Option<receiver::Watch>,
    tx: Sender<()>,
    inbox: Inbox<Vec<Dev>>,
    /// `o.mode_switch`, for the worker.
    switch: Arc<AtomicBool>,
    seen: bool,
    /// The next poll (None: not seen).
    next: Option<Instant>,
    /// When the last reading was asked for.
    asked: Option<Instant>,
    view: WData,
    /// Settings' preview ([`demo`]): its devices are `sample`'s.
    demo: bool,
}

/// peripherals.slint's `kind` (bluetooth.slint's DevGlyph: the same numbers).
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

/// Its battery as shown: the percentage, or a level's word.
fn pct(b: u8, approx: bool, es: bool) -> String {
    if !approx {
        return format!("{b}%");
    }
    let t = tr(es);
    match b {
        90.. => t("Full", "Llena"),
        40.. => t("Half", "Media"),
        10.. => t("Low", "Baja"),
        _ => t("Empty", "Vacía"),
    }
    .into()
}

fn low(d: &Dev) -> bool {
    d.battery.is_some_and(|b| b <= LOW)
}

/// The card's items: (kind, glyph x, text x or -1, low 0/1, charging 0/1) and their texts, and the
/// width it needs (0: nothing to show). Only the devices that report a battery, or with none, one
/// glyph per kind of device; one on its charger has the bolt 2 px past its glyph (`BOLT` × its size
/// wide). `sz`: the glyph's size; `tw`: a text's width.
fn card(devs: &[Dev], o: Opts, es: bool, sz: f32, tw: &dyn Fn(&str) -> f32) -> (Vec<[f32; 5]>, Vec<String>, f32) {
    let mut kinds = Vec::new();
    let none = devs.iter().all(|d| d.battery.is_none());
    let devs: Vec<&Dev> = devs
        .iter()
        .filter(|d| {
            if !none {
                return d.battery.is_some();
            }
            let new = !kinds.contains(&d.kind);
            kinds.push(d.kind);
            new
        })
        .collect();
    if devs.is_empty() || (o.only_low && !devs.iter().any(|d| low(d))) {
        // No device (or not read yet), or none is low: nothing on the bar.
        return (Vec::new(), Vec::new(), 0.0);
    }
    let (mut items, mut texts) = (Vec::new(), Vec::new());
    let mut x = 8.0;
    for d in devs {
        let gx = x;
        x += sz;
        if d.charging {
            x += 2.0 + sz * BOLT;
        }
        let mut tx = -1.0;
        if let Some(b) = d.battery.filter(|_| o.show_value) {
            let t = pct(b, d.approx, es);
            x += 4.0;
            tx = x;
            // At least two digits' room: 9% → 10% doesn't move the next device.
            x += tw(&t).max(tw("00%"));
            texts.push(t);
        } else {
            texts.push(String::new());
        }
        items.push([kind_n(d.kind), gx, tx, f32::from(u8::from(low(d))), f32::from(u8::from(d.charging))]);
        x += 10.0;
    }
    (items, texts, x - 10.0 + 8.0)
}

impl PeriW {
    fn make(plugged: Option<receiver::Watch>, tx: Sender<()>, inbox: Inbox<Vec<Dev>>) -> PeriW {
        PeriW {
            o: Opts::default(),
            es: false,
            light: false,
            sz: 16.0,
            fs: 12.0,
            got: false,
            devices: Vec::new(),
            _plugged: plugged,
            tx,
            inbox,
            switch: Arc::default(),
            seen: false,
            next: None,
            asked: None,
            view: data(0.0, &[], &[]),
            demo: false,
        }
    }

    fn fetch(&mut self) {
        _ = self.tx.send(());
        self.asked = Some(Instant::now());
    }

    /// The pointer came onto the card or the panel: read again unless the last reading is fresh.
    fn pointed(&mut self) {
        if self.asked.is_none_or(|t| t.elapsed() >= FRESH) {
            self.fetch();
        }
    }

    fn build(&mut self) {
        let (items, texts, w) = card(&self.devices, self.o, self.es, self.sz, &|t| text_w(t, self.fs, 600));
        let mut n = vec![self.sz, self.fs, f32::from(u8::from(self.light)), items.len() as f32];
        for it in &items {
            n.extend_from_slice(it);
        }
        let refs: Vec<&str> = texts.iter().map(String::as_str).collect();
        self.view = data(w, &refs, &n);
    }

    /// The panel's rows: (name, percentage, kind, battery 0..1 or -1: none, low 0/1, charging 0/1).
    fn rows(&self) -> Vec<(String, String, [f32; 4])> {
        if !self.o.devices {
            return Vec::new();
        }
        self.devices
            .iter()
            .map(|d| {
                let p = d.battery.map(|b| pct(b, d.approx, self.es)).unwrap_or_default();
                let v = d.battery.map_or(-1.0, |b| f32::from(b) / 100.0);
                (d.name.clone(), p, [kind_n(d.kind), v, f32::from(u8::from(low(d))), f32::from(u8::from(d.charging))])
            })
            .collect()
    }
}

impl Widget for PeriW {
    fn configure(&mut self, inst: &WidgetInstance, s: &Settings) {
        self.o = parse(&inst.opts);
        // Turned on or off with the widget there: read again at once.
        if self.switch.swap(self.o.mode_switch, Ordering::Relaxed) != self.o.mode_switch && self.seen {
            self.fetch();
        }
        self.es = is_es(&s.lang);
        self.light = crate::bar::glass::is_light(&s.glass);
        let k = super::scale(s);
        self.sz = super::glyph_px(k);
        self.fs = super::text_px(k);
        if self.demo {
            self.devices = sample(self.es);
        }
        self.build();
    }

    fn view(&self) -> WData {
        self.view.clone()
    }

    fn seen(&mut self, on: bool) {
        self.seen = on;
        if on {
            self.pointed();
            self.next = Some(Instant::now() + POLL);
        } else {
            self.next = None;
        }
    }

    fn next_wake(&self) -> Option<Instant> {
        [self.inbox.due(), self.next].into_iter().flatten().min()
    }

    fn on_wake(&mut self) -> bool {
        let now = Instant::now();
        if self.next.is_some_and(|t| t <= now) {
            self.fetch();
            self.next = Some(now + POLL);
        }
        let Some(devs) = self.inbox.take() else { return false };
        let changed = !self.got || devs != self.devices;
        self.got = true;
        self.devices = devs;
        if changed {
            self.build();
        }
        changed
    }

    fn input(&mut self, ev: WIn) -> bool {
        if let WIn::Move(..) = ev {
            self.pointed();
        }
        false
    }

    fn pop(&self, _room: &super::Room) -> Option<PopView> {
        // No device: no panel either (the card isn't there).
        if self.devices.is_empty() {
            return None;
        }
        let rows = self.rows();
        let mut y = 0.0;
        let mut sec = |on: bool, hgt: f32| {
            if !on {
                return -1.0;
            }
            let at = y;
            y += hgt + GAP;
            at
        };
        let rows_y = sec(!rows.is_empty(), rows.len() as f32 * ROW_H);
        let foot_y = foot(sec(self.o.link, super::FOOT_H));
        let height = (y - GAP).max(0.0);
        if height <= 0.0 {
            return None;
        }
        let link = tr(self.es)("Bluetooth & devices settings", "Configuración de Bluetooth y dispositivos");
        let mut s: Vec<String> = vec![link.into()];
        let mut n = vec![rows_y, rows.len() as f32, foot_y];
        for (name, p, nums) in rows {
            s.push(name);
            s.push(p);
            n.extend_from_slice(&nums);
        }
        let refs: Vec<&str> = s.iter().map(String::as_str).collect();
        Some(PopView { d: data(wide(POP_W), &refs, &n), w: wide(POP_W), h: high(height) })
    }

    fn pop_input(&mut self, ev: WIn) -> bool {
        if let WIn::Move(..) = ev {
            self.pointed();
        }
        false
    }

    fn pop_action(&mut self, id: &str, _v: f32) -> bool {
        if id == "settings" {
            zlagdock_core::shell::apps::launch(SETTINGS.into());
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dev(name: &str, kind: BtKind, battery: Option<u8>) -> Dev {
        Dev { name: name.into(), kind, battery, charging: false, approx: false }
    }

    #[test]
    fn schema_defaults() {
        let o = parse(&serde_json::Value::Null);
        assert!(o.show_value && !o.only_low && !o.mode_switch && o.devices && o.link);
    }

    #[test]
    fn card_layout() {
        let tw = |t: &str| t.len() as f32 * 6.0;
        let o = Opts { show_value: true, only_low: false, mode_switch: false, devices: true, link: true };
        // The keyboard reports no battery: not on the card.
        let devs = [dev("ACME Mouse", BtKind::Mouse, Some(80)), dev("ACME Keys", BtKind::Keyboard, None), dev("ACME Buds", BtKind::Audio, Some(15))];
        let (items, texts, w) = card(&devs, o, false, 16.0, &tw);
        assert_eq!(texts, ["80%", "15%"]);
        // 8 + glyph 16 + 4 + text 18, 10 apart, then the same, + 8.
        assert_eq!(items[0], [3.0, 8.0, 28.0, 0.0, 0.0]);
        assert_eq!(items[1], [1.0, 56.0, 76.0, 1.0, 0.0]);
        assert_eq!(w, 102.0);
        // Only when low: none low takes no room.
        let only = Opts { only_low: true, ..o };
        assert_eq!(card(&devs[..2], only, false, 16.0, &tw).2, 0.0);
        assert_eq!(card(&devs, only, false, 16.0, &tw).0.len(), 2);
        // None reports it: a glyph per kind, no percentage (nor when it waits for a low one). No device: no room.
        let mute = [dev("ACME Keys", BtKind::Keyboard, None), dev("ACME Pad", BtKind::Keyboard, None), dev("ACME Headset", BtKind::Audio, None)];
        let (items, _, w) = card(&mute, o, false, 16.0, &tw);
        assert_eq!((items, w), (vec![[2.0, 8.0, -1.0, 0.0, 0.0], [1.0, 34.0, -1.0, 0.0, 0.0]], 58.0));
        assert_eq!((card(&mute, only, false, 16.0, &tw).2, card(&[], o, false, 16.0, &tw).2), (0.0, 0.0));
        // No percentage: glyphs only.
        let (items, _, w) = card(&devs, Opts { show_value: false, ..o }, false, 16.0, &tw);
        assert_eq!((items[1][1], items[1][2], w), (34.0, -1.0, 58.0));
        // On its charger: the bolt (16 × 0.375 = 6) 2 px past the glyph, before the percentage.
        let mut charging = devs.clone();
        charging[0].charging = true;
        let (items, _, w) = card(&charging, o, false, 16.0, &tw);
        assert_eq!((items[0], items[1][1], w), ([3.0, 8.0, 36.0, 0.0, 1.0], 64.0, 110.0));
        // A level only: its word.
        assert_eq!((pct(50, true, true), pct(5, true, false), pct(7, false, true)), ("Media".into(), "Empty".into(), "7%".into()));
    }
}
