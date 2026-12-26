//! CHERRY XTRFY's M50 (its other mice: `compx`; CHERRY's keyboards: `evision`).
use super::*;

pub(super) const FAMS: &[Fam] = &[
    fam(0x046A, &[0x01D3], |c| lay(c, 0xFFA0, 2, 64, 64), Mouse, |io, _| io.ask(&[0xA0, 2], 600, m50)?),
];

/// Tagged values: 02 25 is the level's tag. The charging state isn't known.
fn m50(r: &[u8]) -> Option<Got> {
    (r[..2] == [0xA1, 2] && r[20..22] == [2, 0x25] && r[22] > 0).then(|| pct(r[22], false))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Its receiver's answer: 99 %.
    #[test]
    fn answers() {
        let r: [u8; 26] = [0xA1, 2, 4, 1, 0x18, 0, 2, 0x11, 0x6A, 4, 0xD2, 1, 2, 0x13, 0, 0, 0, 0, 0, 0, 2, 0x25, 0x63, 2, 0x26, 1];
        assert_eq!(m50(&r), Some(pct(99, false)));
    }
}
