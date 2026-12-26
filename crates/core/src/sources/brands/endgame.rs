//! Endgame Gear's own protocol (XM2we, OP1we: `areson`).
use super::*;

pub(super) const FAMS: &[Fam] = &[
    // The 4K receiver: XM2w 4k, OP1w 4k.
    fam(0x3367, &[0x1970], |c| c.is(0xFF01, 2) && c.feat_len >= 20, Mouse, |io, _| {
        for tries in 0..2 {
            // After a command that failed (the mouse was asleep) the receiver takes none until it's
            // asked whether it is there, as its software does before each: of itself, of its mouse.
            if tries > 0 && !matches!(run(io, &[0xA1, 0x0F, 1]), Some([1, _])) {
                run(io, &[0xA1, 0x0F, 0x0F]);
            }
            match run(io, &[0xA1, 0xB4]) {
                Some([1, p]) => return pct(p, false),
                Some([8 | 0x11, _]) if tries > 0 => return OFF,
                _ => {}
            }
        }
        None
    }),
];

/// A command's status (1 done, 8 an earlier one failed, 0x11 no mouse) and its answer's first byte.
fn run(io: &Io, q: &[u8]) -> Option<[u8; 2]> {
    io.set(q)?;
    for wait in [150, 200, 400] {
        ms(wait);
        let r = io.get(0xA1)?;
        // 3: busy.
        if r[1] != 3 {
            return Some([r[1], r[16]]);
        }
    }
    None
}
