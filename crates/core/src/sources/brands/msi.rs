//! MSI's mice, and its Strike Pro keyboard (the others: `sonix`).
use super::*;

pub(super) const FAMS: &[Fam] = &[
    // Versa 300 Elite, Clutch GM31 (receiver, cable).
    fam(0x0DB0, &[0x9E22, 0x0D3C, 0x0D3B], |c| vendor(c, 65), Mouse, |io, _| {
        io.ask(&[0, 0x0F, 0x20], 800, |r| (r[..2] == [0x0F, 0x20]).then(|| if r[14] == 0 { OFF } else { pct(r[14] & 0x7F, r[14] & 0x80 != 0) }))?
    }),
    // Versa Pro, Strike Pro.
    fam(0x0DB0, &[0x1FC6], pro_c, Mouse, pro),
    fam(0x0DB0, &[0x1620], pro_c, Keyboard, pro),
];

fn pro_c(c: &Coll) -> bool {
    lay(c, 0xFF, 1, 65, 65)
}

fn pro(io: &Io, _: &Dev) -> Got {
    io.ask(&[0, 0x0D, 0xB0, 1, 0, 0, 0, 5], 1000, pro_bat)?
}

/// Message 5: the level, then 1 on power or 2 on battery.
fn pro_bat(r: &[u8]) -> Option<Got> {
    (r[6] == 5 && r[8] > 0 && matches!(r[9], 1 | 2)).then(|| pct(r[8], r[9] == 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers() {
        assert_eq!(pro_bat(&[0x0D, 0xB0, 1, 0, 0, 0, 5, 0, 80, 1]), Some(pct(80, true)));
        assert_eq!(pro_bat(&[0x0D, 0xB0, 1, 0, 0, 0, 5, 0, 0, 0]), None);
    }
}
