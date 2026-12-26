//! NuPhy, on G-COME's chip.
use super::*;

pub(super) const FAMS: &[Fam] = &[
    // The WH80 on its cable, the Kick75's receiver: the level alone. The WH80's receiver: all its block.
    fam(0x19F5, &[0xA011, 0x6139, 0x2620], nuphy_c, Keyboard, |io, _| nuphy(io, 0x20, 1, 8)),
    fam(0x19F5, &[0x8F01], nuphy_c, Keyboard, |io, _| nuphy(io, 0x40, 0x36, 40)),
];

fn nuphy_c(c: &Coll) -> bool {
    lay(c, 1, 0, 65, 65)
}

/// Reads `n` bytes of the keyboard's settings from `from`, the battery at `at` in the answer.
fn nuphy(io: &Io, from: u8, n: u8, at: usize) -> Got {
    io.ask(&[0, 0x55, 5, 0, n.wrapping_add(from), n, from], 600, |r| parse(r, from, n, at))
}

/// The answer, with the sum of all from byte 4 at 3: the level, bit 7 charging. Or what the receiver
/// tells by itself: the battery (7), the keyboard gone (6).
fn parse(r: &[u8], from: u8, n: u8, at: usize) -> Got {
    match r[..3] {
        [0xAA, 5, 0] if r[4..6] == [n, from] && r[3] == sum(&r[4..64]) && r[at] & 0x7F > 0 => pct(r[at] & 0x7F, r[at] & 0x80 != 0),
        [0xFA, 0xFB, 7] if r[5] > 0 => pct(r[5], matches!(r[4], 1..=3)),
        [0xFA, 0xFB, 6] if r[3] == 0 => OFF,
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Captured from a WH80 on its cable: 100 %, charging.
    #[test]
    fn answers() {
        let mut r = [0u8; 64];
        r[..9].copy_from_slice(&[0xAA, 5, 0, 5, 1, 0x20, 0, 0, 0xE4]);
        assert_eq!(parse(&r, 0x20, 1, 8), Some(Some((100, true, false))));
        r[3] = 6; // a wrong sum
        assert_eq!(parse(&r, 0x20, 1, 8), None);
    }
}
