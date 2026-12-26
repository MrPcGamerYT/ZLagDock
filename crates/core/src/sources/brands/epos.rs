//! EPOS gaming headsets (Sennheiser's before).
use super::*;

pub(super) const FAMS: &[Fam] = &[
    // The dongles of the H3PRO Hybrid, GSP 670 (both makers' GSA 70) and GSA 70S, then the cables of
    // the first two.
    fam(0x1395, &[0x0303, 0x0089, 0x0300, 0x0301], epos_c, Audio, |io, d| epos(io, d, 5)),
    fam(0x1395, &[0x0101, 0x008A], epos_c, Audio, |io, d| epos(io, d, 1)),
];

/// Its reports are 107 bytes: one of any other length restarts the GSA 70.
fn epos_c(c: &Coll) -> bool {
    c.page >= 0xFF00 && c.usage == 1 && c.out_len == 107 && c.in_len >= 19
}

/// Command 0x12, 3 (the battery) to `to`: 5 the headset behind a dongle, 1 the USB device itself.
fn epos(io: &Io, d: &Dev, to: u8) -> Got {
    let r = io.ask(&[1, 0xEB, 0xFE, 1, 0, 4, 0, to, 0, 4, 0, 0xA5, 0, 0x12, 0, 3, 0], 1000, |r| answer(r, to))?;
    // The H3PRO's goes in steps of 20.
    r.map_or(OFF, |p| pct(p, false).map(|b| b.map(|(p, c, _)| (p, c, matches!(d.pid, 0x0303 | 0x0101)))))
}

/// 01 EB FE, then words: 1, 4, from (who was asked, less 1), length, checksum, 0x12, 3, %. A dongle
/// that hands the request back as itself (1) has its headset off: Some(None).
fn answer(r: &[u8], to: u8) -> Option<Option<u8>> {
    if r[..7] != [1, 0xEB, 0xFE, 1, 0, 4, 0] || r[8] != 0 || r[13..17] != [0x12, 0, 3, 0] {
        return None;
    }
    match (r[7], r[9], r[18]) {
        (1, ..) if to == 5 => Some(None),
        (from, 6, 0) if from == to - 1 && r[17] <= 100 => Some(Some(r[17])),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers() {
        // An H3PRO on its cable at 40 %; the request read back.
        assert_eq!(answer(&[1, 0xEB, 0xFE, 1, 0, 4, 0, 0, 0, 6, 0, 0x5F, 0, 0x12, 0, 3, 0, 0x28, 0], 1), Some(Some(40)));
        let q = |to| [1, 0xEB, 0xFE, 1, 0, 4, 0, to, 0, 4, 0, 0xA5, 0, 0x12, 0, 3, 0, 0, 0];
        assert_eq!(answer(&q(1), 1), None);
        assert_eq!(answer(&q(5), 5), None);
        // Behind a dongle: off.
        assert_eq!(answer(&q(1), 5), Some(None));
    }
}
