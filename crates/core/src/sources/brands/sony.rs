//! Sony: the DualShock 4 and the DualSense, whose battery is in their own stream, the INZONE
//! headsets and mouse, and the PlayStation headsets.
//! Without battery: the INZONE H9 and H7 of 2022 (0E53), which only tell it on their receiver's
//! serial port.
use super::*;

pub(super) const FAMS: &[Fam] = &[
    fam(0x054C, &[0x05C4, 0x09CC, 0x0BA0, 0x0CE6, 0x0DF2], |c| c.is(1, 5), Gamepad, sony_pad),
    fam(0x054C, &[0x0FA8, 0x0EBF, 0x0EC2], |c| c.page == 0xFF04 && c.out_len >= 64, Audio, inzone),
    // INZONE Mouse-A: its receiver, its cable.
    fam(0x054C, &[0x0FAF], |c| c.is(0xFF90, 0xFF00) && c.out_len >= 64, Mouse, inzone_mouse),
    fam(0x054C, &[0x0FAE], |c| c.is(0xFF00, 1) && c.out_len >= 64, Mouse, inzone_mouse),
    // PULSE 3D; Gold and Platinum.
    fam(0x054C, &[0x0D5E], |c| c.is(0xFF01, 0x20), Audio, |io, _| pulse(&io.input(0xB0)?)),
    fam(0x12BA, &[0x0035, 0x0050], |c| c.is(0xFF01, 0x20), Audio, |io, _| pulse(&io.input(0xB0)?)),
    // The PlayStation Link adapter.
    fam(0x054C, &[0x0ECC], |c| c.is(0xFF01, 0x20) && c.feat_len >= 64, Audio, link),
];

/// Whether it's on USB; else on Bluetooth, where a controller's reports are other ones.
pub(super) fn on_usb(d: &Dev) -> bool {
    d.usb.get(..4).is_some_and(|s| s.eq_ignore_ascii_case("USB\\"))
}

/// The controller's own report: on USB 01, a DualShock 4's byte 30, a
/// DualSense's 53. On Bluetooth 11 and 31, a DualShock 4's byte 32, a DualSense's 54, but only
/// once a game or Steam has turned them on: until then it sends a short 01 without the battery.
/// Turning them on would hide the controller from DirectInput games, so that isn't done here.
fn sony_pad(io: &Io, d: &Dev) -> Got {
    let (ds4, usb) = (!matches!(d.pid, 0x0CE6 | 0x0DF2), on_usb(d));
    io.hear(500, |r| match r[0] {
        1 if usb => Some(sony_bat(ds4, d.pid == 0x0BA0, r[if ds4 { 30 } else { 53 }])),
        1 => Some(OFF),
        0x11 if ds4 => Some(sony_bat(true, true, r[32])),
        0x31 if !ds4 => Some(sony_bat(false, true, r[54])),
        _ => None,
    })?
}

/// `b`'s low half: the level, 0 to 10; the high one: a DualShock 4's bit 4, on its cable (its
/// level is then 10 while it tops up, 11 once full, over that an error), or a DualSense's state
/// (1 charging, 2 full, over that an error). `radio`: it may be off its cable (Bluetooth, Sony's
/// wireless adapter, which leaves it all at 0 without a controller); on USB it always is on it,
/// and a pad that only imitates one leaves it all at 0.
fn sony_bat(ds4: bool, radio: bool, b: u8) -> Got {
    let (level, high) = (b & 0x0F, b >> 4);
    let part = (level * 10 + 5).min(100);
    if b == 0 && (ds4 || !radio) {
        return OFF;
    }
    match (ds4, high) {
        (true, h) if h & 1 != 0 => match level {
            0..=9 => pct(part, true),
            10 => pct(100, true),
            11 => pct(100, false),
            _ => OFF,
        },
        (true, _) => if radio { pct(part, false) } else { OFF },
        (false, 0 | 1) => pct(part, high == 1),
        (false, 2) => pct(100, false),
        _ => OFF,
    }
}

/// Sony INZONE H9 II, H5 and Buds: an HCI vendor command, its event back.
fn inzone(io: &Io, d: &Dev) -> Got {
    const TID: u8 = 0x5A;
    let mut q = [2, 12, 1, 0, 0xFC, 8, 0x96, 0xC3, 0x41, 4, 1, TID, 0, 0];
    q[13] = sum(&q[6..13]);
    io.ask(&q, 1500, |r| event(r, [TID, 0], d.pid == 0x0EC2))?
}

