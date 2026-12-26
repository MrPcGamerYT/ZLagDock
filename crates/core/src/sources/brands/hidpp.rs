//! Logitech's HID++: the receivers (Lightspeed, Unifying, Bolt, Nano) and what is paired to them,
//! and the devices on their own receiver or cable. Its other protocols: `logitech`.
use super::*;
use crate::sources::receiver::Found;
use std::cell::Cell;

/// Our HID++ software ids (the low nibble of the function byte), one after another: they tell our
/// answers from those to other software (G HUB's 0x0D, and 0x0B), and from a late one to our
/// last request: ROOT's answers don't say which feature they are about.
const SW: [u8; 5] = [0x0E, 0x0F, 0x0C, 0x0A, 0x09];

/// Which HID++ a device on a receiver speaks; one off or an empty slot has none.
#[derive(Clone, Copy, PartialEq)]
enum Speaks {
    V1,
    V2,
}

/// Why a request got nothing: an error for an answer, or none at all.
#[derive(Clone, Copy, PartialEq, Debug)]
enum No {
    Refused,
    Silent,
}

/// A Logitech device or receiver opened for queries: its long reports (20 bytes) and, where it has
/// them, its short ones (7 bytes: HID++ 1.0's, and a receiver's errors).
struct Hidpp {
    long: Io,
    short: Option<Io>,
    /// The USB product: whose voltage curve.
    pid: u16,
    /// See [`adc`].
    topping: bool,
    /// The next of [`SW`].
    sw: Cell<usize>,
}

impl Hidpp {
    /// The function byte of `func` for a new request.
    fn function(&self, func: u8) -> u8 {
        let i = self.sw.get();
        self.sw.set((i + 1) % SW.len());
        func << 4 | SW[i]
    }

    /// Feature index `feat`'s function `func` on device `dev` with `params`: its answer's 16
    /// bytes. Asked twice, 500 ms each: a device just woken up may miss the first.
    fn call(&self, dev: u8, feat: u8, func: u8, params: &[u8]) -> Result<[u8; 16], No> {
        for _ in 0..2 {
            let f = self.function(func);
            let mut req = [0u8; 20];
            req[..4].copy_from_slice(&[0x11, dev, feat, f]);
            req[4..4 + params.len()].copy_from_slice(params);
            if self.long.write(&req).is_none() {
                break;
            }
            if let Some(r) = self.hear(500, |r| answer(r, dev, feat, f)) {
                return r;
            }
        }
        Err(No::Silent)
    }

    /// The reports of both collections until `f` takes one, for `ms`.
    fn hear<T>(&self, ms: u32, mut f: impl FnMut(&[u8]) -> Option<T>) -> Option<T> {
        let Some(short) = &self.short else { return self.long.hear(ms, f) };
        let end = Instant::now() + Duration::from_millis(ms.into());
        while Instant::now() < end {
            for io in [&self.long, short] {
                // One each in turn, whatever else the device is sending.
                if let Some(t) = io.read(15).and_then(|r| f(&r)) {
                    return Some(t);
                }
            }
        }
        None
    }

    /// ROOT's ping (getProtocolVersion): only a device that is on answers it; one of HID++ 1.0
    /// says it's an unknown command (error 1), and the receiver, on its short reports, that a slot
    /// is empty (8) or its device out of reach (4, 9). A Bolt keyboard may take 0.8 s to wake.
    fn ping(&self, dev: u8) -> Option<Speaks> {
        let f = self.function(1);
        self.long.write(&[0x11, dev, 0, f, 0, 0, 0x5A])?;
        self.hear(if self.short.is_some() { 1500 } else { 500 }, |r| match r[1..7] {
            [d, ..] if d != dev => None,
            [_, 0, g, v, _, 0x5A] if g == f => Some((v >= 2).then_some(Speaks::V2)),
            [_, 0x8F | 0xFF, 0, g, e, _] if g == f => Some((e == 1).then_some(Speaks::V1)),
            _ => None,
        })?
    }

    /// HID++ 1.0: register `reg` of `dev` (`sub` 0x81 a short one, 0x83 a long one) with `p`: what
    /// follows its number in the answer (a long one's starts with `p`).
    fn register(&self, dev: u8, sub: u8, reg: u8, p: u8) -> Option<Vec<u8>> {
        self.short.as_ref()?.write(&[0x10, dev, sub, reg, p, 0, 0])?;
        self.hear(500, |r| {
            if r[1] == dev && r[2..4] == [sub, reg] && (sub != 0x83 || r[4] == p) {
                return Some(Some(r[4..20].to_vec()));
            }
            (r[1] == dev && r[2..5] == [0x8F, sub, reg]).then_some(None)
        })?
    }

