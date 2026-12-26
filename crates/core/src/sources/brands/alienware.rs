//! Alienware.
use super::*;

pub(super) const FAMS: &[Fam] = &[
    // Pro Wireless keyboard: a feature report, answered as an input one.
    fam(0x413C, &[0x211D], |c| c.is(0xFF00, 1) && c.iface() == 1 && c.feat_len == 65, Keyboard, |io, _| {
        io.set(&[0, 0x0E, 0xA1])?;
        io.hear(1000, |r| (r[..2] == [0x0E, 0xA1] && r[2] > 0).then(|| pct(r[2], r[3] == 4)))?
    }),
];
