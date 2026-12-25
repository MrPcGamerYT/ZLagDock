//! Ninjutso: Sora V2 and the like (on Nordic's vendor id), Sora V3 and Ten (on PixArt's).
use super::*;

pub(super) const FAMS: &[Fam] = &[
    fam(
        0x1915,
        &[0xAC11, 0xAC12, 0xAC13, 0xAC1C, 0xAD8C, 0xAE1C, 0xAE11, 0xAE12, 0xAE13, 0xAE14, 0xAE15, 0xAE16],
        |c| c.page >= 0xFF00 && c.feat_len >= 32,
        Mouse,
        |io, d| {
            let cable = matches!(d.pid, 0xAC11..=0xAC13 | 0xAE11..=0xAE16);
            let mut off = false;
            // A mouse that wakes up is first said not to be there.
            for _ in 0..3 {
                io.set(&[5, 0x15, 0, 0, 1])?;
                ms(80);
                match sora(&io.get(5)?, cable) {
                    Some(Some(None)) => off = true,
                    Some(Some(b)) => return Some(b),
                    _ => {}
                }
            }
            off.then_some(None)
        },
    ),
    // Sora V3 (receiver, cable), Ten (receiver, cables).
    fam(0x093A, &[0xEB02, 0xE010, 0xEB01, 0xE020, 0xEA01], |c| c.is(0xFF01, 1) && c.feat_len == 16, Mouse, |io, d| {
        // 0x13: whether the Ten's receiver has its mouse.
        if d.pid == 0xEB01 && value(io, 0x13) == Some(0) {
            return OFF;
        }
        match value(io, 0x12)? {
            0 => OFF,
            p => pct(p, value(io, 0x11).is_some_and(|c| c != 0)),
        }
    }),
];

/// Bytes 9 to 12: the level (0 when full), charging, full, there. All 0: the request itself, or no
/// mouse. Some(OFF): the receiver has no mouse.
fn sora(r: &[u8], cable: bool) -> Option<Got> {
    if r[..2] != [5, 0x15] {
        return None;
    }
    match (r[9], r[10], r[11], r[12]) {
        (.., 0) if !cable => Some(OFF),
        (0, 0, 0, 0) => None,
        (p, c, full, _) => Some(pct(if full != 0 || p == 0 { 100 } else { p }, c != 0)),
    }
}

/// The value of read `cmd` (0x12 level, 0x11 charging).
fn value(io: &Io, cmd: u8) -> Option<u8> {
    for _ in 0..3 {
        io.set(&[6, cmd, 0, 0, 1])?;
        for wait in [30, 60] {
            ms(wait);
            let r = io.get(6)?;
            if r[..2] == [6, cmd] {
                return Some(r[8]);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels() {
        let r = |p, c, full, there| -> [u8; 13] { [5, 0x15, 0, 0, 0, 0, 0, 0, 0, p, c, full, there] };
        assert_eq!(sora(&r(64, 1, 0, 1), false), Some(pct(64, true)));
        assert_eq!(sora(&r(0, 0, 0, 1), false), Some(pct(100, false)));
        assert_eq!(sora(&r(64, 0, 0, 0), false), Some(OFF));
        assert_eq!((sora(&r(64, 0, 0, 0), true), sora(&r(0, 0, 0, 0), true)), (Some(pct(64, false)), None));
    }
}