    /// An older device's battery: register 0x0D its percentage, or 0x07 one of 7 levels.
    fn battery_v1(&self, dev: u8) -> Option<Bat> {
        let charge = self.register(dev, 0x81, 0x0D, 0).and_then(|r| charge_v1(r[0], r[2]));
        charge.or_else(|| self.register(dev, 0x81, 7, 0).and_then(|r| level_v1(r[0], r[1])))
    }

    /// Its name as its receiver keeps it (register 0xB5): its length, then it.
    fn name_v1(&self, dev: u8) -> Option<String> {
        let r = self.register(0xFF, 0x83, 0xB5, 0x40 | (dev - 1))?;
        let name = String::from_utf8_lossy(&r[2..2 + usize::from(r[1]).min(14)]).trim_matches(char::from(0)).trim().to_string();
        (!name.is_empty()).then_some(name)
    }

    /// What it is, as its receiver keeps it from its pairing.
    fn kind_v1(&self, dev: u8) -> Option<BtKind> {
        paired_kind(&self.register(0xFF, 0x83, 0xB5, 0x20 | (dev - 1))?)
    }

    /// The index of feature `id` on device `dev` (ROOT's getFeature), None without it. Err: it
    /// says nothing.
    fn feature(&self, dev: u8, id: u16) -> Result<Option<u8>, No> {
        match self.call(dev, 0, 0, &id.to_be_bytes()) {
            Ok(r) => Ok(Some(r[0]).filter(|&i| i != 0)),
            Err(No::Refused) => Ok(None),
            Err(No::Silent) => Err(No::Silent),
        }
    }

    /// Its battery, and whether it's worked out from its voltage. Err: it has one but doesn't
    /// answer for it (a wireless headset that is off: its receiver answers with an
    /// error). `key`: the device in [`HELD`].
    fn battery(&self, dev: u8, key: &str) -> Result<Option<(Bat, bool)>, ()> {
        // On its charger, without saying its level.
        let mut charging = false;
        for id in [0x1004, 0x1000, 0x1001, 0x1F20] {
            let (id, f) = match self.feature(dev, id) {
                Ok(Some(f)) => (id, f),
                Ok(None) => continue,
                // Some G535 receivers don't answer ROOT, only the feature itself: their fifth.
                Err(_) if self.pid == 0x0AC4 => (0x1F20, 5),
                Err(_) => break,
            };
            // Unified battery: get_status is its function 1.
            let r = self.call(dev, f, u8::from(id == 0x1004), &[]).map_err(|_| ())?;
            let mv = u16::from_be_bytes([r[0], r[1]]);
            match id {
                0x1004 => return Ok(unified(r[0], r[1], r[2]).map(|b| (b, false))),
                0x1000 => match status(r[0], r[2]) {
                    (Some(_), _) if r[2] == 3 => return Ok(Some(full(key))),
                    (Some(l), true) => return Ok(Some(((l, true, false), false))),
                    (Some(l), false) => return Ok(held(key, Some(l), false).map(|b| (b.0, false))),
                    (None, c) => charging |= c,
                },
                // Battery voltage: mV, flags (bit 7: on external power; then its low bits: 1 full).
                0x1001 if mv < 2500 => {}
                0x1001 if r[2] & 0x87 == 0x81 => return Ok(Some(full(key))),
                0x1001 => return Ok(held(key, Some(volt_pct(mv)), r[2] & 0x80 != 0)),
                _ => {
                    let b = adc(r, self.pid, self.topping).ok_or(())?;
                    return Ok(match r[2] {
                        7 => Some(full(key)),
                        _ if g733(self.pid) => Some((b, true)),
                        _ => held(key, Some(b.0), b.1),
                    });
                }
            }
        }
        Ok(if charging { held(key, None, true) } else { None })
    }

