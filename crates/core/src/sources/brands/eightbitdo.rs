//! 8BitDo's controllers and its Retro 87 keyboard.
//! Without battery: the Ultimate 2C's receiver (310A), which doesn't answer; the Pro 2, SN30 Pro
//! and SF30 Pro before a game or Steam has switched them to their full reports (that hides them
//! from DirectInput games, so it isn't done here); a controller seen as an Xbox one.
use super::*;

pub(super) const FAMS: &[Fam] = &[
    // The Ultimate 2's receiver.
    fam(0x2DC8, &[0x310B], |c| c.is(0xFF7A, 1) && c.out_len >= 64, Gamepad, |io, _| io.ask(&[0x81, 4, 0x21, 1, 0, 0, 6], 800, ultimate2)?),
    // The Ultimate 3C+'s receiver.
    fam(0x2DC8, &[0x2069], |c| c.is(0xFFA0, 1) && c.out_len >= 64, Gamepad, |io, _| io.ask(&[0x81, 0x85, 0xC0], 800, ultimate3c)?),
    // In D-input mode, on their cable, receiver or Bluetooth.
    fam(0x2DC8, PADS, pad, Gamepad, stream),
    // The Retro 87's receiver, whose id an Ultimate controller shares, and the keyboard on its cable.
    fam(0x2DC8, &[0x202E, 0x2028], |c| c.is(0xFFA0, 1) && c.out_len >= 64, Other, retro87),
];

/// Pro 3, Ultimate 2 (2), Ultimate 3-mode (2), Ultimate 2C (2), Ultimate 3C+, Ultimate 2.4G (2), Ultimate
/// Bluetooth and its receiver, Pro 2 (2), SN30 Pro (2), SF30 Pro (2).
const PADS: &[u16] = &[0x6009, 0x6012, 0x6011, 0x202F, 0x202E, 0x301B, 0x301A, 0x2067, 0x3012, 0x3013, 0x6007, 0x3106, 0x6003, 0x6006, 0x6001, 0x6101, 0x6000, 0x6100];

/// A controller's own collection. Never XInput's ("IG_"): Windows drops the controller for its
/// games when another program reads it.
fn pad(c: &Coll) -> bool {
    (c.is(1, 4) || c.is(1, 5)) && c.in_len >= 15 && !c.inst.to_ascii_uppercase().contains("IG_")
}

/// The controller's own report: byte 14, the level, and bit 7 while charging; 0 where it isn't
/// told.
fn stream(io: &Io, d: &Dev) -> Got {
    // An Ultimate 2 with its first firmware sends 12 bytes, without it.
    if matches!(d.pid, 0x6012 | 0x6011) && !d.colls.iter().any(|c| pad(c) && c.in_len >= 34) {
        return OFF;
    }
    io.hear(500, |r| matches!(r[0], 1 | 4).then(|| level(r[14])))?
}

fn level(b: u8) -> Got {
    if b & 0x7F == 0 { OFF } else { pct(b & 0x7F, b & 0x80 != 0) }
}

/// 0: no controller.
fn on(p: u8) -> Got {
    if p == 0 { OFF } else { pct(p, false) }
}

fn ultimate2(r: &[u8]) -> Option<Got> {
    (r[..2] == [2, 4] && r[4..6] == [0x21, 1]).then(|| on(r[18]))
}

fn ultimate3c(r: &[u8]) -> Option<Got> {
    (r[0] == 2 && matches!(r[1], 4 | 5) && r[4] == 0xC0 && r[6] == 0x2E).then(|| on(r[21]))
}

/// The Retro 87: 0B, whether the receiver has it; 0A, its level.
fn retro87(io: &Io, d: &Dev) -> Got {
    if !d.colls.iter().any(|c| c.is(1, 6)) || d.colls.iter().any(|c| c.is(1, 4) || c.is(1, 5)) {
        return None;
    }
    let get = |q: u8| io.ask(&[0x81, 4, q], 500, |r| (r[..4] == [2, 4, 3, q]).then(|| r[10]));
    if d.pid == 0x202E && get(0x0B)? != 1 {
        return OFF;
    }
    pct(get(0x0A)?, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels() {
        let b = |p, c| Some(Some((p, c, false)));
        assert_eq!([0x50, 0xD0, 0x80, 0].map(level), [b(80, false), b(80, true), OFF, OFF]);
        // An Ultimate 3C+'s receiver at 98 %.
        let r: Vec<u8> = [&[0x02, 0x05, 0, 0, 0xC0, 0, 0x2E, 0, 0x38, 0x3D, 0x2E, 0, 0, 0, 0, 0, 0, 0, 0x66, 0x20, 0, 0x62, 0x64, 0][..], &[0; 40]].concat();
        assert_eq!((ultimate3c(&r), ultimate2(&r)), (Some(b(98, false)), None));
    }

    #[test]
    fn never_xinputs() {
        let c = |inst: &str| Coll { inst: inst.into(), page: 1, usage: 5, in_len: 34, ..Default::default() };
        assert!(pad(&c("HID\\VID_2DC8&PID_6012\\7&1")) && !pad(&c("HID\\VID_2DC8&PID_6012&IG_00\\7&1")));
    }
}
