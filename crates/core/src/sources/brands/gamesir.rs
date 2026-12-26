//! GameSir's controllers.
//! Without battery: the Cyclone Pro (1015), which only tells it on Bluetooth.
use super::*;

pub(super) const FAMS: &[Fam] = &[
    // Nova (its cable is 100F), Nova Lite 2.
    fam(0x3537, &[0x1098, 0x100F, 0x1040], nova_c, Gamepad, |io, _| io.ask(&[0, 1, 1], 800, |r| nova(r, false))?),
    // Nova Vision, T3 XS.
    fam(0x3537, &[0x1141, 0x10BD, 0x105A, 0x10BE], nova_c, Gamepad, |io, _| io.ask(&[0, 1, 1], 800, |r| nova(r, true))?),
    // Cyclone 3, N3S.
    fam(0x3537, &[0x10ED, 0x10EF, 0x10E8, 0x10E9], nova_c, Gamepad, |io, _| io.ask(&[0, 0x20, 0, 4, 0x24], 800, cyclone3)?),
    // Cyclone 2.
    fam(0x3537, &[0x100B], |c| c.is(0xFFF0, 0x40), Gamepad, |io, _| io.ask(&[0x0F, 3], 1500, state)?),
    // The G7 Pro and its kin: what GameSir Connect sends every second to keep their state coming,
    // which then stops by itself.
    fam(0x3537, G7, |c| c.is(0xFFF0, 0x40), Gamepad, |io, _| io.ask(&[0x0F, 0xF2], 1500, state)?),
    // Nova Pro, Tarantula Pro.
    fam(0x3537, &[0x100E, 0x103E, 0x1050], |c| c.page == 0xFFA0 && (c.in_len, c.out_len) == (64, 32), Gamepad, |io, _| io.ask(&[7, 3, 0x0A, 1], 800, tarantula)?),
];

const G7: &[u16] = &[
    0x0575, 0x1035, 0x10B7, 0x10B8, 0x10B9, 0x10C5, 0x10C6, 0x10C7, 0x10C8, 0x10C9, 0x10CA, 0x10CB, 0x10CC, 0x10CD, 0x10CE, 0x10FD, 0x10FE,
];

fn nova_c(c: &Coll) -> bool {
    c.page == 0xFF7A && c.out_len >= 64
}

/// Bytes 2 to 6 are the controller's address, 0 without one. Byte 18: the level, 0xFF while
/// charging (no level then); `flag`: its bit 7 is set while charging, the level in the rest.
fn nova(r: &[u8], flag: bool) -> Option<Got> {
    (r[0] == 1).then(|| match r[18] {
        0xFF => OFF,
        _ if r[2..7] == [0; 5] => OFF,
        b if flag => pct(b & 0x7F, b & 0x80 != 0),
        b => pct(b, false),
    })
}

fn cyclone3(r: &[u8]) -> Option<Got> {
    (r[..3] == [0x20, 0, 0x23]).then(|| pct(r[21], r[22] == 1))
}

/// The state report 12: byte 35 bit 0, charging; byte 36, the level. All zeros without a
/// controller.
fn state(r: &[u8]) -> Option<Got> {
    (r[0] == 0x12 && r[36] > 0).then(|| pct(r[36], r[35] & 1 != 0))
}

/// Byte 13: the level, 0 asleep, 0xFF charging (no level then).
fn tarantula(r: &[u8]) -> Option<Got> {
    (r[0] == 6 && r[2..4] == [0x0A, 1]).then(|| if matches!(r[13], 0 | 0xFF) { OFF } else { pct(r[13], false) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels() {
        let b = |p, c| Some(Some(Some((p, c, false))));
        let mut r = [0u8; 64];
        // A Nova at 22 %, then charging, then gone; a T3 XS charging at 22 %.
        r[..11].copy_from_slice(&[0x01, 0xC1, 0x77, 0xAB, 0x55, 0x03, 0x01, 0, 0, 0, 0x28]);
        r[16..19].copy_from_slice(&[4, 2, 0x16]);
        assert_eq!(nova(&r, false), b(22, false));
        r[18] = 0x96;
        assert_eq!(nova(&r, true), b(22, true));
        r[18] = 0xFF;
        assert_eq!([nova(&r, false), nova(&r, true)], [Some(OFF); 2]);
        assert_eq!(nova(&[&[1u8][..], &[0; 63]].concat(), false), Some(OFF));
        // A G7 Pro at 77 %, and its receiver alone.
        let g7 = [
            0x12, 0x80, 0x80, 0x80, 0x80, 0x0F, 0, 0, 0, 0, 0x6F, 0x4A, 0, 3, 0, 6, 0, 6, 0, 0x41, 0, 0xB6, 0x20, 0xC4, 0xFE, 0, 0x5A, 0x36, 0x66, 0x6A, 8, 0, 0, 0, 0, 0, 0x4D, 1,
        ];
        assert_eq!(state(&g7), b(77, false));
        assert_eq!(state(&[&[0x12u8][..], &[0; 63]].concat()), None);
    }
}
