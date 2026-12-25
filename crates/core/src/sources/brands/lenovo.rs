//! Lenovo's Legion M410.
use super::*;

pub(super) const FAMS: &[Fam] = &[
    // Its cable, its receiver.
    fam(0x17EF, &[0x6197, 0x6198], |c| lay(c, 0xFF1C, 0x92, 64, 64), Mouse, |io, d| {
        let to: u8 = if d.pid == 0x6197 { 0x38 } else { 0x18 };
        // Byte 1 is the sum of those after it.
        (0..2).find_map(|_| io.ask(&[4, 0x1A + to, 0, 0x1A, to], 500, |r| m410(r, to)))?
    }),
];

/// FE or FF in byte 7: asleep. The request itself has no level.
fn m410(r: &[u8], to: u8) -> Option<Got> {
    let ours = r[0] == 4 && r[3..7] == [0x1A, to, 0, 0];
    match (r[7], r[8]) {
        (0xFE.., _) if ours => Some(OFF),
        (_, 1..) if ours => Some(pct(r[8], r[9] == 1)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// On battery (56 %), on its cable (82 %), asleep; the request.
    #[test]
    fn answers() {
        assert_eq!(m410(&[4, 0x32, 0, 0x1A, 0x18, 0, 0, 0, 0x38, 0], 0x18), Some(pct(56, false)));
        assert_eq!(m410(&[4, 0x52, 0, 0x1A, 0x38, 0, 0, 0, 0x52, 1], 0x38), Some(pct(82, true)));
        assert_eq!(m410(&[4, 0x32, 0, 0x1A, 0x18, 0, 0, 0xFF, 0, 0], 0x18), Some(OFF));
        assert_eq!(m410(&[4, 0x32, 0, 0x1A, 0x18, 0, 0, 0, 0, 0], 0x18), None);
    }
}
