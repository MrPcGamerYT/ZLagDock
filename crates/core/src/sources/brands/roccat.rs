//! ROCCAT.
use super::*;

pub(super) const FAMS: &[Fam] = &[
    // Syn Max Air.
    fam(0x1E7D, &[0x3A3F], |c| c.is(0xFF00, 1) && c.out_len >= 64, Audio, |io, _| {
        io.ask(&[0, 0x8A, 7, 6, 1], 1500, |r| (r[..4] == [0x8A, 0x83, 6, 2]).then(|| syn(u16::from_le_bytes([r[6], r[7]]), r[10] == 1)))?
    }),
];

/// Its cell's mV as a percentage, by its own curve in use. Charging raises it by 200 to 300 mV:
/// only near then.
fn syn(mv: u16, charging: bool) -> Got {
    let p = curve(mv, &[
        (4080, 100), (4040, 97), (4000, 92), (3960, 86), (3920, 78), (3900, 74), (3880, 70), (3840, 66), (3820, 63), (3800, 60),
        (3780, 53), (3760, 45), (3740, 34), (3720, 26), (3700, 20), (3680, 15), (3660, 11), (3640, 7), (3600, 3), (3500, 0),
    ]);
    Some(Some((p, charging, charging)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers() {
        assert_eq!(syn(3800, false), pct(60, false));
        assert_eq!(syn(3750, false), pct(39, false));
    }
}
