//! Mice on Realtek's chip.
use super::*;

pub(super) const FAMS: &[Fam] = &[
    fam(0x0BDA, &[0xFFE0, 0xFFE1, 0xFFE5, 0xFFF2], |c| c.iface() == 4 && c.page >= 0xFF00 && c.in_len >= 21 && c.out_len >= 21, Mouse, |io, _| io.ask(&[0xB5, 6], 1500, |r| if r[0] == 0xB4 { power(r[20]) } else { None })),
];

/// The level and, in its top bit, whether it charges; 0, the receiver without its mouse. Keychron's
/// 8K mice (the same chip) say it alike.
pub(super) fn power(b: u8) -> Got {
    if b & 0x7F == 0 { OFF } else { pct(b & 0x7F, b & 0x80 != 0) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels() {
        assert_eq!((power(0), power(0x5A), power(0xDA), power(0x65)), (OFF, pct(90, false), pct(90, true), None));
    }
}
