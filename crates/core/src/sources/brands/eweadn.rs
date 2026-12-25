//! EWEADN S7 and S9, and Machenike L9 X1. Royal Kludge's M3 (`rk`) speaks the same protocol.
use super::*;

pub(super) const FAMS: &[Fam] = &[
    // Receivers: first, whether the mouse is there.
    fam(0x372E, &[0x1026, 0x1033, 0x103D, 0x1055], eweadn_c, Mouse, |io, _| if ask(io, [0, 0x47, 0])? == 1 { level(ask(io, [0, 0x4F, 0x81])?) } else { OFF }),
    // Cables.
    fam(0x372E, &[0x1027, 0x1029, 0x105E, 0x108D], eweadn_c, Mouse, |io, _| level(ask(io, [0, 0x4F, 0x81])?)),
    // Machenike's receiver and cables: numbered questions.
    fam(0x372E, &[0x101F, 0x1020, 0x104F], eweadn_c, Mouse, |io, _| level(ask(io, [2, 0x4F, 0x81])?)),
];

fn eweadn_c(c: &Coll) -> bool {
    c.is(0xFF00, 1) && c.feat_len == 64
}

/// `q` (number, command, its part), after the sum of it all; the first byte of its answer's data.
fn ask(io: &Io, q: [u8; 3]) -> Option<u8> {
    io.set(&[3, sum(&q).wrapping_add(0x50), 0x50, 0, q[0], q[1], q[2]])?;
    // Read sooner, it may still be the answer to the question before.
    ms(100);
    (0..3).find_map(|_| {
        ms(100);
        io.get(3).filter(|r| r[2] == 0 && r[3] > 0 && r[4] == q[0] && (q[0] == 0 || r[5] == 1)).map(|r| r[6])
    })
}

fn level(b: u8) -> Got {
    if b & 0x7F == 0 { OFF } else { pct(b & 0x7F, b & 0x80 != 0) }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An S9 Pro's.
    #[test]
    fn levels() {
        assert_eq!((level(0x5D), level(0xDD), level(0)), (pct(93, false), pct(93, true), OFF));
    }
}
