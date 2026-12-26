//! Rongyuan's receivers: Attack Shark R3, Ajazz AJ159, Akko, MonsGeek, Havit…
use super::*;

/// Rongyuan's receivers (Attack Shark R3, Ajazz AJ159, Akko, MonsGeek, Havit…), vendor and product.
pub(super) const RONGYUAN: &[u32] = &[
    0x046A012F, 0x0DB0197E, 0x0DB08E9A, 0x145F0376, 0x145F038D, 0x14A5C045, 0x25AA2008, 0x25AA4008, 0x25AA4018, 0x31514011, 0x31514014, 0x31514017, 0x31514021, 0x31514027, 0x3151402D, 0x31514038, 0x31515006,
    0x31515007, 0x31515008, 0x31515020, 0x31515026, 0x3151502B, 0x31515031, 0x31515037, 0x31515038, 0x3151503D, 0x3151503F, 0x31515040, 0x31515042, 0x31515045, 0x3151504B, 0x3151504E, 0x31515050, 0x31515052,
    0x31515055, 0x3151505A, 0x342DE3E0, 0x342DE3E1, 0x342DE3E2, 0x342DE3E6, 0x342DE3E7, 0x342DE3E8, 0x342DE3F5, 0x342DE3F6, 0x342DE3F7, 0x342DE3FB, 0x342DE3FC, 0x342DE3FD, 0x347AA302, 0x347AA305, 0x374AA205,
    0x374AA217, 0x374AA220, 0x374AA223, 0x374AA226, 0x374AA229, 0x374AA234, 0x374AA237, 0x374AA251, 0x374AA263, 0x374AA268, 0x374AA272, 0x374AA311, 0x374AA314, 0x374AA319, 0x374AA322, 0x374AA329, 0x374AA340,
    0x374AA355, 0x379A1804, 0x379A1806, 0x379A1807, 0x38A90002, 0x38EE0000, 0x38EE0002, 0x38EE0004, 0x38EE0039, 0x391D1A04, 0x391D1A08, 0x391D1A0E, 0x391D1A13, 0x391D1A25, 0x391D1A2B, 0x391D1A34, 0x391D2017,
    0x391D2A05, 0x39AB7000, 0x39AB7003, 0x39AB7006, 0x39AB7007, 0x39AB7008, 0x39AB7009,
];

/// One status (0xF7) for its keyboard and its mouse: their levels, then whether each is off.
pub(super) fn rongyuan(d: &Dev) -> Option<Vec<Hit>> {
    d.colls.iter().filter(|c| c.is(0xFFFF, 2) && c.feat_len >= 7).find_map(|c| {
        let io = Io::open(c)?;
        for i in 0..3 {
            ms(if i == 0 { 0 } else { 100 });
            io.set(&[0, 0xF7])?;
            ms(20);
            let r = io.get(0)?;
            if r[2..7].iter().any(|&b| b != 0) {
                return Some(rongyuan_hits(&r));
            }
        }
        None
    })
}

fn rongyuan_hits(r: &[u8]) -> Vec<Hit> {
    [(0, Keyboard, r[2], r[4]), (1, Mouse, r[3], r[5])]
        .into_iter()
        .filter(|s| s.3 == 0 && (1..=100).contains(&s.2))
        .map(|(slot, kind, p, _)| Hit { slot, name: None, kind: Some(kind), bat: Some((p, false, false)) })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The keyboard is off, the mouse at 42 %.
    #[test]
    fn levels() {
        let h = rongyuan_hits(&[0, 0, 90, 42, 1, 0, 0]);
        assert_eq!((h.len(), h[0].slot, h[0].bat), (1, 1, Some((42, false, false))));
    }
}
