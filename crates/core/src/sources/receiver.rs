//! Peripherals that aren't Bluetooth (sources::bluetooth has those): USB mice, keyboards, headsets
//! and game controllers, wired or on their 2.4 GHz receiver, one per physical device (its HID
//! collections grouped by the USB device they hang from), named as their USB descriptor names
//! them, with their battery and charging where it can be read. Windows itself knows no battery of
//! these, so each is asked, read-only (only documented queries: nothing is ever set on a device,
//! and a device is only sent its own maker's protocol, never probed):
//! - Logitech HID++ (Lightspeed, Unifying and Bolt receivers, G headsets, wired G devices):
//!   0x1004 unified battery, 0x1000 battery
//!   status, 0x1001 battery voltage, 0x1F20 ADC measurement (G733, G535...: their voltage, mapped
//!   with G HUB's own curves for the G733, others for the rest; where G HUB runs, its own
//!   reading instead: sources::ghub); a receiver's paired devices with 0x0005 for their name and
//!   kind; its older ones (HID++ 1.0) with registers 0x0D and 0x07.
//! - Royal Kludge (`RK`): the "getBasics" frame of RK's web driver.
//! - The other makers (Razer, SteelSeries, Corsair, HyperX, ASUS...), and the protocols above:
//!   sources::brands, a file each.
//! - Any device: the HID battery strength (Generic Device Controls 0x06 / 0x20) or the Battery
//!   System's state of charge (0x85 / 0x65) its report descriptor declares, read with a get report.
//! - [`pads`]: XInput (an Xbox controller on its wireless adapter: not HID).
//! - [`bt_battery`]: a Bluetooth controller's own reports, where Windows knows no battery of it.
//! A device that answers nothing is still listed (name and kind), without battery. A wireless one
//! that is off or asleep doesn't answer: a headset its receiver says is off isn't listed; a mouse
//! or keyboard keeps its last reading while its receiver is plugged in (`KEPT` at most on a
//! receiver with several devices, where it may be gone).
//! Everything here blocks (up to a few seconds with devices that don't answer): call it from a
//! worker thread.
use super::brands;
use super::hid::{Coll, open_quiet, preparsed};
use crate::sources::bluetooth::{BtDevice, BtKind};
use crate::sources::ghub;
use std::collections::BTreeMap;
use std::sync::Mutex;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};
use windows::Gaming::Input::RawGameController;
use windows::System::Power::BatteryStatus;
use windows::Win32::Devices::DeviceAndDriverInstallation::*;
use windows::Win32::Devices::HumanInterfaceDevice::*;
use windows::Win32::Devices::Properties::{DEVPKEY_Device_BusReportedDeviceDesc, DEVPKEY_Device_ContainerId, DEVPKEY_Device_InstanceId, DEVPROPTYPE};
use windows::Win32::Foundation::DEVPROPKEY;
use windows::Win32::UI::Input::XboxController::*;
use windows::core::{GUID, PCWSTR};

/// A battery reading: %, charging, an estimate from a few levels (XInput's).
pub(super) type Bat = (u8, bool, bool);

/// The last reading of a device.
struct Last {
    bat: Bat,
    at: Instant,
    /// When it was last read on its charger.
    charged: Option<Instant>,
    name: String,
    kind: BtKind,
    /// It's behind a receiver for several devices.
    shared: bool,
}

/// By the device's USB instance id and slot, while that USB device is plugged in: a mouse asleep
/// keeps it, a headset turned off too.
static LAST: Mutex<BTreeMap<String, Last>> = Mutex::new(BTreeMap::new());

/// How long a device that says nothing goes on being shown as last read, where it may have been
/// turned off or taken away: one of several on a receiver, a headset.
const KEPT: Duration = Duration::from_secs(30 * 60);

/// Past this, the last reading no longer bounds the next (see [`settle`]): the charger may have
/// come and gone unseen (the widget polls only while it's seen; a headset off isn't read). Still
/// charging after still charging is bounded whatever the gap (the charger only added).
const STALE: Duration = Duration::from_secs(10 * 60);
/// Off its charger, a cell's voltage reads high for this long.
const SETTLES: Duration = Duration::from_secs(30 * 60);

