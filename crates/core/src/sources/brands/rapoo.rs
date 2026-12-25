//! Rapoo: its receivers and cables say the battery by themselves.
use super::*;

/// Its mice before the Nordic ones (VT9 Pro and Air, VT3 Pro and Pro Max, VT1 Pro Max, MT760).
const OLD: &[u16] = &[0x1200, 0x1205, 0x4405, 0x1211, 0x1215, 0x4415, 0x1233, 0x4433, 0x1235, 0x1244, 0x1601, 0x185A, 0x418A, 0x1870];
/// V700DIY-75, V700DIY-98.
const KEYS: &[u16] = &[0x1907, 0x1924, 0x4824];

pub(super) const FAMS: &[Fam] = &[
    // The same collection twice, only the 7-byte one says it: every 3 s, while the mouse moves.
    fam(0x24AE, OLD, |c| c.is(0xFF00, 2) && c.in_len == 7, Mouse, |io, _| io.hear(4000, old)),
    // Keyboards: every 5 s.
    fam(0x24AE, KEYS, |c| c.is(0xFF00, 2) && c.in_len >= 9, Keyboard, |io, _| io.hear(5500, keyboard)),
    // VT3SE: asked on one collection, answers on another; it tells no charging.
    fam(0x24AE, &[0x189F], |c| c.is(0xFF02, 1) && c.feat_len == 9, Mouse, |io, d| {
        let ans = Io::open(d.colls.iter().find(|c| c.is(0xFF01, 1) && c.in_len >= 8)?)?;
        io.set(&[0, 0x80, 1, 0, 0, 0, 0, 0, 0x7E])?;
        ans.hear(2000, |r| (r[..2] == [6, 0x56]).then(|| pct(r[2], false)))?
    }),
    // The Nordic ones (VT0 to VT9 of 2024 on): every 3 s, every 6 to 10 s at rest.
    fam(0x24AE, &[], |c| c.is(0xFF00, 2) && c.in_len >= 9, Mouse, |io, d| {
        if OLD.contains(&d.pid) || KEYS.contains(&d.pid) {
            return None;
        }
        let whole = d.colls.iter().any(|c| c.is(0xFF00, 2) && c.in_len == 19);
        io.hear(7000, |r| nordic(r, whole))
    }),
];

/// `BB B0 mode dpi dpi state level`: 7F % while charging is no level.
fn old(r: &[u8]) -> Got {
    match (r[0], r[1], r[5], r[6]) {
        (0xBB, 0xB0, s @ 1..=2, p @ 0..=100) => pct(p, s == 2),
        (0xBB, 0xB0, 2, _) => OFF,
        _ => None,
    }
}

fn keyboard(r: &[u8]) -> Got {
    if r[..2] == [0xBD, 1] && matches!(r[7], 1 | 2) { pct(r[8], r[7] == 2) } else { None }
}

/// Report 7: the link in the low half of [1] (0, its receiver), the state in [7], the level in [8]
/// (0, not measured). `whole`: the 19-byte form, whose last byte says whether the mouse is linked.
fn nordic(r: &[u8], whole: bool) -> Got {
    if r[0] != 7 || r[7] > 3 {
        return None;
    }
    if r[8] == 0 || whole && r[1] & 0x0F == 0 && r[18] & 0x80 == 0 {
        return OFF;
    }
    pct(r[8], r[7] >= 2)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Reports read on the mice.
    #[test]
    fn reports() {
        // VT9 Pro, on battery and charging.
        assert_eq!(old(&[0xBB, 0xB0, 0x42, 0x20, 3, 1, 0x64]), pct(100, false));
        assert_eq!(old(&[0xBB, 0xB0, 0x71, 0x84, 3, 2, 0x5F]), pct(95, true));
        assert_eq!(old(&[0xBB, 0xB0, 0x71, 0x84, 3, 2, 0x7F]), OFF);
        // VT3 Max of the second generation (state 0), VT3S V2, VT3 Pro V2 charging.
        let r = |b: [u8; 19]| nordic(&b, true);
        assert_eq!(r([7, 0x20, 0, 0x20, 3, 0x20, 3, 0, 0x4C, 0, 3, 1, 1, 0x17, 0x46, 0, 0, 1, 0xB8]), pct(76, false));
        assert_eq!(r([7, 0x20, 2, 0xB0, 4, 0xB0, 4, 1, 0x0A, 0, 3, 0x82, 0, 0x64, 0x46, 1, 2, 3, 0xB5]), pct(10, false));
        assert_eq!(r([7, 0x40, 0, 8, 7, 8, 7, 2, 0x55, 0, 3, 1, 0, 0xA5, 0x46, 0x10, 2, 2, 0xA3]), pct(85, true));
        // The receiver without its mouse.
        assert_eq!(r([7, 0x20, 0, 0x20, 3, 0x20, 3, 1, 0x4C, 0, 3, 1, 1, 0x17, 0x46, 0, 0, 1, 0x38]), OFF);
        // V700DIY-75.
        assert_eq!(keyboard(&[0xBD, 1, 0, 0x6E, 0x64, 0x64, 0, 1, 0x46]), pct(70, false));
    }
}
