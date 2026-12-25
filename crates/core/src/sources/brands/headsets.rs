//! Headsets whose maker has one protocol for one or two models.
use super::*;

pub(super) const FAMS: &[Fam] = &[
    // HECATE G5 Max and G2 MAX, on their receivers, and the G5 Max on its cable.
    fam(0x35BB, &[0xA00B, 0xA239], |c| lay(c, 0xFF02, 2, 64, 64), Audio, |io, _| io.ask(&[0xD0, 0x35, 0xBB, 1], 1200, |r| hecate(r, 0xD0))?),
    fam(0x35BB, &[0xA211], |c| lay(c, 0xFF02, 2, 64, 64), Audio, |io, _| io.ask(&[0xE0, 0x35, 0xBB, 1], 800, |r| hecate(r, 0xE0))?),
    // Edifier Halo Space.
    fam(0x2D99, &[0xE049], |c| lay(c, 0xFF14, 1, 64, 64), Audio, |io, _| io.ask(&[0x2E, 0xAA, 0xEC, 0xD0, 0, 0, 0x66], 800, halo)?),
    // Alienware AW920H.
    fam(0x413C, &[0xA515], |c| lay(c, 0xFF13, 1, 62, 62), Audio, alienware),
    // Lenovo Wireless VoIP Headset: the state, its second byte an error while it's off.
    fam(0x17EF, &[0xA07D], |c| c.is(0xFF07, 0x0222) && c.feat_len >= 2, Audio, |io, _| {
        io.set(&[0x24, 1])?;
        io.hear(800, |r| (r[..2] == [0x27, 1]).then(|| if r[2] == 0 { pct(r[7], false) } else { OFF }))?
    }),
    // MOONDROP GM01 Pro: whether the headset is linked, then its level.
    fam(0x35D8, &[0x0133], |c| c.is(0x000C, 1) && c.out_len >= 4 && c.in_len >= 10, Audio, |io, _| {
        if io.ask(&[0x4B, 0x80, 0x31, 0], 400, |r| (r[..3] == [0x4B, 0x80, 0x31] && r[3] >= 1).then(|| r[4]))? == 0 {
            return OFF;
        }
        io.ask(&[0x4B, 0x80, 0x27, 0], 400, moondrop)?
    }),
    // Fractal Scape, on its dongle and its cable (2001).
    fam(0x36BC, &[0x0001, 0x2001], |c| c.is(0xFF00, 1) && c.in_len >= 24 && c.out_len >= 3, Audio, |io, _| {
        io.ask(&[2, 0xF1, 0x21], 1000, |r| (r[..3] == [2, 0xF1, 0x21] && r[15] > 0).then(|| pct(r[15], r[23] == 1)))?
    }),
    // iKF V11 Pro and its like.
    fam(0x38B1, &[0x3411, 0x3412, 0x3418, 0x3419, 0x341A], |c| lay(c, 0xFF00, 1, 64, 64), Audio, |io, _| {
        io.ask(&[2, 0x55, 0x80, 0, 6, 0, 0xFF, 0, 2, 0xFA, 0x0C, 0xAA], 1000, ikf)?
    }),
    // MCHOSE V9 Pro 2 and R9.
    fam(0x3837, &[0x6011, 0x6013], |c| c.is(0xFF07, 0x0222) && c.in_len >= 64 && c.out_len >= 64, Audio, |io, _| {
        io.ask(&[0x55, 0xAA, 1, 0, 1, 0, 1, 0x0B, 0], 1000, mchose)?
    }),
    // VGN OMNISOUND: 55 65 %, after the request read back.
    fam(0x372E, &[0x10BB], |c| c.is(0x000C, 1) && c.out_len >= 63 && c.in_len >= 3, Audio, |io, _| {
        io.ask(&[0x55, 0x65, 1], 800, |r| (r[..2] == [0x55, 0x65] && r[2] > 1).then(|| pct(r[2], false)))?
    }),
];

/// Report, 35 BB, how many bytes, 0, linked, %, charging (1; not there on a 3-byte one). Some G5 Max
/// (10 bytes) never say linked, with their level right.
fn hecate(r: &[u8], id: u8) -> Option<Got> {
    if r[..3] != [id, 0x35, 0xBB] || r[3] < 3 || r[4] != 0 {
        return None;
    }
    Some(match r[6] {
        _ if r[5] != 1 && r[3] <= 4 => OFF,
        p @ 1..=100 => pct(p, r[3] > 3 && r[7] == 1),
        _ => None,
    })
}

