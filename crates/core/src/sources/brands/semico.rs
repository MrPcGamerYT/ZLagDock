//! Keyboards and mice on Semico's (Shinetek's) chip: Ajazz AK820 Max and AK108 V2, Attack Shark X98,
//! LANGTU, Machenike.
use super::*;

pub(super) const FAMS: &[Fam] = &[
    // Their receiver (8FFF, the mice's too), their cables.
    fam(0x1A2C, &[0x8FFF, 0xA034, 0xA036, 0xA047, 0xA071, 0xA128, 0xA143, 0xA206, 0xA207, 0xA208], semico_c, Keyboard, |io, _| io.ask(&[0, 0xAA, 0x55, 0xCC, 0x33, 0x0E], 800, |r| if r[4] == 0x0E { status(r) } else { None })),
    // Machenike's M7 Pro and M721 on their cable.
    fam(0x1A2C, &[0x9015, 0x9016, 0x9018], semico_c, Mouse, |io, _| io.ask(&[0, 8, 0xFD], 800, status)),
];

fn semico_c(c: &Coll) -> bool {
    lay(c, 0xFF02, 2, 65, 65)
}

/// The level at 5, the link at 6 (0 none, 1 the receiver, 3 the cable), 1 at 7 while charging.
fn status(r: &[u8]) -> Got {
    match (r[..4] == [0xAA, 0x55, 0xCC, 0x33], r[6]) {
        (true, 0) => OFF,
        (true, 1..=3) if r[5] > 0 => pct(r[5], r[7] == 1),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Captured from an AK820 Max Plus: on its receiver, on its cable.
    #[test]
    fn answers() {
        assert_eq!(status(&[0xAA, 0x55, 0xCC, 0x33, 0x0E, 0x42, 1, 0]), Some(Some((66, false, false))));
        assert_eq!(status(&[0xAA, 0x55, 0xCC, 0x33, 0x0E, 0x64, 3, 0]), Some(Some((100, false, false))));
        assert_eq!(status(&[0xAA, 0x55, 0xCC, 0x33, 0x0E, 0x42, 1, 1]), Some(Some((66, true, false))));
        assert_eq!(status(&[0xAA, 0x55, 0xCC, 0x33, 0x0E, 0, 0, 0]), OFF);
    }
}
