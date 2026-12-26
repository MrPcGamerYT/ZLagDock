//! Cooler Master's MM712 and MM731.
use super::*;

pub(super) const FAMS: &[Fam] = &[
    // Their receiver, their cables.
    fam(0x2516, &[0x01B7, 0x0169, 0x0167], |c| c.page == 0xFF0A && c.iface() == 3 && c.out_len >= 4 && c.in_len >= 13, Mouse, |io, _| {
        (0..2).find_map(|_| io.ask(&[0, 0x46, 0x81, 0], 500, answer))?
    }),
];

fn answer(r: &[u8]) -> Option<Got> {
    (r[..2] == [0x47, 0x81]).then(|| if r[10] == 0 { OFF } else { pct(r[10], r[11] != 0) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers() {
        assert_eq!(answer(&[0x47, 0x81, 0x50, 0, 0, 0, 0, 0, 0, 0, 64, 0, 1]), Some(pct(64, false)));
        assert_eq!(answer(&[0x46, 0x81, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]), None);
    }
}
