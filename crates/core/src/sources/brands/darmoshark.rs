//! Mice on Nordic's chip with the protocol of Darmoshark's software: Darmoshark (M3 Pro, M3S Pro,
//! N5, M5 V2 and the V2 ones), Orbital Pathfinder. Keychron's Nordic mice and Waizowl's (`waizowl`) speak it too.
use super::*;

pub(super) const FAMS: &[Fam] = &[
    // Receivers the question is passed on through (bit 6 of its first byte).
    fam(0x1915, &[0x0723, 0x0725, 0x0734, 0x0746], nordic_c, Mouse, |io, _| nordic(io, 0x41, false)),
    // The V2 receivers know their mouse's battery themselves; the mice on their cable.
    fam(
        0x1915,
        &[
            0x0801, 0x0805, 0x072D, 0x073C, 0x0747, 0x0802, 0x0803, 0x0806, 0x0807, 0x0808, 0x0809, 0x080A, 0x0811, 0x0812, 0x0814, 0x0815, 0x0816, 0x0817, 0x0818, 0x0819,
        ],
        nordic_c,
        Mouse,
        |io, _| nordic(io, 1, false),
    ),
];

/// Orbital's has its page and its usage the other way round.
pub(super) fn nordic_c(c: &Coll) -> bool {
    lay(c, 0xFF0A, 1, 65, 65) || lay(c, 1, 0xFF0A, 65, 65)
}

/// `op`: 1, or 0x41 through a receiver. `v2`: the answer is of the second layout.
pub(super) fn nordic(io: &Io, op: u8, v2: bool) -> Got {
    let q = request(op);
    (0..2).find_map(|_| io.ask(&q, 600, |r| level(r, op, v2)))
}

/// 64 bytes that add up to 0xA1, after the report id.
fn request(op: u8) -> [u8; 65] {
    let mut q = [0; 65];
    (q[1], q[3], q[4]) = (op, 0x81, 1);
    q[64] = 0xA1u8.wrapping_sub(sum(&q));
    q
}

/// The first layout has the state in [5] and the level in [6]; the second has there the maker's
/// vendor id, the state in [10] and the level in [11], and says when the mouse is away.
fn level(r: &[u8], op: u8, v2: bool) -> Got {
    if r[0] != op || r[2] <= 0x81 {
        return None;
    }
    let dms = r[6..8] == [0x15, 0x19];
    if dms && (r[3] == 3 || op == 1 && r[4] == 0) {
        return OFF;
    }
    if r[3] != 1 {
        return None;
    }
    let (p, charging) = if v2 || dms { (r[11], matches!(r[10], 1 | 2)) } else { (r[6], matches!(r[5], 1..=3)) };
    if p == 0 { OFF } else { pct(p, charging) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asks() {
        assert_eq!((request(1)[64], sum(&request(0x41))), (0x1E, 0xA1));
    }

    #[test]
    fn answers() {
        // An M5 V2's receiver, the mouse awake and asleep.
        assert_eq!(level(&[1, 0, 0x99, 1, 1, 6, 0x15, 0x19, 8, 8, 0, 0x48], 1, false), pct(72, false));
        assert_eq!(level(&[1, 0, 0x87, 3, 0, 6, 0x15, 0x19, 8, 8, 0, 0], 1, false), OFF);
        // The first layout, charging and full.
        assert_eq!(level(&[0x41, 0, 0x8C, 1, 0, 1, 63, 0, 0, 0, 0, 0], 0x41, false), pct(63, true));
        assert_eq!(level(&[0x41, 0, 0x8E, 1, 0, 2, 100, 0, 0, 0, 0, 0], 0x41, false), pct(100, true));
        // The answer to another question.
        assert_eq!(level(&[0x41, 0, 0x8C, 2, 0, 1, 63, 0, 0, 0, 0, 0], 0x41, false), None);
    }
}