    /// Device name (0x0005: its length, then pieces of up to 16 bytes) and kind. Err: it says
    /// nothing, so it doesn't speak HID++ 2.0.
    fn name_kind(&self, dev: u8) -> Result<(Option<String>, Option<BtKind>), No> {
        let Some(f) = self.feature(dev, 0x0005)? else { return Ok((None, None)) };
        let len = self.call(dev, f, 0, &[]).map_or(0, |r| r[0] as usize).min(64);
        let mut name = Vec::new();
        while name.len() < len {
            let Ok(r) = self.call(dev, f, 1, &[name.len() as u8]) else { break };
            name.extend_from_slice(&r[..(len - name.len()).min(16)]);
        }
        let kind = self.call(dev, f, 2, &[]).ok().and_then(|r| match r[0] {
            0 | 2 => Some(BtKind::Keyboard),
            3..=5 => Some(BtKind::Mouse),
            8 => Some(BtKind::Audio),
            10..=12 => Some(BtKind::Gamepad),
            _ => None,
        });
        // A piece of a name would be another device.
        let whole = name.len() == len;
        let name = String::from_utf8_lossy(&name).trim_matches(char::from(0)).trim().to_string();
        Ok(((whole && !name.is_empty()).then_some(name), kind))
    }
}

/// What report `r` is to the request `f` (its function byte) of feature index `feat` on device
/// `dev`: its answer's 16 bytes, an error (HID++ 2.0's 0xFF, or a receiver's 0x8F on its short
/// reports), or None, something else.
fn answer(r: &[u8], dev: u8, feat: u8, f: u8) -> Option<Result<[u8; 16], No>> {
    match r[1..5] {
        [d, i, g, _] if [d, i, g] == [dev, feat, f] => r[4..20].try_into().ok().map(Ok),
        [d, 0xFF | 0x8F, i, g] if [d, i, g] == [dev, feat, f] => Some(Err(No::Refused)),
        _ => None,
    }
}

/// Register 0x0D: the charge, and in its status' top bits 0 discharging, 1 charging, 2 full.
fn charge_v1(charge: u8, status: u8) -> Option<Bat> {
    (1..=100).contains(&charge).then_some((charge, matches!(status >> 6, 1 | 2), false))
}

/// Register 0x07: the level (7 full, 5 good, 3 low, 1 critical), and its own status codes.
fn level_v1(level: u8, status: u8) -> Option<Bat> {
    match status {
        0x22 | 0x26 => Some((100, true, false)),
        _ if level == 0 => None,
        _ => Some(([0, 5, 10, 20, 35, 50, 75, 100][usize::from(level.min(7))], matches!(status, 0x21 | 0x24 | 0x25), true)),
    }
}

/// The kind in a receiver's pairing information (register 0xB5, 0x20 and the slot).
fn paired_kind(r: &[u8]) -> Option<BtKind> {
    match r[7] & 0x0F {
        1 | 3 => Some(BtKind::Keyboard),
        2 | 8 | 9 => Some(BtKind::Mouse),
        0x0B | 0x0C => Some(BtKind::Gamepad),
        0x0D => Some(BtKind::Audio),
        _ => None,
    }
}

/// Each device's level when last off its charger, and whether it's on it now; by its name, as on
/// its cable it's another USB device.
static HELD: Mutex<BTreeMap<String, (u8, bool)>> = Mutex::new(BTreeMap::new());

/// Level `pct` of the device `key`, and whether it's worked out from its voltage, for one whose
/// level can't be read while it charges: 0x1001's and 0x1F20's voltage is the charger's then (near
/// 100 % whatever the charge), and 0x1000 says 0. It keeps the level it had before, as approximate.
/// The first reading off the charger isn't bounded by that one.
fn held(key: &str, pct: Option<u8>, charging: bool) -> Option<(Bat, bool)> {
    let mut all = HELD.lock().unwrap_or_else(|e| e.into_inner());
    let last = all.get(key).copied();
    let p = match last {
        Some((p, _)) if charging => p,
        _ => pct?,
    };
    if !charging || last.is_some() {
        all.insert(key.into(), (p, charging));
    }
    Some(((p, charging, charging), !charging && !last.is_some_and(|l| l.1)))
}

/// The device `key` says its charge is complete.
fn full(key: &str) -> (Bat, bool) {
    HELD.lock().unwrap_or_else(|e| e.into_inner()).insert(key.into(), (100, true));
    ((100, true, false), false)
}

