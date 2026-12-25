//! Yongjiaxin's mice: MCHOSE G3 V2 and G7, Ajazz AJ139 V3 and T520 Max, K-Snake.
use super::*;

pub(super) const FAMS: &[Fam] = &[
    // Receiver, cable.
    fam(0x3837, &[0x4245, 0x418C], |c| lay(c, 0xFF01, 0x10, 65, 65), Mouse, yjx),
    fam(0xA8A5, &[0x2255, 0x2266], |c| lay(c, 0xFF01, 0x10, 65, 65), Mouse, yjx),
    fam(0xA8A4, &[0x2255, 0x2266], |c| lay(c, 0xFF01, 0x10, 65, 65), Mouse, yjx),
];

/// Two forms of the same request.
fn yjx(io: &Io, d: &Dev) -> Got {
    let qs: [&[u8]; 2] = [&[0, 0x55, 0x30, 0xA5, 0x0B, 0x2E, 1, 1, 1], &[0, 0x55, 0x30, 0xA5, 0x2E, 0x2E]];
    qs.iter().find_map(|q| io.ask(q, 700, |r| level(r, d.pid)))
}

fn level(r: &[u8], pid: u16) -> Got {
    match (r[0], r[1], r[8], r[9]) {
        // The receiver without its mouse; the T520 Max says 100 as soon as it charges.
        (0xAA, 0x30, 0, 0) => OFF,
        (0xAA, 0x30, 100, 1..=0xFF) if pid == 0x2266 => OFF,
        (0xAA, 0x30, p, c) => pct(p, c != 0),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An MCHOSE G7, on battery and charging.
    #[test]
    fn answers() {
        assert_eq!(level(&[0xAA, 0x30, 0xA5, 0x0B, 0x0A, 1, 1, 1, 0x2E, 0], 0x2255), pct(46, false));
        assert_eq!(level(&[0xAA, 0x30, 0xA5, 0x3C, 0x0A, 1, 1, 1, 0x2E, 1], 0x2255), pct(46, true));
        assert_eq!(level(&[0xAA, 0x30, 0xA5, 0x3C, 0x0A, 1, 1, 1, 100, 1], 0x2266), OFF);
        assert_eq!(level(&[0xAA, 0x30, 0xA5, 0x3C, 0x0A, 1, 1, 1, 0, 0], 0x2255), OFF);
        assert_eq!(level(&[0xAA, 0x52, 1, 0, 0, 0, 0, 0, 0x18, 0], 0x2266), None);
    }
}
