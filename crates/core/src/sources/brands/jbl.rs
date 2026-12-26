//! JBL Quantum (Harman).
use super::*;

pub(super) const FAMS: &[Fam] = &[
    // Q350, Q360, Q610, Q810, Q910, Q800, Q600.
    fam(0x0ECB, &[0x206B, 0x2115, 0x205C, 0x2069, 0x2088, 0x203E, 0x203C], |c| c.feat_len >= 2, Audio, |io, _| {
        // A report it doesn't have is answered with the last one it gave.
        let of = |id| io.get(id).filter(|r| r[0] == id).map(|r| r[1]);
        match of(0x68)? {
            // Off, the dongle still says its last level.
            0 => OFF,
            1 => pct(of(0x49)?, false),
            _ => None,
        }
    }),
    // Q650, Q650X, Q950, Q950X, Q520, Q520X, Q850: "get device info", its battery (0x000D).
    fam(
        0x0ECB,
        &[0x2125, 0x2126, 0x213B, 0x213D, 0x2127, 0x2128, 0x213E, 0x2140, 0x218D, 0x218E, 0x21A7, 0x21A9, 0x219A, 0x219B],
        |c| c.page == 0xFF12 && c.feat_len >= 11 && c.in_len >= 16,
        Audio,
        |io, _| {
            io.set(&[0x88, 0, 0xDD, 1, 0, 1, 0, 2, 0, 0x0D, 0])?;
            io.hear(800, info)?
        },
    ),
];

/// 86 00 DD 01 00 01, … , flags (bit 7: an error), what (0D 00), its length, charging and %.
fn info(r: &[u8]) -> Option<Got> {
    let mine = r[..6] == [0x86, 0, 0xDD, 1, 0, 1] && r[10] & 0x80 == 0 && r[11..13] == [0x0D, 0] && r[13..15] != [0, 0];
    mine.then(|| pct(r[15] & 0x7F, r[15] & 0x80 != 0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers() {
        let mut r = [0x86, 0, 0xDD, 1, 0, 1, 0, 2, 0, 0, 0, 0x0D, 0, 1, 0, 0x80 | 55];
        assert_eq!(info(&r), Some(pct(55, true)));
        r[10] = 0x80;
        assert_eq!(info(&r), None);
    }
}