/// Reading `b`, worked out from a voltage, given the last one, its age and how long ago it was on
/// its charger. The voltage is wrong right at the switch: plugged in, a G733's first readings are
/// still the cell's, which the charging curve puts near 0 %; unplugged, it reads high for minutes,
/// which the discharge curve puts near 100 %. So charging never lowers the charge, and it doesn't
/// rise until the cell has settled. After that the voltage sags with the load (a headset playing
/// loud) and recovers: each reading moves it a quarter of the way.
fn settle(last: Option<(Bat, Duration, Option<Duration>)>, mut b: Bat) -> Bat {
    let Some((p, _, charged)) = last.filter(|l| l.1 < STALE || (b.1 && l.0.1)) else { return b };
    b.0 = if b.1 {
        b.0.max(p.0)
    } else if p.1 || charged.is_some_and(|t| t < SETTLES) {
        b.0.min(p.0)
    } else {
        let d = i16::from(b.0) - i16::from(p.0);
        (i16::from(p.0) + d.signum() * ((d.abs() + 3) / 4)) as u8
    };
    b
}

/// A physical device: the USB device its collections hang from.
pub(super) struct Dev {
    /// The USB device's instance id ("USB\VID_046D&PID_0AB5\…").
    pub usb: String,
    pub vid: u16,
    pub pid: u16,
    /// What its USB descriptor calls it ("G733 Gaming Headset").
    pub name: String,
    pub colls: Vec<Coll>,
}

fn wstr(w: &[u16]) -> String {
    String::from_utf16_lossy(&w[..w.iter().position(|&c| c == 0).unwrap_or(w.len())])
}

/// The present HID collections' interface paths, NUL-terminated.
fn hid_paths() -> Vec<Vec<u16>> {
    let g = unsafe { HidD_GetHidGuid() };
    let mut len = 0u32;
    if unsafe { CM_Get_Device_Interface_List_SizeW(&mut len, &g, PCWSTR::null(), CM_GET_DEVICE_INTERFACE_LIST_PRESENT) } != CR_SUCCESS {
        return Vec::new();
    }
    let mut buf = vec![0u16; len as usize + 1];
    if unsafe { CM_Get_Device_Interface_ListW(&g, PCWSTR::null(), &mut buf, CM_GET_DEVICE_INTERFACE_LIST_PRESENT) } != CR_SUCCESS {
        return Vec::new();
    }
    buf.split(|&c| c == 0).filter(|s| !s.is_empty()).map(|s| s.iter().copied().chain([0]).collect()).collect()
}

/// A string property of an interface (`iface`: its path) or else of device node `node`.
fn prop_str(iface: Option<&[u16]>, node: u32, key: &DEVPROPKEY) -> Option<String> {
    let mut buf = [0u16; 400];
    let mut size = (buf.len() * 2) as u32;
    let mut ty = DEVPROPTYPE::default();
    let p = Some(buf.as_mut_ptr().cast::<u8>());
    let r = match iface {
        Some(path) => unsafe { CM_Get_Device_Interface_PropertyW(PCWSTR(path.as_ptr()), key, &mut ty, p, &mut size, 0) },
        None => unsafe { CM_Get_DevNode_PropertyW(node, key, &mut ty, p, &mut size, 0) },
    };
    (r == CR_SUCCESS).then(|| wstr(&buf).trim().to_string()).filter(|s| !s.is_empty())
}

fn node_id(node: u32) -> String {
    let mut buf = [0u16; 400];
    unsafe { _ = CM_Get_Device_IDW(node, &mut buf, 0) };
    wstr(&buf)
}

fn parent(node: u32) -> Option<u32> {
    let mut p = 0;
    (unsafe { CM_Get_Parent(&mut p, node, 0) } == CR_SUCCESS).then_some(p)
}

fn locate(inst: &str) -> Option<u32> {
    let mut node = 0;
    let w: Vec<u16> = inst.encode_utf16().chain([0]).collect();
    (unsafe { CM_Locate_DevNodeW(&mut node, PCWSTR(w.as_ptr()), CM_LOCATE_DEVNODE_NORMAL) } == CR_SUCCESS).then_some(node)
}

/// The USB device a HID collection belongs to (through its interface, "&MI_xx", on a composite
/// device): its node. None for anything not on USB: Bluetooth, the virtual HID collections, a
/// laptop's own I2C keyboard and touchpad.
fn usb_of(inst: &str) -> Option<u32> {
    let mut p = parent(locate(inst)?)?;
    if node_id(p).to_ascii_uppercase().contains("&MI_") {
        p = parent(p)?;
    }
    node_id(p).to_ascii_uppercase().starts_with("USB\\").then_some(p)
}

