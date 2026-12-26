//! BIGBIG WON's controllers (Rainbow 2; 3, Blitz 2 and Gale by its id) and MOJHON's Gale 2, which speaks the same.
use super::*;

pub(super) const FAMS: &[Fam] = &[
    fam(0x413D, &[0x2104], |c| c.is(0xFF7A, 1) && c.out_len >= 64, Gamepad, |io, _| io.ask(ASK, 800, power)?),
    fam(0xE2B7, &[0x122C], |c| lay(c, 0xFFAB, 1, 65, 65), Gamepad, |io, _| io.ask(ASK, 800, power)?),
];

/// Read register 04, the power: a frame's start, its length, the register, their sum.
const ASK: &[u8] = &[0, 0xA5, 4, 4, 0xAD];

/// The level, whether it charges, and the sum.
fn power(r: &[u8]) -> Option<Got> {
    (r[..3] == [0xA5, 6, 4] && sum(&r[..5]) == r[5]).then(|| pct(r[3], r[4] == 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels() {
        let mut r = [0u8; 64];
        r[..6].copy_from_slice(&[0xA5, 6, 4, 0x4F, 0, 0xFE]);
        assert_eq!(power(&r), Some(Some(Some((79, false, false)))));
        r[4] = 1;
        assert_eq!(power(&r), None);
    }
}