/// 2F BB EC D0 00 01, % ^ 0xA5, the sum of those after the first.
fn halo(r: &[u8]) -> Option<Got> {
    (r[..6] == [0x2F, 0xBB, 0xEC, 0xD0, 0, 1] && r[7] == sum(&r[1..7])).then(|| pct(r[6] ^ 0xA5, false))
}

/// Now and then a query gets no answer, and none does while the headset is off.
fn alienware(io: &Io, _: &Dev) -> Got {
    for _ in 0..3 {
        io.write(&[6, 0xC0, 0x0A])?;
        for _ in 0..9 {
            ms(20);
            if let Some(b) = io.input(7).and_then(|r| aw920(&r)) {
                return b;
            }
        }
    }
    None
}

/// 07 C0 0A 09 00, linked, %, charging, critical, …, its % then (11), charge mode, the xor of
/// those from the 09.
fn aw920(r: &[u8]) -> Option<Got> {
    let mine = r[..4] == [7, 0xC0, 0x0A, 9] && r[13] == xor(&r[3..13]) && r[6] != 0;
    mine.then(|| pct(if r[8] == 1 { r[11] } else { r[6] }, r[7] == 1))
}

/// 4B 80 27, how many bytes, …, linked, %.
fn moondrop(r: &[u8]) -> Option<Got> {
    (r[..3] == [0x4B, 0x80, 0x27] && r[3] >= 6 && r[8] != 0).then(|| pct(r[9], false))
}

/// 03 55 80 00, length, 00, FF, sequence, 04, what (0C, the battery), %, …, AA.
fn ikf(r: &[u8]) -> Option<Got> {
    (r[..6] == [3, 0x55, 0x80, 0, 8, 0] && r[6] == 0xFF && r[8..10] == [4, 0x0C] && r[13] == 0xAA && r[10] > 0).then(|| pct(r[10], false))
}

/// 55, AA 01, 1 if it has a checksum, length, 00 and 01 0B (the answer) or 04 22 (its own notice),
/// 0 off, then charging and %.
fn mchose(r: &[u8]) -> Option<Got> {
    let end = 7 + usize::from(r[4]);
    let mine = r[..3] == [0x55, 0xAA, 1] && r[4] >= 3 && matches!(r[5..8], [0, 1, 0x0B] | [0, 4, 0x22]);
    let check = if r[3] == 1 { xor(r.get(3..end)?) } else { 0 };
    (mine && *r.get(end)? == check).then(|| if r[8] == 0 { OFF } else { pct(r[9] & 0x7F, r[9] & 0x80 != 0) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers() {
        // Real answers: an Edifier Halo Space at 35 %, an AW920H at 95 %, a GM01 Pro at 50 % and an
        // iKF V11 Pro at 90 % (after its acknowledgement).
        assert_eq!(halo(&[0x2F, 0xBB, 0xEC, 0xD0, 0, 1, 0x86, 0xFE]), Some(pct(35, false)));
        assert_eq!(aw920(&[7, 0xC0, 0x0A, 9, 0, 1, 0x5F, 0, 0, 0x1C, 0x10, 0x5F, 2, 6]), Some(pct(95, false)));
        assert_eq!(moondrop(&[0x4B, 0x80, 0x27, 6, 0, 0, 0, 0, 1, 0x32]), Some(pct(50, false)));
        assert_eq!(ikf(&[3, 0x55, 0x80, 0, 5, 0, 0xFF, 0, 1, 0xFE, 0xAA, 0, 0, 0]), None);
        assert_eq!(ikf(&[3, 0x55, 0x80, 0, 8, 0, 0xFF, 0, 4, 0x0C, 0x5A, 0, 0, 0xAA]), Some(pct(90, false)));
        // Laid out as documented: on, off, and the request read back.
        assert_eq!(hecate(&[0xD0, 0x35, 0xBB, 0x0A, 0, 1, 70, 1], 0xD0), Some(pct(70, true)));
        assert_eq!(hecate(&[0xD0, 0x35, 0xBB, 0x0A, 0, 0, 73, 0], 0xD0), Some(pct(73, false)));
        assert_eq!(hecate(&[0xD0, 0x35, 0xBB, 4, 0, 0, 70, 0], 0xD0), Some(OFF));
        assert_eq!(hecate(&[0xD0, 0x35, 0xBB, 1, 0, 0, 0, 0], 0xD0), None);
        assert_eq!(mchose(&[0x55, 0xAA, 1, 0, 3, 0, 1, 0x0B, 1, 0x80 | 64, 0]), Some(pct(64, true)));
        assert_eq!(mchose(&[0x55, 0xAA, 1, 0, 1, 0, 1, 0x0B, 0, 0]), None);
    }
}
