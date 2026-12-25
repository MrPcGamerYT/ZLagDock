//! Ajazz's mice: AJ179 and AJ159P (their receiver is also Meetion's, Red Square's and Inphic's), and
//! those of its AHUB (AJ200, AJ139 V4, AJ139P, AJ159 V2 and V3, T520; BOW MB163P).
use super::*;

pub(super) const FAMS: &[Fam] = &[
    // Telink's own vendor id: Ajazz's cables on it only.
    fam(0x249A, &[0x5C2F], aj179_c, Mouse, aj179),
    fam(0x248A, &[0x5C2E, 0x5D2E, 0x5E2E], aj179_c, Mouse, aj179),
    // AHUB, the receivers, then the cables. Its keyboards are on this vendor id too.
    fam(
        0x363C,
        &[
            0xED00, 0xED02, 0xED05, 0xED08, 0xED0A, 0xED0C, 0xED0F, 0xED11, 0xED13, 0xED16, 0xED18, 0xED1C, 0xED1E, 0xED22, 0xED26, 0xED28, 0xED2A, 0xED2C, 0xED51, 0xED53, 0xED55, 0xED57, 0xED59, 0xED5B, 0xED5D,
            0xED5F, 0xEF02, 0xFC08, 0xFC0A, 0xFC0C, 0xFC1C, 0xFC1E, 0xFC26,
        ],
        ahub_c,
        Mouse,
        |io, _| ahub(io, true),
    ),
    fam(
        0x363C,
        &[
            0xED01, 0xED03, 0xED06, 0xED07, 0xED09, 0xED0B, 0xED0E, 0xED10, 0xED12, 0xED15, 0xED17, 0xED1B, 0xED1D, 0xED21, 0xED25, 0xED27, 0xED29, 0xED2B, 0xED50, 0xED52, 0xED54, 0xED56, 0xED58, 0xED5A, 0xED5C,
            0xED5E, 0xEF01,
        ],
        ahub_c,
        Mouse,
        |io, _| ahub(io, false),
    ),
];

fn aj179_c(c: &Coll) -> bool {
    c.iface() == 2 && (lay(c, 1, 0, 33, 33) || lay(c, 0xFF01, 0x10, 33, 33))
}

fn aj179(io: &Io, d: &Dev) -> Got {
    (0..3).find_map(|_| io.ask(&[0, 0x10], 500, |r| aj179_level(r, d.vid == 0x249A)))
}

/// `receiver`: it answers with the last level of a mouse that is away, and says so in [14].
fn aj179_level(r: &[u8], receiver: bool) -> Got {
    match (r[0], r[1]) {
        (0x10, 2) => OFF,
        // [3], the length: 0 in the request.
        (0x10, 0) if r[3] != 0 && sum(&r[4..31]) == r[31] => {
            if receiver && r[14] == 0 { OFF } else { pct(r[13], r[12] != 0) }
        }
        _ => None,
    }
}

fn ahub_c(c: &Coll) -> bool {
    c.is(0xFFA0, 2) && c.in_len >= 64 && c.out_len >= 64
}

fn ahub(io: &Io, receiver: bool) -> Got {
    io.ask(&[0x0B, 0x13], 700, |r| ahub_level(r, receiver))
}

/// [17] says it charges, on its receiver's magnetic dock too; [20] that the receiver reaches it.
fn ahub_level(r: &[u8], receiver: bool) -> Got {
    if r[..2] != [0x0A, 0x13] || r[3] != 0 {
        return None;
    }
    if r[18] == 0 || receiver && r[20] != 1 { OFF } else { pct(r[18], r[17] == 1) }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An AJ179 V2 MAX's receiver.
    #[test]
    fn aj179_answers() {
        let mut r = [0u8; 64];
        r[..15].copy_from_slice(&[0x10, 0, 1, 0x0B, 0x4D, 0x32, 0x32, 0x30, 0x84, 1, 0x11, 1, 0, 0x4E, 1]);
        assert_eq!(aj179_level(&r, true), None);
        r[31] = sum(&r[4..31]);
        assert_eq!(aj179_level(&r, true), pct(78, false));
        (r[14], r[31]) = (0, r[31] - 1);
        assert_eq!((aj179_level(&r, true), aj179_level(&r, false)), (OFF, pct(78, false)));
    }

    /// An AJ200P's receiver, the mouse off its dock and on it; an AJ200's cable.
    #[test]
    fn ahub_answers() {
        let off_dock = [0x0A, 0x13, 0x37, 0, 0, 0xFE, 0xF6, 0x98, 0xCD, 0xE3, 0x85, 0x2B, 1, 0x2B, 1, 2, 1, 0, 0x48, 0, 1];
        assert_eq!(ahub_level(&off_dock, true), pct(72, false));
        let on_dock = [0x0A, 0x13, 0x37, 0, 0, 0xFE, 0xF6, 0x98, 0xCD, 0xE3, 0x85, 0x2B, 1, 0x2B, 1, 2, 1, 1, 0x60, 0, 1];
        assert_eq!(ahub_level(&on_dock, true), pct(96, true));
        let cable = [0x0A, 0x13, 0x37, 0, 3, 0xFE, 0xF1, 0xF0, 0x0F, 0x8A, 0xBB, 0x22, 1, 0x22, 1, 2, 1, 1, 0x64, 0, 0];
        assert_eq!((ahub_level(&cable, false), ahub_level(&cable, true)), (pct(100, true), OFF));
    }
}