/// 0x1000's level % and status (1, 2, 4 charging; 3 full): the level, and whether it's charging.
/// Charging, many say level 0: they don't know it.
fn status(level: u8, status: u8) -> (Option<u8>, bool) {
    match status {
        3 => (Some(100), true),
        s => ((level > 0).then_some(level.min(100)), matches!(s, 1 | 2 | 4)),
    }
}

/// 0x1004's state of charge, level flags (8 full, 4 good, 2 low, 1 critical: a device without a
/// percentage) and charging status (1, 2 charging; 3 complete). None: it says no level.
fn unified(soc: u8, level: u8, status: u8) -> Option<Bat> {
    let charging = matches!(status, 1..=3);
    if soc > 0 {
        return Some((soc.min(100), charging, false));
    }
    let pct = match level {
        _ if status == 3 => return Some((100, true, false)),
        l if l & 8 != 0 => 100,
        l if l & 4 != 0 => 50,
        l if l & 2 != 0 => 20,
        l if l & 1 != 0 => 5,
        _ => return None,
    };
    Some((pct, charging, true))
}

fn g733(pid: u16) -> bool {
    matches!(pid, 0x0AB5 | 0x0AFE | 0x0B1F)
}

/// 0x1F20's measurement: mV, flags (1 discharging, 3 charging, 7 full; anything else, as 0x0F:
/// no reading, the headset is off). Charging, the voltage is
/// the charger's, well above the cell's (a G733 at 21 % reads 4.13 V): it has a curve of its own.
/// `topping`: the charge is past the charging curve's top, where the voltage falls again as the
/// charger tops the cell up.
/// ponytail: the G733's charge read when Z LAG Dock starts while it's topping up shows low until
/// it's full; other headsets have no charging curve (G HUB has theirs, one XML per pid): see [`held`].
fn adc(r: [u8; 16], pid: u16, topping: bool) -> Option<Bat> {
    let mv = u16::from_be_bytes([r[0], r[1]]);
    let g733 = g733(pid);
    let pct = match r[2] {
        _ if mv == 0 => return None,
        7 => 100,
        3 if g733 && topping => curve(mv, &G733_TOPPING),
        3 if g733 => curve(mv, &G733_CHARGING),
        1 | 3 => match pid {
            _ if g733 => curve(mv, &G733),
            // G533; G535; PRO X's first receivers.
            0x0A66 => curve(mv, &[(4200, 100), (3850, 50), (3790, 30), (3750, 20), (3680, 5), (3330, 0)]),
            0x0AC4 => curve(mv, &[(4175, 100), (3817, 50), (3766, 30), (3730, 20), (3664, 5), (3310, 0)]),
            0x0AAA | 0x0ABA => curve(mv, &PRO_X),
            0x0AA7 | 0x0AFB => curve(mv, &[(4150, 100), (3830, 50), (3780, 30), (3740, 20), (3670, 5), (3320, 0)]),
            _ => curve(mv, &HEADSET),
        },
        _ => return None,
    };
    Some((pct, r[2] != 1, false))
}

/// The G733's curves from G HUB's power model for it (ProgramData\LGHUB\depots\…\g733_0ab5\
/// battery_0ab5.xml), within 2 % of it: mV, % from 100 down. Discharging (its mWh left at each
/// voltage), charging, and topping up (the charging curve's second part: the voltage falls).
const G733: [(u16, u8); 26] = [
    (4175, 100), (4135, 96), (4099, 92), (4066, 87), (4042, 83), (3993, 79), (3968, 75), (3951, 71), (3927, 67), (3901, 63), (3866, 59), (3839, 55), (3820, 51),
    (3805, 47), (3791, 42), (3780, 38), (3769, 34), (3759, 30), (3747, 26), (3732, 22), (3710, 18), (3683, 14), (3674, 9), (3634, 5), (3414, 1), (3341, 0),
];
const G733_CHARGING: [(u16, u8); 22] = [
    (4424, 86), (4409, 84), (4356, 80), (4328, 76), (4306, 71), (4283, 67), (4262, 63), (4241, 58), (4222, 54), (4203, 50), (4188, 46),
    (4175, 42), (4166, 37), (4159, 33), (4153, 29), (4144, 25), (4127, 21), (4102, 17), (4073, 12), (4053, 8), (4011, 4), (3447, 0),
];
const G733_TOPPING: [(u16, u8); 10] = [(4235, 100), (4241, 99), (4259, 98), (4276, 96), (4297, 95), (4319, 93), (4352, 92), (4373, 90), (4394, 88), (4416, 87)];

