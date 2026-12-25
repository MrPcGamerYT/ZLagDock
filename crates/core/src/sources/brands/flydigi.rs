//! Flydigi's Vader 5 Pro, Apex 5 and Apex 6.
use super::*;

pub(super) const FAMS: &[Fam] = &[fam(0x37D7, &[0x2401, 0x2501, 0x2502], |c| c.is(0xFFA0, 1) && c.out_len >= 32, Gamepad, |io, d| {
    // The information request; the Apex 5's reports are numbered.
    io.ask(&[if d.pid == 0x2501 { 3 } else { 0 }, 0x5A, 0xA5, 1, 2, 0], 800, |r| info(r, d.pid == 0x2502))?
})];

/// Byte 5: the model, 0 without a controller. Byte 11: its high half, 0 on battery, 1 charging, 2
/// full; the low one the level, 0 to 5, an Apex 6's 0 to 10. Charging, the first two always say 1
/// there whatever their level: none is told. The answer may start with its report's number.
fn info(r: &[u8], apex6: bool) -> Option<Got> {
    let r = if r[0] == 0x5A { r } else { &r[1..] };
    (r[..3] == [0x5A, 0xA5, 1]).then(|| match (r[11] >> 4, r[11] & 0x0F) {
        _ if r[5] == 0 => OFF,
        (s @ (0 | 1), l @ 0..=10) if apex6 => pct(l * 10, s == 1),
        (0, l @ 0..=5) if !apex6 => Some(Some((l * 20, false, true))),
        (2, _) => pct(100, false),
        _ => OFF,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An Apex 5 at two of five, then on its charger.
    #[test]
    fn levels() {
        let mut r = [0u8; 64];
        r[..16].copy_from_slice(&[3, 0x5A, 0xA5, 1, 1, 0, 0x80, 2, 0, 0, 0, 0, 2, 0x45, 1, 0]);
        assert_eq!(info(&r, false), Some(Some(Some((40, false, true)))));
        r[12] = 0x11;
        assert_eq!(info(&r, false), Some(OFF));
        assert_eq!(info(&[0; 64], false), None);
    }
}
