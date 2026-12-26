//! Bluetooth: the radio and how many devices are connected (the tray's Bluetooth icon, kept up to
//! date by [`watch`]), and the devices themselves, with their battery when Windows knows it (its
//! panel, read only while it's open: [`devices`]). Windows 11 draws its own Bluetooth state inside
//! its taskbar's Quick Settings, so with Z LAG Dock as the shell nothing else shows it.
//! Everything here blocks (WinRT): call it from a worker thread with COM (MTA).
use crate::sources::toggles;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::time::Duration;
use windows::Devices::Bluetooth::{BluetoothConnectionStatus, BluetoothDevice, BluetoothLEDevice};
use windows::Devices::Enumeration::{DeviceInformation, DeviceInformationKind, DeviceInformationUpdate, DeviceWatcher};
use windows::Devices::Radios::{Radio, RadioKind};
use windows::Foundation::{IPropertyValue, TypedEventHandler};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::core::{GUID, HSTRING, IInspectable, Interface, RuntimeType};
use windows_collections::IIterable;

/// The tray icon's state.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct BtNow {
    /// The radio: on, off, None without one (the icon hides).
    pub radio: Option<bool>,
    /// Devices connected now (a device that is both classic and Low Energy counts once).
    pub connected: u32,
}

/// What a device is, for its icon in the panel (from its class of device, or its Low Energy
/// appearance).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum BtKind {
    #[default]
    Other,
    Audio,
    Keyboard,
    Mouse,
    Gamepad,
    Phone,
    Computer,
}

#[derive(Clone, PartialEq, Debug)]
pub struct BtDevice {
    pub name: String,
    pub connected: bool,
    pub kind: BtKind,
    /// Its battery (%), when the device reports it to Windows (connected ones only), or answers
    /// sources::receiver.
    pub battery: Option<u8>,
    /// On its charger (Windows doesn't say it for Bluetooth, only some game controllers do).
    pub charging: bool,
    /// `battery` is only a level (XInput's empty, low, medium, full), not the device's figure.
    pub approx: bool,
}

const IS_CONNECTED: &str = "System.Devices.Aep.IsConnected";
const CONTAINER: &str = "System.Devices.Aep.ContainerId";
const COD_MAJOR: &str = "System.Devices.Aep.Bluetooth.Cod.Major";
const COD_MINOR: &str = "System.Devices.Aep.Bluetooth.Cod.Minor";
const LE_CATEGORY: &str = "System.Devices.Aep.Bluetooth.Le.Appearance.Category";
const LE_SUB: &str = "System.Devices.Aep.Bluetooth.Le.Appearance.Subcategory";
/// The battery level Windows' Settings shows for a Bluetooth device (a byte, %), on one of the PnP
/// device nodes of the device's container (its hands-free or HID service).
const BATTERY: &str = "{104EA319-6EE2-4701-BD47-8DDBF425BBE5} 2";

/// The AQS selectors for classic and Low Energy devices: paired ones, or connected ones.
fn selectors(paired: bool) -> Vec<HSTRING> {
    let (a, b) = if paired {
        (BluetoothDevice::GetDeviceSelectorFromPairingState(true), BluetoothLEDevice::GetDeviceSelectorFromPairingState(true))
    } else {
        let c = BluetoothConnectionStatus::Connected;
        (BluetoothDevice::GetDeviceSelectorFromConnectionStatus(c), BluetoothLEDevice::GetDeviceSelectorFromConnectionStatus(c))
    };
    [a, b].into_iter().flatten().collect()
}

fn props(keys: &[&str]) -> IIterable<HSTRING> {
    keys.iter().map(|k| HSTRING::from(*k)).collect::<Vec<_>>().into()
}

/// Property `key` of `d` as a property value (None: missing or empty).
fn prop(d: &DeviceInformation, key: &str) -> Option<IPropertyValue> {
    d.Properties().ok()?.Lookup(&HSTRING::from(key)).ok()?.cast::<IPropertyValue>().ok()
}

/// A number whatever its width (the properties are bytes, words or dwords).
fn num(v: &IPropertyValue) -> Option<u32> {
    v.GetUInt32().ok().or_else(|| v.GetUInt8().ok().map(u32::from)).or_else(|| v.GetUInt16().ok().map(u32::from)).or_else(|| v.GetInt32().ok().and_then(|n| u32::try_from(n).ok()))
}