/// The PRO X's, from G HUB's power model too: mV, % from 100 down.
const PRO_X: [(u16, u8); 21] = [
    (4102, 100), (4046, 95), (3993, 90), (3950, 85), (3915, 80), (3877, 75), (3838, 70), (3809, 65), (3789, 60), (3772, 55), (3758, 50),
    (3747, 45), (3736, 40), (3722, 35), (3707, 30), (3687, 25), (3661, 20), (3644, 15), (3548, 10), (3426, 5), (3293, 0),
];

/// The other headsets' (G633, G933, G935...): the mean of the two models above, at the same charge.
/// ponytail: an estimate; G HUB has each one's own, an XML per pid.
const HEADSET: [(u16, u8); 12] = [(4138, 100), (4039, 90), (3960, 80), (3892, 70), (3832, 60), (3787, 50), (3761, 40), (3733, 30), (3691, 20), (3612, 10), (3530, 5), (3317, 0)];

/// The devices on a Logitech device's long-report collection `c`: the device itself (index 0xFF),
/// or a receiver's paired devices that are on (1 to 6).
pub(in crate::sources) fn hidpp(d: &Dev, c: &Coll, kind: BtKind, topping: bool) -> Vec<Found> {
    // Webcams: they lock up when asked.
    if matches!(d.pid, 0x0800..=0x09FF) {
        return Vec::new();
    }
    let Some(long) = Io::open(c) else { return Vec::new() };
    // The short reports beside them: the same interface and page, where there are several.
    let short = d.colls.iter().filter(|s| s.page >= 0xFF00 && s.out_len == 7).min_by_key(|s| (s.iface() != c.iface(), s.page != c.page)).and_then(Io::open);
    let p = Hidpp { long, short, pid: d.pid, topping, sw: Cell::new(0) };
    let found = |slot: u8, name: Option<String>, kind: Option<BtKind>, b: Option<(Bat, bool)>| Found { slot, name, kind, battery: b.map(|b| b.0), volt: b.is_some_and(|b| b.1) };
    if d.pid & 0xFF00 != 0xC500 && kind == BtKind::Audio {
        // The headset's own receiver answers for it; an error for its battery: it's off.
        return match p.battery(0xFF, &d.usb) {
            // Some G733 receivers have the headset as their first device instead.
            Ok(None) if p.ping(1) == Some(Speaks::V2) => p.battery(1, &d.usb).map(|b| found(0xFF, None, None, b)).into_iter().collect(),
            Ok(b) => vec![found(0xFF, None, None, b)],
            Err(()) => Vec::new(),
        };
    }
    if d.pid & 0xFF00 != 0xC500 {
        // A mouse or keyboard on its cable: it's there whatever it answers.
        let Ok((name, kind)) = p.name_kind(0xFF) else { return vec![found(0xFF, None, None, None)] };
        let b = p.battery(0xFF, name.as_deref().unwrap_or(&d.usb));
        if b.is_err() && kind == Some(BtKind::Audio) {
            return Vec::new();
        }
        let b = b.ok().flatten();
        // One with a battery is called as on its receiver, so that it isn't listed twice.
        return vec![found(0xFF, name.filter(|_| b.is_some()), kind, b)];
    }
    // The PRO X3 Superstrike's receiver has one device, and says nothing of other slots.
    let slots = if d.pid == 0xC54F { 1 } else { 6 };
    (1..=slots)
        .filter_map(|n| match p.ping(n)? {
            Speaks::V2 => {
                let (name, kind) = p.name_kind(n).unwrap_or((None, None));
                let key = name.clone().unwrap_or_else(|| format!("{}/{n}", d.usb));
                Some(found(n, name, kind, p.battery(n, &key).ok().flatten()))
            }
            Speaks::V1 => {
                let name = p.name_v1(n);
                // Else its name says what it is ("K270", "M185"); else, as the receiver's collections do.
                let kind = p.kind_v1(n).or_else(|| match name.as_ref().and_then(|n| n.chars().next()) {
                    Some('K') => Some(BtKind::Keyboard),
                    Some('M') => Some(BtKind::Mouse),
                    _ => None,
                });
                Some(found(n, name, kind, p.battery_v1(n).map(|b| (b, false))))
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn batteries() {
        assert_eq!((volt_pct(4200), volt_pct(3400), volt_pct(3811), volt_pct(3835)), (100, 0, 50, 55));
        let r = |mv: u16, f: u8| {
            let mut r = [0u8; 16];
            r[..3].copy_from_slice(&[(mv >> 8) as u8, mv as u8, f]);
            r
        };
        assert_eq!(adc(r(3700, 1), 0, false), Some((22, false, false)));
        assert_eq!(adc(r(3700, 3), 0, false), Some((22, true, false)));
        assert_eq!(adc(r(3787, 1), 0x0A5B, false), Some((50, false, false))); // a G933
        assert_eq!(adc(r(0, 0x0F), 0, false), None); // off
        assert_eq!(adc(r(4000, 7), 0, false), Some((100, true, false))); // full
        assert_eq!(adc(r(3850, 1), 0x0A66, false), Some((50, false, false))); // a G533
        assert_eq!(adc(r(3838, 1), 0x0ABA, false), Some((70, false, false))); // a PRO X
        // A G733 just put on its charger reads 4129 mV: 21 %, not 100 %.
        assert_eq!(adc(r(4129, 3), 0x0AB5, false), Some((21, true, false)));
        assert_eq!(adc(r(3700, 1), 0x0AFE, false), Some((16, false, false)));
        assert_eq!(adc(r(4500, 3), 0x0AB5, false), Some((86, true, false)));
        assert_eq!(adc(r(4300, 3), 0x0AB5, true), Some((94, true, false)));
        assert_eq!(adc(r(4200, 3), 0x0B1F, true), Some((100, true, false)));
        assert_eq!((unified(64, 4, 0), unified(0, 2, 1)), (Some((64, false, false)), Some((20, true, true))));
        assert_eq!((unified(0, 0, 0), unified(0, 0, 3)), (None, Some((100, true, false))));
        // An MX Ergo on battery (5A 32 00), then on its cable, full (00 00 03).
        assert_eq!((status(0x5A, 0), status(0, 3), status(0, 1)), ((Some(90), false), (Some(100), true), (None, true)));
        // An M705's register 0x0D: 64 47 34.
        assert_eq!((charge_v1(0x64, 0x34), charge_v1(40, 0x50), charge_v1(0, 0x30)), (Some((100, false, false)), Some((40, true, false)), None));
        assert_eq!((level_v1(5, 0), level_v1(3, 0x25), level_v1(0, 0x22)), (Some((50, false, true)), Some((20, true, true)), Some((100, true, false))));
        assert!(paired_kind(&[0x20, 0x51, 1, 0x40, 0xB1, 0, 0, 2]) == Some(BtKind::Mouse));
    }

    /// Whose answer a report is.
    #[test]
    fn answers() {
        let r = |b: &[u8]| {
            let mut r = [0u8; 64];
            r[..b.len()].copy_from_slice(b);
            answer(&r, 2, 6, 0x0E)
        };
        assert_eq!(r(&[0x11, 2, 6, 0x0E, 0x5A, 0x32]).and_then(Result::ok).map(|r| r[..2].to_vec()), Some(vec![0x5A, 0x32]));
        assert_eq!(r(&[0x11, 2, 0xFF, 6, 0x0E, 5]), Some(Err(No::Refused)));
        assert_eq!(r(&[0x10, 2, 0x8F, 6, 0x0E, 9]), Some(Err(No::Refused)));
        // To G HUB, to our last request, of another device, an event.
        for b in [[0x11u8, 2, 6, 0x0D], [0x11, 2, 6, 0x0F], [0x11, 1, 6, 0x0E], [0x11, 2, 6, 0]] {
            assert_eq!(r(&b), None);
        }
    }

    /// The level holds while charging, whatever the voltage says.
    #[test]
    fn charging_holds() {
        let k = "hidpp test";
        assert_eq!(held(k, None, true), None);
        assert_eq!(held(k, Some(98), true), Some(((98, true, true), false)));
        assert_eq!(held(k, Some(40), false), Some(((40, false, false), true)));
        assert_eq!(held(k, Some(98), true), Some(((40, true, true), false)));
        assert_eq!(held(k, Some(70), false), Some(((70, false, false), false)));
        assert_eq!(held(k, Some(69), false), Some(((69, false, false), true)));
        assert_eq!(full(k), ((100, true, false), false));
        assert_eq!(held(k, Some(97), false), Some(((97, false, false), false)));
    }
}
