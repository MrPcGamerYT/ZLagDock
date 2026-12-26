//! Gsky's wireless module: Red Square, Dark Project.
use super::*;

pub(super) const FAMS: &[Fam] = &[fam(0x342D, &[0xE411], |c| lay(c, 0xFF60, 0x61, 33, 33), Keyboard, |io, _| {
    // Report 7 on Red Square's, none on Dark Project's: Windows refuses the one the receiver hasn't.
    [7u8, 0].iter().find_map(|&id| io.ask(&[id, 5, 1, 1, 0x0A, 7, 0x8B], 800, parse))
})];

/// The module's settings (0x8B): the sleep time, the debounce, the level. It doesn't tell the charger.
fn parse(r: &[u8]) -> Got {
    let r = if r[0] == 7 { &r[1..] } else { r };
    if r[..6] == [5, 0xA1, 1, 0x0A, 7, 0x8B] && r[8] > 0 { pct(r[8], false) } else { None }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers() {
        assert_eq!(parse(&[5, 0xA1, 1, 0x0A, 7, 0x8B, 5, 8, 76, 0x37]), Some(Some((76, false, false))));
        assert_eq!(parse(&[7, 5, 0xA1, 1, 0x0A, 7, 0x8B, 5, 8, 76]), Some(Some((76, false, false))));
        assert_eq!(parse(&[5, 1, 1, 0x0A, 7, 0x8B, 0, 0, 0]), None);
    }
}