/// "{XXXXXXXX-XXXX-XXXX-XXXX-XXXXXXXXXXXX}", as AQS takes a container id.
fn braced(g: GUID) -> String {
    let d = g.data4;
    format!("{{{:08X}-{:04X}-{:04X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}}}", g.data1, g.data2, g.data3, d[0], d[1], d[2], d[3], d[4], d[5], d[6], d[7])
}

/// The devices `selectors(paired)` finds, with `keys`, one per container (a device that is both
/// classic and Low Energy shows up twice: the first one wins, merged as connected if either is).
fn find(paired: bool, keys: &[&str]) -> Vec<(DeviceInformation, Option<GUID>, bool)> {
    let p = props(keys);
    let mut out: Vec<(DeviceInformation, Option<GUID>, bool)> = Vec::new();
    for sel in selectors(paired) {
        let Ok(list) = DeviceInformation::FindAllAsyncAqsFilterAndAdditionalProperties(&sel, &p).and_then(|a| a.join()) else { continue };
        for d in &list {
            let c = prop(&d, CONTAINER).and_then(|v| v.GetGuid().ok());
            let on = prop(&d, IS_CONNECTED).and_then(|v| v.GetBoolean().ok()).unwrap_or(!paired);
            match out.iter_mut().find(|(_, x, _)| c.is_some() && *x == c) {
                Some(e) => e.2 |= on,
                None => out.push((d, c, on)),
            }
        }
    }
    out
}

/// The radio and how many devices are connected. Blocks.
pub fn now() -> BtNow {
    let radio = toggles::bluetooth_radio();
    let connected = if radio == Some(true) { find(false, &[CONTAINER]).len() as u32 } else { 0 };
    BtNow { radio, connected }
}