/// The event that answers the command numbered `tid`; None: another one.
fn event(r: &[u8], tid: [u8; 2], buds: bool) -> Option<Got> {
    let ok = r[2..4] == [4, 0xFF] && r[5..8] == [0, 0x96, 0xC3] && r[9] == 4 && matches!(r[10], 0x10 | 0xA0) && r[11..13] == tid;
    ok.then(|| {
        if buds {
            // The lower of the two (0xFF: in the case).
            return [r[14], r[16]].into_iter().filter(|&p| p <= 100).min().map_or(OFF, |p| pct(p, false));
        }
        if r[14] == 0xFF { OFF } else { pct(r[14], r[13] != 0) }
    })
}

/// INZONE Mouse-A: get 04 gives one of four levels, get 09 whether it charges.
fn inzone_mouse(io: &Io, _: &Dev) -> Got {
    let get = |i: u8| io.ask(&[0, 0xA0, i], 500, |r| (r[..2] == [0xA0, i] && r[3] > 0).then(|| r[4]));
    let level = *[15, 40, 65, 90].get(usize::from(get(4)?))?;
    Some(Some((level, get(9) == Some(1), true)))
}

/// PULSE 3D, Gold and Platinum: the status their receiver last sent (B0), read back. None where
/// the receiver doesn't keep it, and while charging (0x80: no level).
fn pulse(r: &[u8]) -> Got {
    if r[0] != 0xB0 || r[1..8].iter().all(|&x| x == 0) || (r[4] & 8 != 0 && r[3] > 100) {
        return None;
    }
    if r[4] & 8 == 0 { OFF } else { pct(r[3], false) }
}

/// The PlayStation Link adapter: 82, whether something is connected; A0, its name; B0, its state,
/// whose layout is only known for the PULSE Explore earbuds.
fn link(io: &Io, _: &Dev) -> Got {
    if io.get(0x82)?[1] == 0 {
        return OFF;
    }
    if !io.get(0xA0)?[1..].starts_with(b"PULSE Explore") {
        return None;
    }
    explore(io.get(0xB0)?[55])
}

/// The left earbud's level and the right one's, 0 to 15, in a byte's halves: the lower of the
/// ones on.
fn explore(b: u8) -> Got {
    [b & 0x0F, b >> 4].into_iter().filter(|&n| n > 0).min().map_or(OFF, |n| pct(((u16::from(n) * 100 + 7) / 15) as u8, false))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b(p: u8, c: bool) -> Got {
        Some(Some((p, c, false)))
    }

    #[test]
    fn levels() {
        // A DualShock 4 on its cable at 8, topping up, full and too hot, and one only imitated.
        assert_eq!([0x18, 0x1A, 0x1B, 0x1E, 0x00].map(|x| sony_bat(true, false, x)), [b(85, true), b(100, true), b(100, false), OFF, OFF]);
        // On Bluetooth; Sony's adapter without a controller.
        assert_eq!([0x07, 0x17, 0x00].map(|x| sony_bat(true, true, x)), [b(75, false), b(75, true), OFF]);
        // A DualSense at 5, charging, full, with a charging error, and one only imitated.
        assert_eq!([0x05, 0x15, 0x2A, 0xA5, 0x00].map(|x| sony_bat(false, false, x)), [b(55, false), b(55, true), b(100, false), OFF, OFF]);
        // Nearly empty on Bluetooth.
        assert_eq!(sony_bat(false, true, 0), b(5, false));
        // PULSE Explore: left 93 %, right 67 %; one in its case.
        assert_eq!([0xAE, 0xFF, 0xA0, 0].map(explore), [b(67, false), b(100, false), b(67, false), OFF]);
    }

    #[test]
    fn answers() {
        let room = |r: &[u8]| [r, &[0; 64]].concat();
        // An INZONE H9 II at 36 %, an H5 at 50 %, and the answer to another command.
        let h9 = room(&[0x02, 0x0E, 0x04, 0xFF, 0x0B, 0x00, 0x96, 0xC3, 0x14, 0x04, 0x10, 0x2A, 0x00, 0x00, 0x24, 0xCF]);
        let h5 = room(&[0x02, 0x0E, 0x04, 0xFF, 0x0B, 0x00, 0x96, 0xC3, 0x14, 0x04, 0x10, 0x02, 0x01, 0x00, 0x32, 0xB6]);
        assert_eq!(event(&h9, [0x2A, 0], false), Some(b(36, false)));
        assert_eq!(event(&h5, [2, 1], false), Some(b(50, false)));
        assert_eq!(event(&h9, [0x5A, 0], false), None);
        // PULSE 3D: on, off, charging (no level), and a receiver that keeps nothing.
        let p = |level, on| pulse(&room(&[0xB0, 0x20, 0, level, on, 0, 0x11, 0]));
        assert_eq!([p(70, 8), p(70, 0), p(0x80, 8), pulse(&room(&[0xB0]))], [b(70, false), OFF, None, None]);
    }
}
