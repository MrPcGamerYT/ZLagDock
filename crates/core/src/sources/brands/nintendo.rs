//! Nintendo's controllers. On USB they only send their state once a game or Steam has started
//! them, so there they are only listened to; the Switch 2's aren't HID on Bluetooth.
use super::*;

pub(super) const FAMS: &[Fam] = &[
    // Pro Controller, Joy-Con (L, R) and their charging grip.
    fam(0x057E, &[0x2009, 0x2006, 0x2007, 0x200E], pad, Gamepad, switch),
    // Switch 2: Pro Controller, Joy-Con (R, L), GameCube.
    fam(0x057E, &[0x2069, 0x2066, 0x2067, 0x2073], pad, Gamepad, |io, _| io.hear(300, switch2)?),
];

fn pad(c: &Coll) -> bool {
    c.is(1, 4) || c.is(1, 5)
}

/// Its full reports; on Bluetooth, without them, the short ones it sends have no
/// battery, but its answer to "request device info" (02) does. That needs no change of mode; the
/// bytes before it are a still rumble.
fn switch(io: &Io, d: &Dev) -> Got {
    if let Some(b) = io.hear(100, state) {
        return b;
    }
    if super::sony::on_usb(d) {
        return None;
    }
    io.ask(&[1, 0, 0, 1, 0x40, 0x40, 0, 1, 0x40, 0x40, 2], 500, state)?
}

/// Byte 2: the level in its top three bits, 0 to 4, bit 4 while charging.
fn state(r: &[u8]) -> Option<Got> {
    matches!(r[0], 0x21 | 0x30 | 0x31).then(|| [5, 25, 50, 75, 100].get(usize::from(r[2] >> 5)).map_or(OFF, |&p| Some(Some((p, r[2] & 0x10 != 0, true)))))
}

/// Reports 07 to 0A, byte 2: bit 1 while charging, then the level, 0 to 9.
fn switch2(r: &[u8]) -> Option<Got> {
    let level = (r[2] >> 2) & 0x0F;
    (matches!(r[0], 7..=0x0A) && level <= 9).then(|| steps(level, r[2] & 2 != 0, 0, 9))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels() {
        let b = |p, c, approx| Some(Some(Some((p, c, approx))));
        assert_eq!([0x80, 0x90, 0x4E, 0xE0].map(|x| state(&[0x30, 7, x])), [b(100, false, true), b(100, true, true), b(50, false, true), Some(OFF)]);
        // The short report has no battery.
        assert_eq!(state(&[0x3F, 0, 0x80]), None);
        assert_eq!([0x24, 0x27, 0x28].map(|x| switch2(&[9, 7, x])), [b(100, false, false), b(100, true, false), None]);
    }
}
