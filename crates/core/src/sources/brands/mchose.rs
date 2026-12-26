//! MCHOSE's mice (A5, A7, L7, M7, K7, G3 Ultra). The G3 V2 and the G7 are Yongjiaxin's (`yjx`).
use super::*;

pub(super) const FAMS: &[Fam] = &[
    // The first generations: receivers, then cables.
    fam(0x5253, &[0x1020, 0x0031], turned_c, Mouse, turned),
    fam(0x3837, &[0x1001, 0x100A, 0x100B, 0x100C, 0x1012, 0x4015, 0x4016, 0x4018, 0x4019, 0x4021, 0x4023], turned_c, Mouse, turned),
    fam(0x41E4, &[0x1102, 0x1101], turned_c, Mouse, turned),
    // Realtek's vendor id, shared with other makers: by its name.
    fam(0x0BDA, &[0x4762], turned_c, Mouse, |io, d| if matches!(d.name.trim().to_lowercase().as_str(), "a5 ultra" | "mchose a5 ultra" | "g3 mouse 8k") { turned(io, d) } else { None }),
    // The Nordic ones. A question starts the mouse's time to sleep over.
    Fam {
        vid: 0x3837,
        pids: &[
            0x1014, 0x1016, 0x1018, 0x101C, 0x101D, 0x102C, 0x102D, 0x4026, 0x4027, 0x4028, 0x4029, 0x402A, 0x4030, 0x4031, 0x4032, 0x4033, 0x4034, 0x4035, 0x4036, 0x4037, 0x4038,
        ],
        coll: |c| lay(c, 0xFF01, 1, 64, 64),
        kind: Mouse,
        every: 300,
        ask: |io, _| (0..3).find_map(|_| io.ask(&[0x4D, 1, 1, 0, 0, 9, 0, 0, 8], 500, info)),
    },
    // A5 Pro and Pro Max of the first generation: receivers, then cables.
    fam(0x2023, &[0xF013, 0xF015, 0xF018, 0xF017, 0xF019], |c| c.page == 0xFFFF && c.feat_len == 65, Mouse, |io, _| {
        io.set(&[0, 0, 0, 2, 2, 0, 0x83])?;
        (0..5).find_map(|_| {
            ms(60);
            a5(&io.get(0)?)
        })
    }),
];

fn turned_c(c: &Coll) -> bool {
    c.is(0xFF01, 1) && c.feat_len >= 13
}

/// Every byte after the report id is turned over, the padding too. Some models answer on report
/// 0x12, others on 0x11, and each answer wants its question.
fn turned(io: &Io, d: &Dev) -> Got {
    let len = d.colls.iter().rev().find(|c| turned_c(c))?.feat_len;
    let ids: &[u8] = if d.vid == 0x0BDA { &[0x11] } else { &[0x12, 0x11] };
    let mut asleep = false;
    for &id in ids {
        let mut q = vec![0xFF; len.into()];
        (q[0], q[1]) = (id, 0xF9);
        for _ in 0..5 {
            if io.set(&q).is_none() {
                break;
            }
            ms(120);
            match io.get(id).and_then(|r| turned_level(&r)) {
                Some(None) => asleep = true,
                None => {}
                b => return b,
            }
        }
    }
    asleep.then_some(None)
}

/// Turned back: vendor, product, version, flags, level, charging. All 0 when the mouse sleeps.
fn turned_level(r: &[u8]) -> Got {
    if !matches!(r[0], 0x11 | 0x12) || r[1] != 0xF9 {
        return None;
    }
    let b = |i: usize| !r[i];
    let id = |i: usize| u16::from_le_bytes([b(i), b(i + 1)]);
    if r[2..13].iter().all(|&x| x == 0xFF) {
        return OFF;
    }
    if !matches!(id(2), 0x5253 | 0x3837 | 0x41E4 | 0x0BDA | 1) {
        return None;
    }
    // L7 Ultra and Ultra+: a receiver that doesn't reach its mouse.
    let away = matches!(id(4), 0x00B1 | 0x4016) && b(10) & 0x0F == 1;
    if b(11) == 0 || away { OFF } else { pct(b(11), b(12) != 0) }
}

/// `4D 01 FF length command(2) .. .. data xor`; the data: vendor (2), then at [10] the link (0, away),
/// whether it charges and the level. Only 0xFF: the receiver doesn't reach the mouse.
fn info(r: &[u8]) -> Got {
    let n = 8 + usize::from(r[3]);
    if r[0] != 0x4D || r[4..6] != [0, 9] || n > 63 {
        return None;
    }
    if r[3] == 1 && r[8] == 0xFF {
        return OFF;
    }
    if n < 22 || xor(&r[2..n]) != r[n] || r[8..10] != [0x37, 0x38] {
        return None;
    }
    if r[18] == 0 || r[20] == 0 { OFF } else { pct(r[20], r[19] == 1) }
}

fn a5(r: &[u8]) -> Got {
    if r[1] != 0xA1 || r[5..7] != [0, 0x83] {
        return None;
    }
    if r[8] == 0 { OFF } else { pct(r[8], r[7] != 0) }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An A7 V2 Pro on its receiver, on battery and charging, and asleep.
    #[test]
    fn turned_over() {
        let r = |p: u8, c: u8| turned_level(&[0x11, 0xF9, 0xC8, 0xC7, 0xE7, 0xBF, 0xFA, 0xD5, 0xFD, 0xFB, 0xF6, p, c, 0xA8, 0xFF, 0xFF]);
        assert_eq!((r(0xAA, 0xFF), r(0xAA, 0xFE), r(0xFF, 0xFF)), (pct(85, false), pct(85, true), OFF));
        let mut q = [0xFF; 21];
        (q[0], q[1]) = (0x11, 0xF9);
        assert_eq!(turned_level(&q), OFF);
    }

    #[test]
    fn nordic() {
        let mut r = [0u8; 64];
        r[..10].copy_from_slice(&[0x4D, 1, 0xFF, 14, 0, 9, 0, 0, 0x37, 0x38]);
        (r[18], r[19], r[20]) = (2, 1, 64);
        assert_eq!(info(&r), None);
        r[22] = xor(&r[2..22]);
        assert_eq!(info(&r), pct(64, true));
        assert_eq!(info(&[&[0x4Du8, 1, 0xFF, 1, 0, 9, 0, 0, 0xFF, 0xF7][..], &[0; 54]].concat()), OFF);
        // The question, read back.
        assert_eq!(info(&[&[0x4Du8, 1, 1, 0, 0, 9, 0, 0, 8][..], &[0; 55]].concat()), None);
    }

    #[test]
    fn a5_pro() {
        assert_eq!(a5(&[0, 0xA1, 0, 2, 2, 0, 0x83, 1, 25]), pct(25, true));
    }
}