/// Whether a USB device both plays and records: Windows hangs its audio endpoints under it (under
/// its audio interface), named by their direction.
fn plays_and_records(usb: &str) -> bool {
    fn walk(node: u32, deep: u8, found: &mut [bool; 2]) {
        let mut c = 0;
        let mut r = unsafe { CM_Get_Child(&mut c, node, 0) };
        while r == CR_SUCCESS {
            let id = node_id(c).to_ascii_uppercase();
            found[0] |= id.starts_with("SWD\\MMDEVAPI\\{0.0.0.");
            found[1] |= id.starts_with("SWD\\MMDEVAPI\\{0.0.1.");
            if deep > 0 {
                walk(c, deep - 1, found);
            }
            let mut next = 0;
            r = unsafe { CM_Get_Sibling(&mut next, c, 0) };
            c = next;
        }
    }
    let mut found = [false; 2];
    if let Some(n) = locate(usb) {
        walk(n, 1, &mut found);
    }
    found == [true; 2]
}

/// "VID_046D&PID_0AB5" in an instance id.
fn vid_pid(id: &str) -> Option<(u16, u16)> {
    let u = id.to_ascii_uppercase();
    let hex = |tag: &str| u.find(tag).and_then(|i| u.get(i + tag.len()..i + tag.len() + 4)).and_then(|h| u16::from_str_radix(h, 16).ok());
    Some((hex("VID_")?, hex("PID_")?))
}

/// The USB HID devices, their collections grouped in the device's order.
fn usb_devices() -> Vec<Dev> {
    let mut out: Vec<Dev> = Vec::new();
    for path in hid_paths() {
        let Some(inst) = prop_str(Some(&path), 0, &DEVPKEY_Device_InstanceId) else { continue };
        let Some(node) = usb_of(&inst) else { continue };
        let Some((_, c)) = open_quiet(&path).and_then(|h| preparsed(&h)) else { continue };
        let usb = node_id(node);
        let coll = Coll { path, inst, page: c.UsagePage, usage: c.Usage, in_len: c.InputReportByteLength, out_len: c.OutputReportByteLength, feat_len: c.FeatureReportByteLength };
        match out.iter_mut().find(|d| d.usb == usb) {
            Some(d) => d.colls.push(coll),
            None => {
                let Some((vid, pid)) = vid_pid(&usb) else { continue };
                let name = prop_str(None, node, &DEVPKEY_Device_BusReportedDeviceDesc).unwrap_or_else(|| format!("USB {vid:04X}:{pid:04X}"));
                out.push(Dev { usb, vid, pid, name, colls: vec![coll] });
            }
        }
    }
    for d in &mut out {
        d.colls.sort_by(|a, b| a.inst.cmp(&b.inst));
    }
    out
}

/// What a device is from its collections' (usage page, usage), in the device's order: a headset
/// has a telephony collection (its call buttons); a game controller, a joystick or gamepad one;
/// many headsets' receivers only have volume keys, but they play and record (`headset`);
/// otherwise its first keyboard or mouse (a mouse's receiver adds a keyboard for its macros after
/// it, a keyboard's a mouse). None: not a peripheral to list (an RGB controller, a UPS, a hub).
fn kind(colls: &[(u16, u16)], headset: impl Fn() -> bool) -> Option<BtKind> {
    if colls.iter().any(|&(p, _)| p == 0x0B) {
        return Some(BtKind::Audio);
    }
    if colls.iter().any(|&c| matches!(c, (1, 4 | 5))) {
        return Some(BtKind::Gamepad);
    }
    if headset() {
        return Some(BtKind::Audio);
    }
    colls.iter().find_map(|&c| match c {
        (1, 6) => Some(BtKind::Keyboard),
        (1, 2) => Some(BtKind::Mouse),
        _ => None,
    })
}

/// Whether a USB device that plays and records is something else than a headset, by its name: a
/// motherboard's own sound ("USB Audio"), a microphone with a headphone jack, a dock, a monitor.
/// ponytail: a list of words; a device it misses shows as headphones without battery.
fn not_worn(name: &str) -> bool {
    const PARTS: &[&str] = &[
        "usb audio", "realtek", "camera", "webcam", "microphone", "interface", "monitor", "display", "mixer", "speaker", "soundbar", "sound blaster", "capture", "docking", "scarlett", "yeti", "quadcast", "snowball", "goxlr",
    ];
    let n = name.to_lowercase();
    PARTS.iter().any(|p| n.contains(p)) || n.split(|c: char| !c.is_alphanumeric()).any(|w| matches!(w, "cam" | "mic" | "dac" | "amp" | "dock" | "hub"))
}

