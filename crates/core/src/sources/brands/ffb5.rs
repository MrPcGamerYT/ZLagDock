//! A mouse chip several brands use (UGREEN, Trust, HP, Lenovo, A4Tech…), on the page 0xFFB5.
use super::*;

pub(super) const FAMS: &[Fam] = &[
    // Its status page, in 4-byte pieces (the one at 0x94), or the report it sends when it wakes.
    fam(ANY, &[], |c| lay(c, 0xFFB5, 1, 8, 8), Mouse, |io, _| io.ask(&[0xB5, 5], 1200, status)),
];

/// Where the level goes, a receiver has 0x40 whenever its mouse is there and 0 when it isn't (seen
/// on one with several mice, at any charge): neither is a level.
fn status(r: &[u8]) -> Got {
    let p = match r[..4] {
        [0xB5, 5, 0x94, 4] => r[6],
        [0xB5, 0x67, ..] => r[7],
        _ => return None,
    };
    if matches!(p, 0 | 0x40) { OFF } else { pct(p, false) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_flag_is_no_level() {
        assert_eq!(status(&[0xB5, 5, 0x94, 4, 0x35, 9, 0x40, 0x38]), OFF);
        assert_eq!(status(&[0xB5, 5, 0x90, 4, 0x35, 9, 0x40, 0x38]), None);
        assert_eq!(status(&[0xB5, 5, 0x94, 4, 0x35, 9, 0x52, 0x38]), pct(82, false));
    }
}
