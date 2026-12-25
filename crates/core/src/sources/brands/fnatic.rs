//! FNATIC.
use super::*;

pub(super) const FAMS: &[Fam] = &[
    // BOLT's receiver. Its cable (2F0E:0204) says 100 % whatever it has: not asked.
    fam(0x2F0E, &[0x0203], |c| lay(c, 0xFF, 1, 65, 65), Mouse, |io, _| {
        io.ask(&[0, 0x0C], 1000, |r| (r[0] == 0x0C).then(|| if r[1] == 0 { OFF } else { pct(r[1], false) }))?
    }),
];