/// A row of [`devices`], and whether its battery was read just now.
fn row(name: &str, kind: BtKind, l: Option<&Last>, now: bool) -> (BtDevice, bool) {
    (BtDevice { name: name.into(), connected: true, kind, battery: l.map(|l| l.bat.0), charging: l.is_some_and(|l| l.bat.1), approx: l.is_some_and(|l| l.bat.2) }, now)
}

/// The collection HID++ is spoken on, on a Logitech device no other of its families knows.
fn hidpp_coll(d: &Dev, known: Option<BtKind>) -> Option<&Coll> {
    d.colls.iter().find(|c| known.is_none() && d.vid == 0x046D && c.page >= 0xFF00 && c.out_len == 20)
}

/// The peripherals among the USB devices: each with what its family knows it to be, and what it is.
fn peripherals() -> Vec<(Dev, Option<BtKind>, BtKind)> {
    let of = |d: &Dev| kind(&d.colls.iter().map(|c| (c.page, c.usage)).collect::<Vec<_>>(), || !not_worn(&d.name) && plays_and_records(&d.usb));
    usb_devices()
        .into_iter()
        .filter_map(|d| {
            let known = brands::kind(&d);
            let kind = known.or_else(|| of(&d))?;
            Some((d, known, kind))
        })
        .collect()
}

