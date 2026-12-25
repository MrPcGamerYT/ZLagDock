//! Areson's receivers: Redragon M913, Fantech, Dareu, Endgame Gear XM2we and OP1we.
use super::*;

pub(super) const FAMS: &[Fam] = &[
    fam(0x25A7, &[0xFA07, 0xFA08, 0xFA09, 0xFA0A, 0xFA34, 0xFA48, 0xFA49, 0xFA4A, 0xFA55, 0xFA7B, 0xFA7C], areson_c, Mouse, areson),
    fam(0x260D, &[0x1074, 0x1090, 0x1125], areson_c, Mouse, areson),
    fam(0x14A5, &[0xC009], areson_c, Mouse, areson),
    // Endgame Gear's receiver, XM2we, OP1we.
    fam(0x3367, &[0x1960, 0x1961, 0x1962], areson_c, Mouse, areson),
];

fn areson_c(c: &Coll) -> bool {
    c.is(0xFF02, 2) && c.feat_len == 17
}

fn answer(r: &[u8]) -> Option<[u8; 2]> {
    (r[..3] == [9, 4, 0]).then(|| [r[6], r[7]])
}

/// Compx's frame as a feature report, its answer on the sibling collection FF01/0.
fn areson(io: &Io, d: &Dev) -> Got {
    let ears = Io::open(d.colls.iter().find(|c| c.is(0xFF01, 0) && c.in_len >= 17)?)?;
    let tenths = d.vid == 0x25A7 && !matches!(d.pid, 0xFA7B | 0xFA7C);
    for _ in 0..2 {
        io.set(&compx::compx_frame(4))?;
        if let Some([p, c]) = ears.hear(900, answer) {
            return match tenths {
                true if p > 10 => None,
                true => pct(p * 10, c != 0),
                false => pct(p, c != 0),
            };
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers() {
        assert_eq!(answer(&[9, 4, 0, 0, 0, 2, 7, 1]), Some([7, 1]));
        assert_eq!(answer(&[9, 4, 1, 0, 0, 2, 7, 1]), None);
    }
}
