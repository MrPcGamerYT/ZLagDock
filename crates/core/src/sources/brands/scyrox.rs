//! Scyrox's V12M mice behind their receivers (its others: `compx`).
use super::*;

pub(super) const FAMS: &[Fam] = &[
    // V12M Ultra: the device's card.
    fam(0x395A, &[0x000A], |c| lay(c, 0xFF00, 2, 64, 64), Mouse, |io, _| {
        io.ask(&frame(0x2E), 600, |r| (r[..2] == [8, 0x0E]).then(|| pct(r[4], r[5] == 1)))?
    }),
    // V12M: its profiles, of which the active one brings the level; it doesn't say if it charges.
    fam(0x395A, &[0x0006], |c| lay(c, 0xFF00, 2, 64, 64), Mouse, |io, _| io.ask(&frame(1), 1000, profile)?),
];

/// A read; its last byte is the sum of the rest.
fn frame(cmd: u8) -> [u8; 64] {
    let mut q = [0u8; 64];
    (q[0], q[1], q[63]) = (8, cmd, cmd.wrapping_add(8));
    q
}

/// The active profile (byte 4 its number, 5 the active one's).
fn profile(r: &[u8]) -> Option<Got> {
    (r[..2] == [8, 1] && r[3] != 0 && r[4] == r[5] && r[4] <= 3 && (1..=5).contains(&r[7]) && r[62] != 1).then(|| pct(r[20], false))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames() {
        assert_eq!((frame(0x2E)[63], frame(1)[63]), (0x36, 9));
        assert_eq!(profile(&frame(1)), None);
        let mut r = [0u8; 64];
        (r[0], r[1], r[3], r[4], r[5], r[7], r[20]) = (8, 1, 1, 2, 2, 4, 77);
        assert_eq!(profile(&r), Some(pct(77, false)));
        r[5] = 1;
        assert_eq!(profile(&r), None);
    }
}