/// What a device answered, by who asks it.
enum Answer {
    /// Royal Kludge's: its model's name and kind.
    Rk(&'static str, BtKind, Option<Bat>),
    Hidpp(Vec<Found>),
    Maker(Option<brands::Read>),
}

/// `topping`: a G733's, see [`devices`].
fn ask(d: &Dev, known: Option<BtKind>, kind: BtKind, topping: bool, switch: bool) -> Answer {
    if let Some(&(.., name, kind)) = brands::rk::RK.iter().find(|m| (m.0, m.1) == (d.vid, d.pid)) {
        return Answer::Rk(name, kind, d.colls.iter().filter(|c| c.is(0xFF00, 1) && c.feat_len == 64).find_map(brands::rk::rk));
    }
    match hidpp_coll(d, known) {
        Some(c) => Answer::Hidpp(brands::hidpp::hidpp(d, c, kind, topping)),
        None => Answer::Maker(brands::read(d, switch)),
    }
}

/// The headsets plugged in whose battery can only be read by switching their receiver to another
/// mode (what `devices(true)` does), by their name. Quick: none is asked anything.
pub fn switched() -> Vec<String> {
    usb_devices().iter().filter(|d| brands::switched(d)).map(|d| brands::nice(&d.name, d.vid)).collect()
}

/// The connected USB peripherals and their battery (none read: their last reading, if any).
/// `switch`: also of the headsets of [`switched`]. Blocks: a few queries per device, all the
/// devices at once (one that says nothing takes seconds, and doesn't hold up the rest).
pub fn devices(switch: bool) -> Vec<BtDevice> {
    let mut rows = Vec::new();
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    let mut present = Vec::new();
    // G HUB's readings, asked once, when a Logitech device of its own (not a receiver) is there.
    let mut gh: Option<Vec<(u16, u8, bool)>> = None;
    let behind = |key: &str, usb: &str| key.rsplit_once('/').is_some_and(|k| k.0 == usb);
    let all = peripherals();
    let answers: Vec<Option<Answer>> = std::thread::scope(|t| {
        let asks: Vec<_> = all
            .iter()
            .map(|&(ref d, known, kind)| {
                // A G733 charging: whether its last reading got past the top of the charging curve.
                let topping = last.get(&format!("{}/255", d.usb)).is_some_and(|l| l.bat.1 && l.bat.0 >= 84);
                t.spawn(move || ask(d, known, kind, topping, switch))
            })
            .collect();
        asks.into_iter().map(|a| a.join().ok()).collect()
    });
    for (&(ref d, _, kind), answer) in all.iter().zip(answers) {
        present.push(d.usb.clone());
        // Several devices may be behind it: the ones it doesn't tell of now are asleep, or gone.
        let mut shared = false;
        let found: Vec<Found> = match answer {
            Some(Answer::Rk(name, kind, battery)) => vec![Found { name: Some(name.into()), kind: Some(kind), battery, ..Default::default() }],
            Some(Answer::Hidpp(mut found)) => {
                // A receiver (Unifying, Lightspeed, Bolt: product ids 0xC5xx) lists what is paired to
                // it and on; anything else is the device itself (a wireless headset's own receiver
                // answers for it: nothing while it's off).
                shared = d.pid & 0xFF00 == 0xC500;
                if !shared && !found.is_empty() {
                    // On (it answered), G HUB's own reading when it runs: the number its window shows.
                    if let Some(g) = gh.get_or_insert_with(ghub::batteries).iter().find(|g| g.0 == d.pid) {
                        (found[0].battery, found[0].volt) = (Some((g.1, g.2, false)), false);
                    }
                }
                found
            }
            Some(Answer::Maker(Some(r))) => {
                shared = r.shared;
                // A headset without a battery to tell is off.
                let here = r.hits.into_iter().filter(|h| h.bat.is_some() || h.kind.unwrap_or(kind) != BtKind::Audio);
                here.map(|h| Found { slot: h.slot, name: h.name, kind: h.kind, battery: h.bat, volt: false }).collect()
            }
            _ if last.iter().any(|(k, l)| l.shared && behind(k, &d.usb)) => {
                shared = true;
                Vec::new()
            }
            _ => vec![Found { battery: d.colls.iter().find_map(hid_battery), ..Default::default() }],
        };
        let mut told = Vec::new();
        for f in found {
            let key = format!("{}/{}", d.usb, f.slot);
            let kind = f.kind.unwrap_or(kind);
            let name = f.name.unwrap_or_else(|| brands::nice(&d.name, d.vid));
            if let Some(b) = f.battery {
                let p = last.get(&key);
                let bat = if f.volt { settle(p.map(|l| (l.bat, l.at.elapsed(), l.charged.map(|t| t.elapsed()))), b) } else { b };
                let now = Instant::now();
                let charged = if bat.1 { Some(now) } else { p.and_then(|l| l.charged) };
                last.insert(key.clone(), Last { bat, at: now, charged, name: name.clone(), kind, shared });
            }
            let l = last.get(&key).filter(|l| kind != BtKind::Audio || l.at.elapsed() < KEPT);
            rows.push(row(&name, kind, l, f.battery.is_some()));
            told.push(key);
        }
        if shared {
            let quiet = last.iter().filter(|(k, l)| behind(k, &d.usb) && !told.contains(k) && l.kind != BtKind::Audio && l.at.elapsed() < KEPT);
            rows.extend(quiet.map(|(_, l)| row(&l.name, l.kind, Some(l), false)));
        }
    }
    // A device turned off keeps its last reading while its receiver is plugged in (a headset
    // turned off and on again on its charger doesn't start over from its first reading).
    last.retain(|k, _| present.iter().any(|p| behind(k, p)));
    brands::keep(&present);
    once(rows)
}

/// A device on its cable is there twice, as itself and as its receiver, which no longer hears it:
/// the one that answers is the one to show.
fn once(rows: Vec<(BtDevice, bool)>) -> Vec<BtDevice> {
    let read: Vec<String> = rows.iter().filter(|r| r.1).map(|r| r.0.name.clone()).collect();
    rows.into_iter().filter(|r| r.1 || !read.contains(&r.0.name)).map(|r| r.0).collect()
}

/// The battery a collection declares with the HID battery strength usage (Generic Device Controls
/// 0x20) or the Battery System's state of charge (0x65), read with a get feature / input report.
fn hid_battery(c: &Coll) -> Option<Bat> {
    let h = open_quiet(&c.path)?;
    let (pp, cp) = preparsed(&h)?;
    for (ty, len, n) in [(HidP_Feature, cp.FeatureReportByteLength, cp.NumberFeatureValueCaps), (HidP_Input, cp.InputReportByteLength, cp.NumberInputValueCaps)] {
        if n == 0 || len == 0 {
            continue;
        }
        let mut vc = vec![HIDP_VALUE_CAPS::default(); n as usize];
        let mut n = n;
        if unsafe { HidP_GetValueCaps(ty, vc.as_mut_ptr(), &mut n, pp.0) }.is_err() {
            continue;
        }
        for v in &vc[..n as usize] {
            let usage = unsafe { if v.IsRange { v.Anonymous.Range.UsageMin } else { v.Anonymous.NotRange.Usage } };
            if !matches!((v.UsagePage, usage), (0x06, 0x20) | (0x85, 0x65)) {
                continue;
            }
            let mut buf = vec![0u8; len as usize];
            buf[0] = v.ReportID;
            let ok = unsafe { if ty == HidP_Feature { HidD_GetFeature(h.0, buf.as_mut_ptr().cast(), len as u32) } else { HidD_GetInputReport(h.0, buf.as_mut_ptr().cast(), len as u32) } };
            let mut val = 0u32;
            if ok && unsafe { HidP_GetUsageValue(ty, v.UsagePage, Some(v.LinkCollection), usage, &mut val, pp.0, &buf) }.is_ok() {
                return Some((scale(val, v.LogicalMin, v.LogicalMax), false, false));
            }
        }
    }
    None
}

/// A value in its logical range as a percentage (a range that isn't one: already %).
fn scale(val: u32, lo: i32, hi: i32) -> u8 {
    let (lo, hi) = if hi > lo { (i64::from(lo), i64::from(hi)) } else { (0, 100) };
    ((i64::from(val) - lo).clamp(0, hi - lo) * 100 / (hi - lo)) as u8
}

/// What one device answered.
#[derive(Default)]
pub(super) struct Found {
    /// Its device index on its receiver (0xFF: the device itself).
    pub slot: u8,
    pub name: Option<String>,
    pub kind: Option<BtKind>,
    pub battery: Option<Bat>,
    /// The battery is worked out from its voltage (see [`settle`]).
    pub volt: bool,
}

/// XInput's controllers (an Xbox controller on its wireless adapter, or wired: not HID, so not in
/// [`devices`]): their battery goes to a game controller already in `v` without one (the same pad,
/// over Bluetooth), else they are a device of their own. XInput only has four levels, `approx`: with
/// one pad there, its percentage and whether it charges are Windows.Gaming.Input's.
pub fn pads(v: &mut Vec<BtDevice>) {
    let mut found: Vec<Option<Bat>> = Vec::new();
    for i in 0..4 {
        let mut caps = XINPUT_CAPABILITIES::default();
        if unsafe { XInputGetCapabilities(i, XINPUT_FLAG(0), &mut caps) } != 0 {
            continue;
        }
        let mut b = XINPUT_BATTERY_INFORMATION::default();
        let battery = (unsafe { XInputGetBatteryInformation(i, BATTERY_DEVTYPE_GAMEPAD, &mut b) } == 0)
            .then_some(b)
            .filter(|b| matches!(b.BatteryType, BATTERY_TYPE_ALKALINE | BATTERY_TYPE_NIMH))
            .map(|b| ([5, 20, 50, 100][(b.BatteryLevel.0 as usize).min(3)], false, true));
        found.push(battery);
    }
    // More than one: nothing says which is which.
    if let [Some(b)] = &mut found[..]
        && let [exact] = xbox()[..]
    {
        *b = exact;
    }
    // The same pad, already read.
    let told = v.iter().any(|d| d.kind == BtKind::Gamepad && d.battery.is_some() && ["Xbox", "Raikiri"].iter().any(|n| d.name.contains(n)));
    for b in found {
        let (battery, charging, approx) = b.map_or((None, false, false), |b| (Some(b.0), b.1, b.2));
        let pad = v.iter().any(|d| d.kind == BtKind::Gamepad);
        match v.iter_mut().find(|d| d.kind == BtKind::Gamepad && d.battery.is_none()) {
            Some(d) => (d.battery, d.charging, d.approx) = (battery, charging, approx),
            // ponytail: matched by kind only; a second pad that is also HID gets a row of its own.
            None if battery.is_some() && !told || !pad => v.push(BtDevice { name: "Xbox Controller".into(), connected: true, kind: BtKind::Gamepad, battery, charging, approx }),
            None => {}
        }
    }
}

/// The Xbox controllers' batteries, as Windows.Gaming.Input has them (the 360's has none there).
fn xbox() -> Vec<Bat> {
    let list = || RawGameController::RawGameControllers().map(|v| v.into_iter().collect::<Vec<_>>()).unwrap_or_default();
    // It fills up shortly after its first use.
    static FIRST: std::sync::Once = std::sync::Once::new();
    FIRST.call_once(|| {
        _ = list();
        std::thread::sleep(Duration::from_millis(400));
    });
    let read = |g: RawGameController| {
        if g.HardwareVendorId().ok()? != 0x045E || matches!(g.HardwareProductId().ok()?, 0x028E | 0x0719 | 0x02A1) {
            return None;
        }
        let r = g.TryGetBatteryReport().ok()?;
        let full = r.FullChargeCapacityInMilliwattHours().ok()?.Value().ok()?;
        let left = r.RemainingCapacityInMilliwattHours().ok()?.Value().ok()?;
        let charging = r.Status().is_ok_and(|s| s == BatteryStatus::Charging);
        (full > 0).then(|| ((i64::from(left.clamp(0, full)) * 100 / i64::from(full)) as u8, charging, false))
    };
    list().into_iter().filter_map(read).collect()
}

/// The vendor and product of a Bluetooth HID collection: the last four digits of each in
/// "HID\{00001124-…}_VID&0002054C_PID&0CE6\…".
fn bt_ids(inst: &str) -> Option<(u16, u16)> {
    let u = inst.to_ascii_uppercase();
    if !u.contains("{00001124-") && !u.contains("{00001812-") {
        return None;
    }
    let hex = |tag: &str| {
        let t = &u[u.find(tag)? + tag.len()..];
        let n = t.find(|c: char| !c.is_ascii_hexdigit()).unwrap_or(t.len());
        u16::from_str_radix(t.get(n.checked_sub(4)?..n)?, 16).ok()
    };
    Some((hex("VID&")?, hex("PID&")?))
}

/// The container (Windows' "one physical device") a device node is in.
fn container_of(node: u32) -> Option<GUID> {
    let (mut g, mut size, mut ty) = (GUID::zeroed(), size_of::<GUID>() as u32, DEVPROPTYPE::default());
    let p = Some((&raw mut g).cast::<u8>());
    (unsafe { CM_Get_DevNode_PropertyW(node, &DEVPKEY_Device_ContainerId, &mut ty, p, &mut size, 0) } == CR_SUCCESS).then_some(g)
}

/// The battery of the Bluetooth game controller in `container` (Sony's, Nintendo's, 8BitDo's,
/// HORI's), from its own reports. Many only have it there once a game or Steam has started them.
pub(super) fn bt_battery(container: GUID) -> Option<Bat> {
    let mut dev: Option<Dev> = None;
    for path in hid_paths() {
        let Some(inst) = prop_str(Some(&path), 0, &DEVPKEY_Device_InstanceId) else { continue };
        let Some((vid, pid)) = bt_ids(&inst) else { continue };
        if !matches!(vid, 0x054C | 0x057E | 0x2DC8 | 0x0F0D) || locate(&inst).and_then(container_of) != Some(container) {
            continue;
        }
        let Some((_, c)) = open_quiet(&path).and_then(|h| preparsed(&h)) else { continue };
        let usb = inst.clone();
        let coll = Coll { path, inst, page: c.UsagePage, usage: c.Usage, in_len: c.InputReportByteLength, out_len: c.OutputReportByteLength, feat_len: c.FeatureReportByteLength };
        dev.get_or_insert_with(|| Dev { usb, vid, pid, name: String::new(), colls: Vec::new() }).colls.push(coll);
    }
    let d = dev.filter(|d| d.colls.iter().any(|c| c.is(1, 4) || c.is(1, 5)))?;
    brands::read(&d, false)?.hits.into_iter().find_map(|h| h.bat)
}

/// Sends on its channel whenever a HID collection comes or goes (a peripheral or receiver plugged
/// in or out: Windows' device notifications, no polling), until dropped.
pub struct Watch {
    h: HCMNOTIFICATION,
    _tx: Box<Sender<()>>,
}

// The handle is only used to unregister.
unsafe impl Send for Watch {}

impl Drop for Watch {
    fn drop(&mut self) {
        // Waits for a callback in flight, so the box outlives it.
        unsafe { _ = CM_Unregister_Notification(self.h) };
    }
}

pub fn watch(tx: Sender<()>) -> Option<Watch> {
    unsafe extern "system" fn cb(_: HCMNOTIFICATION, ctx: *const core::ffi::c_void, _: CM_NOTIFY_ACTION, _: *const CM_NOTIFY_EVENT_DATA, _: u32) -> u32 {
        _ = unsafe { &*ctx.cast::<Sender<()>>() }.send(());
        0
    }
    let mut f = CM_NOTIFY_FILTER { cbSize: size_of::<CM_NOTIFY_FILTER>() as u32, FilterType: CM_NOTIFY_FILTER_TYPE_DEVICEINTERFACE, ..Default::default() };
    f.u.DeviceInterface.ClassGuid = unsafe { HidD_GetHidGuid() };
    let tx = Box::new(tx);
    let mut h = HCMNOTIFICATION::default();
    (unsafe { CM_Register_Notification(&f, Some(std::ptr::from_ref(&*tx).cast()), Some(cb), &mut h) } == CR_SUCCESS).then(|| Watch { h, _tx: tx })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds() {
        // G733: consumer controls, telephony, vendor.
        let kind = |c: &[(u16, u16)]| super::kind(c, || false);
        assert_eq!(kind(&[(0x0C, 1), (0x0B, 5), (0xFF43, 0x202)]), Some(BtKind::Audio));
        // A mouse whose receiver adds keyboards; a keyboard that adds a mouse.
        assert_eq!(kind(&[(1, 2), (1, 6), (0x0C, 1)]), Some(BtKind::Mouse));
        assert_eq!(kind(&[(1, 6), (0x0C, 1), (1, 2)]), Some(BtKind::Keyboard));
        assert_eq!(kind(&[(1, 5)]), Some(BtKind::Gamepad));
        // An RGB controller.
        assert_eq!(kind(&[(0xFF00, 1), (0xFF00, 2)]), None);
        // A headset's receiver with only volume keys (and a keyboard for them): it plays and
        // records. A controller with a headphone jack is still a controller.
        assert_eq!(super::kind(&[(0x0C, 1), (1, 6)], || true), Some(BtKind::Audio));
        assert_eq!(super::kind(&[(1, 5)], || true), Some(BtKind::Gamepad));
        assert!(["USB Audio", "Blue Yeti", "HD Pro Webcam C920", "Fifine Mic"].iter().all(|n| not_worn(n)));
        assert!(!["OXS Storm G2", "Dynamic Headset", "Wireless Gaming Headset"].iter().any(|n| not_worn(n)));
        assert_eq!(vid_pid("USB\\VID_046D&PID_0AB5\\6&28CF390B&0&9"), Some((0x046D, 0x0AB5)));
        // A DualSense on Bluetooth, an 8BitDo on Low Energy; one on USB isn't.
        assert_eq!(bt_ids("HID\\{00001124-0000-1000-8000-00805F9B34FB}_VID&0002054C_PID&0CE6\\8&1&0&0000"), Some((0x054C, 0x0CE6)));
        assert_eq!(bt_ids("HID\\{00001812-0000-1000-8000-00805f9b34fb}_DEV_VID&022dc8_PID&6012_REV&0001\\9&1"), Some((0x2DC8, 0x6012)));
        assert_eq!(bt_ids("HID\\VID_054C&PID_0CE6&MI_03\\8&1"), None);
    }

    #[test]
    fn batteries() {
        // At 68 %: plugged in, the first reading (2 %) doesn't drop it; unplugged, the high
        // reading (100 %) doesn't lift it, nor any for a while; after a gap, as read.
        let at = |m: u64| Duration::from_secs(m * 60);
        let s = |p: u8, pc: bool, b: u8, bc: bool, mins: u64| settle(Some(((p, pc, false), at(mins), None)), (b, bc, false)).0;
        assert_eq!((s(68, false, 2, true, 1), s(68, true, 100, false, 1), s(68, true, 75, true, 1), s(40, true, 95, false, 30)), (68, 68, 75, 95));
        assert_eq!(settle(Some(((68, false, false), at(1), Some(at(20)))), (90, false, false)).0, 68);
        // In use a sag moves it a quarter of the way, and it comes back.
        assert_eq!((s(68, false, 60, false, 1), s(66, false, 70, false, 1), s(69, false, 70, false, 1), s(5, false, 0, false, 1)), (66, 67, 70, 3));
        assert_eq!(settle(None, (100, false, false)).0, 100);
        // Turned off and on again on its charger, however long after: it goes on from 45 %.
        assert_eq!(s(45, true, 2, true, 60), 45);
        assert_eq!(scale(128, 0, 255), 50);
        assert_eq!(scale(70, 0, 0), 70);
    }

    #[test]
    fn on_its_cable() {
        let r = |name: &str, battery, now| (BtDevice { name: name.into(), connected: true, kind: BtKind::Mouse, battery, charging: now, approx: false }, now);
        // The receiver's row, not heard now, gives way to the cable's; another device's stays.
        let v = once(vec![r("Viper", Some(40), false), r("Viper", Some(42), true), r("K70", None, false)]);
        assert_eq!(v.iter().map(|d| (d.name.as_str(), d.battery)).collect::<Vec<_>>(), [("Viper", Some(42)), ("K70", None)]);
    }

    /// What this PC has: `cargo test -p zlagdock-core peripherals_here -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn peripherals_here() {
        for d in usb_devices() {
            println!("{} {:04X}:{:04X} {:?}", d.usb, d.vid, d.pid, d.name);
            for c in &d.colls {
                println!("    {:04X}/{:04X} in {} out {} feat {} {}", c.page, c.usage, c.in_len, c.out_len, c.feat_len, c.inst);
            }
        }
        let t = Instant::now();
        println!("switched: {:?}", switched());
        let mut v = devices(false);
        pads(&mut v);
        println!("{:?}", t.elapsed());
        for d in v {
            println!("{d:?}");
        }
    }
}
