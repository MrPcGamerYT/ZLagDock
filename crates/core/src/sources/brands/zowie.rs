//! ZOWIE.
use super::*;

pub(super) const FAMS: &[Fam] = &[
    // EC-CW: its cable, its receiver.
    fam(0x04A5, &[0x8005, 0x8006], |c| c.out_len >= 64 && c.in_len >= 64 && (c.page >= 0xFF00 || c.page == 0xFF), Mouse, |io, d| {
        io.ask(&[0, 0xA5, 3], 800, |r| cw(r, d.pid == 0x8006))?
    }),
    // The DW mice's receiver, U2's.
    fam(0x04A5, &[0x800A, 0x8008], |c| c.page == 0xFF03 && c.out_len == 16, Mouse, |io, d| {
        let ears = Io::open(d.colls.iter().find(|c| c.page == 0xFF04 && c.in_len == 16)?)?;
        io.write(&[8, 0xB4, 0x15])?;
        ears.hear(1500, dw)?
    }),
];

/// The voltage (0: the receiver has no mouse), then the level.
fn cw(r: &[u8], receiver: bool) -> Option<Got> {
    match u16::from_le_bytes([r[0], r[1]]) {
        0 if receiver => Some(OFF),
        2500..=4500 => Some(pct(r[2], false)),
        _ => None,
    }
}

/// The voltage alone, in hundredths (0: no mouse); the level by the points where the mouse's own
/// light changes. Over 4.25 V only a charger holds it.
fn dw(r: &[u8]) -> Option<Got> {
    if r[0] != 9 || r[4] != 0xC8 {
        return None;
    }
    match u16::from_be_bytes([r[1], r[2]]) {
        0 => Some(OFF),
        v @ 250..=450 => Some(Some(Some((curve(v * 10, &[(4200, 100), (4000, 75), (3890, 50), (3760, 25), (3680, 10), (3500, 0)]), v >= 425, true)))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn voltages() {
        assert_eq!(cw(&[0xA0, 0x0F, 75], true), Some(pct(75, false)));
        assert_eq!((cw(&[0, 0, 0], true), cw(&[0, 0, 0], false)), (Some(OFF), None));
        assert_eq!(dw(&[9, 0x01, 0x85, 0, 0xC8]), Some(Some(Some((50, false, true)))));
        assert_eq!((dw(&[9, 0, 0, 0, 0xC8]), dw(&[9, 0xE6, 0, 0, 0xC8])), (Some(OFF), None));
    }
}
