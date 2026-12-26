//! VGN's mice that aren't on Compx's chip (those: `compx`), as VGN HUB asks them.
use super::*;

pub(super) const FAMS: &[Fam] = &[
    // Dragonfly 3 SE, 3 Pro (Yongjiaxin).
    fam(0x391D, &[0x1A01, 0x1A03, 0x1A09, 0x1A0A, 0x1A14, 0x1A16], |c| lay(c, 0xFF01, 0x10, 65, 65), Mouse, |io, _| {
        io.ask(&[0, 0x55, 0x30], 800, |r| (r[..2] == [0x55, 0x30] && r[8] > 0).then(|| pct(r[8], r[9] == 1)))?
    }),
    // Dragonfly F1 V2 Extreme, Falcon 3 Extreme: no charging state.
    fam(0x391D, &[0x1A18, 0x1A29, 0x1A2A], |c| c.is(0xFFA0, 2) && c.out_len >= 8 && c.in_len >= 8, Mouse, |io, _| {
        io.ask(&[0xA0, 2, 0x25], 800, |r| (r[..3] == [0xA0, 2, 0x25] && r[3] > 0).then(|| pct(r[3], false)))?
    }),
    // Dragonfly and Falcon Turbo: no charging state, 0 asleep.
    fam(
        0x391D,
        &[0x1A20, 0x1A21, 0x1A22, 0x1A23, 0x1A35, 0x1A36, 0x1A3B, 0x1A3C, 0x1A3E],
        |c| lay(c, 0xFFC1, 1, 64, 64),
        Mouse,
        |io, _| io.ask(&[0xB3, 6], 600, turbo)?,
    ),
    // Dragonfly King.
    fam(0x372E, &[0x10AD], king_c, Mouse, king),
    fam(0x9981, &[0x7002], king_c, Mouse, king),
];

fn turbo(r: &[u8]) -> Option<Got> {
    (r[..2] == [0xB4, 6]).then(|| if r[20] & 0x7F == 0 { OFF } else { pct(r[20] & 0x7F, false) })
}

fn king_c(c: &Coll) -> bool {
    c.is(0xFF10, 0x10) && c.out_len >= 9 && c.in_len >= 18
}

fn king(io: &Io, _: &Dev) -> Got {
    io.ask(&[0x20, 0x11, 0, 1, 1, 0, 1, 0, 8], 800, king_bat)?
}

/// Bit 1 of byte 16: it isn't on its cable.
fn king_bat(r: &[u8]) -> Option<Got> {
    (r[0] == 0x20 && r[8] == 8 && r[17] > 0).then(|| pct(r[17], r[16] & 2 == 0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers() {
        let mut r = [0u8; 64];
        (r[0], r[1], r[20]) = (0xB4, 6, 0x80 | 70);
        assert_eq!(turbo(&r), Some(pct(70, false)));
        let mut r = [0u8; 64];
        (r[0], r[8], r[16], r[17]) = (0x20, 8, 2, 66);
        assert_eq!(king_bat(&r), Some(pct(66, false)));
        r[17] = 0;
        assert_eq!(king_bat(&r), None);
    }
}
