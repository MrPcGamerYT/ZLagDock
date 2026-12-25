//! NZXT.
use super::*;

pub(super) const FAMS: &[Fam] = &[
    fam(0x1E71, &[0x2101, 0x2129], |c| c.is(0xFFCA, 1), Mouse, |io, _| {
        let (q, unnumbered) = ([0, 0x4E, 2, 0x81, 0, 0xB0], io.out_len() == 65);
        io.ask(&q[usize::from(!unnumbered)..], 800, |r| (r[..3] == [0x4E, 2, 0x97] && r[18] == 0).then(|| pct(r[17], r[22] & 1 != 0)))?
    }),
];