/// Connected devices (and with `paired`, the paired ones that aren't), connected first, by name;
/// with `battery`, their battery when Windows or a game controller itself has it. Blocks (one query per connected device for
/// its battery): only while the panel is open.
pub fn devices(paired: bool, battery: bool) -> Vec<BtDevice> {
    let keys = [IS_CONNECTED, CONTAINER, COD_MAJOR, COD_MINOR, LE_CATEGORY, LE_SUB];
    let mut v: Vec<BtDevice> = find(true, &keys)
        .into_iter()
        .filter(|(_, _, on)| *on || paired)
        .map(|(d, c, on)| {
            let n = |k: &str| prop(&d, k).and_then(|v| num(&v));
            let kind = kind(n(COD_MAJOR), n(COD_MINOR), n(LE_CATEGORY), n(LE_SUB));
            // Windows', else a game controller's own.
            let b = c.filter(|_| on && battery).and_then(|c| battery_of(c).map(|p| (p, false, false)).or_else(|| super::receiver::bt_battery(c)));
            let (battery, charging, approx) = b.map_or((None, false, false), |b| (Some(b.0), b.1, b.2));
            BtDevice { name: d.Name().map(|s| s.to_string()).unwrap_or_default(), connected: on, kind, battery, charging, approx }
        })
        .collect();
    v.sort_by(|a, b| b.connected.cmp(&a.connected).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    v
}

/// The battery Windows reports for the device in `container` (the first of its nodes that has one).
fn battery_of(container: GUID) -> Option<u8> {
    let aqs = HSTRING::from(format!("System.Devices.ContainerId:=\"{}\"", braced(container)));
    let list = DeviceInformation::FindAllAsyncWithKindAqsFilterAndAdditionalProperties(&aqs, &props(&[BATTERY]), DeviceInformationKind::Device).and_then(|a| a.join()).ok()?;
    (&list).into_iter().find_map(|d| prop(&d, BATTERY).and_then(|v| num(&v))).map(|p| p.min(100) as u8)
}

/// Bluetooth's class of device (major, minor: the 6-bit minor field) or Low Energy appearance
/// (category, subcategory) as a kind.
fn kind(major: Option<u32>, minor: Option<u32>, le: Option<u32>, le_sub: Option<u32>) -> BtKind {
    let minor = minor.unwrap_or(0);
    match (major, le) {
        (Some(1), _) => BtKind::Computer,
        (Some(2), _) => BtKind::Phone,
        (Some(4), _) => BtKind::Audio,
        // Peripheral: keyboard / pointing bits, then joystick or gamepad.
        (Some(5), _) if minor & 0x0F == 1 || minor & 0x0F == 2 => BtKind::Gamepad,
        (Some(5), _) if minor & 0x30 == 0x10 => BtKind::Keyboard,
        (Some(5), _) if minor & 0x30 == 0x20 => BtKind::Mouse,
        (_, Some(1)) => BtKind::Phone,
        (_, Some(2)) => BtKind::Computer,
        // HID: keyboard, mouse, joystick, gamepad.
        (_, Some(15)) => match le_sub {
            Some(1) => BtKind::Keyboard,
            Some(2) => BtKind::Mouse,
            Some(3 | 4) => BtKind::Gamepad,
            _ => BtKind::Other,
        },
        // Audio sink / source, wearable audio device.
        (_, Some(33 | 34 | 37)) => BtKind::Audio,
        _ => BtKind::Other,
    }
}

/// A handler that wakes the watch thread.
fn ping<S: RuntimeType + 'static, A: RuntimeType + 'static>(tx: &Sender<()>) -> TypedEventHandler<S, A> {
    let tx = tx.clone();
    TypedEventHandler::new(move |_, _| {
        _ = tx.send(());
        Ok(())
    })
}

/// Calls `on` with the state now, then on every change: the radio turned on or off (its
/// `StateChanged`), a paired device connected, disconnected, paired or removed (a `DeviceWatcher`
/// asked for their connected state). No polling: the thread sleeps until Windows says something
/// changed. Once; runs for good.
pub fn watch(on: fn(BtNow)) {
    static ON: AtomicBool = AtomicBool::new(false);
    if ON.swap(true, Ordering::AcqRel) {
        return;
    }
    std::thread::spawn(move || {
        unsafe { _ = CoInitializeEx(None, COINIT_MULTITHREADED) };
        let (tx, rx) = channel::<()>();
        // Kept alive here: dropping them would stop their events.
        let radios: Vec<Radio> =
            toggles::radio_list().into_iter().filter(|r| r.Kind().is_ok_and(|k| k == RadioKind::Bluetooth)).filter(|r| r.StateChanged(&ping::<Radio, IInspectable>(&tx)).is_ok()).collect();
        let keys = props(&[IS_CONNECTED]);
        let watchers: Vec<DeviceWatcher> = selectors(true)
            .iter()
            .filter_map(|sel| {
                let w = DeviceInformation::CreateWatcherAqsFilterAndAdditionalProperties(sel, &keys).ok()?;
                w.Added(&ping::<DeviceWatcher, DeviceInformation>(&tx)).ok()?;
                w.Updated(&ping::<DeviceWatcher, DeviceInformationUpdate>(&tx)).ok()?;
                w.Removed(&ping::<DeviceWatcher, DeviceInformationUpdate>(&tx)).ok()?;
                w.Start().ok()?;
                Some(w)
            })
            .collect();
        let mut last = None;
        loop {
            let n = now();
            if last != Some(n) {
                on(n);
                last = Some(n);
            }
            // A watcher's first enumeration and a connection fire bursts: coalesced.
            if rx.recv().is_err() {
                break;
            }
            std::thread::sleep(Duration::from_millis(400));
            while rx.try_recv().is_ok() {}
        }
        drop((radios, watchers));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds() {
        assert_eq!(kind(Some(4), Some(1), None, None), BtKind::Audio); // a headset
        assert_eq!(kind(Some(5), Some(0x10), None, None), BtKind::Keyboard);
        assert_eq!(kind(Some(5), Some(0x20), None, None), BtKind::Mouse);
        assert_eq!(kind(Some(5), Some(0x02), None, None), BtKind::Gamepad);
        assert_eq!(kind(None, None, Some(15), Some(2)), BtKind::Mouse);
        assert_eq!(kind(None, None, Some(37), Some(1)), BtKind::Audio);
        assert_eq!(kind(None, None, None, None), BtKind::Other);
    }

    #[test]
    fn container_ids() {
        let g = GUID { data1: 0x5e03035c, data2: 0x485d, data3: 0x589f, data4: [0xa5, 0x34, 0x54, 0x04, 0xdf, 0x0a, 0x7b, 0x9a] };
        assert_eq!(braced(g), "{5E03035C-485D-589F-A534-5404DF0A7B9A}");
    }
}
