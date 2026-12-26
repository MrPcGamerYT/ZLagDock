//! SONiX's 2.4 GHz keyboard dongles (Ajazz, AULA, Epomaker, EWEADN, GANSS…).
use super::*;

pub(super) const FAMS: &[Fam] = &[
    fam(0x05AC, &[0x024F], |c| c.iface() == 3 && sonix_c(c), Keyboard, both),
    // Never their interface 4: the same page, for animations.
    fam(0x0C45, &[0xFEFE, 0xFDFD], |c| c.iface() == 3 && sonix_c(c), Keyboard, both),
    fam(0x0C45, &[0xFEFA, 0xFEFC, 0xFEFD, 0x8012], |c| c.iface() == 3 && c.is(0xFF60, 0x61) && info_len(c), Keyboard, info),
    // WEIKAV's NUT75 has it with 65-byte reports, on another interface.
    fam(0x0C45, &[0xFEF9], |c| c.iface() == 3 && sonix_c(c) || c.iface() != 4 && lay(c, 0xFF60, 0x61, 65, 65), Keyboard, info),
    // AULA F87 Pro V2C, MINI 68 HE MAX, NOVA 98.
    fam(0x0C45, &[0xFEFC], |c| c.page == 0xFF80 && matches!(c.usage, 1 | 0x71) && info_len(c), Keyboard, info),
    // AULA's receivers, then cables: AULA's, Epomaker's, Ajazz's, EWEADN's, LANGTU's.
    fam(0x0C45, &[0xFEFC, 0xFEFE], ff68_c, Keyboard, info),
    fam(
        0x0C45,
        &[
            0x8006, 0x8007, 0x8008, 0x8009, 0x800A, 0x800B, 0x8010, 0x8011, 0x8016, 0x8019, 0x8032, 0x8039, 0x8047, 0x8076, 0x8077, 0x8078, 0x8079, 0x8080, 0x8081, 0x8083, 0x8088, 0x8089, 0x808A, 0x8092,
            0x8094, 0x8095, 0x80A1, 0x80A2, 0x80A7, 0x80A8, 0x80AA, 0x80AB, 0x80B2, 0x80B5, 0x80B7, 0x80BB, 0x80C1, 0x80D3, 0x80E1, 0x8100, 0x8501, 0x880C,
        ],
        ff68_c,
        Keyboard,
        info,
    ),
    fam(0x05AC, &[0x0250], ff68_c, Keyboard, info),
    // AULA's own id: F75 V2, F87 Pro V2, F108 Pro V2, the HE and NOVA ones.
    fam(0x38A6, &[], ff68_c, Keyboard, info),
    fam(0x342D, &[0xE479, 0xE489, 0xE485, 0xE4BC, 0xE4C2, 0xE407, 0xE51A, 0xE487, 0xE537, 0xE49F, 0xE4C5, 0xE471, 0xEA80], sonix_c, Keyboard, sonix),
    fam(0x36B0, &[0x30BD, 0x3122, 0x3035, 0x3005, 0x2003], sonix_c, Keyboard, sonix),
    fam(0x362D, &[0xD028, 0xD030, 0xD101], sonix_c, Keyboard, sonix),
    fam(0x373B, &[0x111F, 0x1053, 0x1151, 0x1193, 0x11FF], sonix_c, Keyboard, sonix),
    fam(0x19F5, &[0x3245, 0x32F5], sonix_c, Keyboard, sonix),
    fam(0x0DB0, &[0x0CA0, 0x8A8F], sonix_c, Keyboard, sonix),
    // Lofree Flow2, W-SOFLE, CM81 Zeno and Vortex NS75, Meletrix Zoom75 and Zoom64 (or AULA's Neos75).
    fam(0x388D, &[0x0003], sonix_c, Keyboard, sonix),
    fam(0x55D4, &[0x0664], sonix_c, Keyboard, sonix),
    fam(0xFFFE, &[0x003D, 0x0047], sonix_c, Keyboard, sonix),
    fam(0x6D66, &[0x8888, 0x8572], sonix_c, Keyboard, |io, d| if d.name.contains("Neos75") { neos75(io) } else { sonix(io, d) }),
];

fn sonix_c(c: &Coll) -> bool {
    lay(c, 0xFF60, 0x61, 33, 33)
}

/// The device info's reports: 32 bytes on a receiver, 64 on most cables.
fn info_len(c: &Coll) -> bool {
    matches!((c.in_len, c.out_len), (33, 33) | (65, 65))
}

fn ff68_c(c: &Coll) -> bool {
    c.is(0xFF68, 0x61) && info_len(c)
}

/// The level alone. The first query after a rest is lost while the link wakes. 0: asleep or off.
fn sonix(io: &Io, _: &Dev) -> Got {
    let mut q = [0u8; 33];
    (q[1], q[2], q[32]) = (0x20, 1, 0x21);
    (0..2).find_map(|_| io.ask(&q, 500, level))
}

fn level(r: &[u8]) -> Got {
    match (r[..3] == [0x20, 1, 0], r[3]) {
        (true, 0) => OFF,
        (true, p) => pct(p, false),
        _ => None,
    }
}

/// The level, or the device info where the keyboard gives none (GANSS GS3104T, EWEADN X87, AK820 Pro).
fn both(io: &Io, d: &Dev) -> Got {
    let got = sonix(io, d);
    if matches!(got, Some(Some(_))) { got } else { info(io, d).or(got) }
}

/// The device info (0xAA 0x10, its length, address 0, whether it's the last packet), of which the
/// first packet has the battery. Some answer only a last packet.
fn info(io: &Io, d: &Dev) -> Got {
    let mut q = [0u8; 65];
    let len = match io.out_len() {
        0..=33 => 0x18,
        _ if d.name.contains("NUT75") => 0x30,
        _ => 0x38,
    };
    q[1..4].copy_from_slice(&[0xAA, 0x10, len]);
    (u8::from(len != 0x18)..2).find_map(|last| {
        q[7] = last;
        io.ask(&q, 600, info_parse)
    })
}

/// The link (0 the cable, 2 the receiver) at 24, the level at 25, at 26 the charger: 1 full, 2 charging.
fn info_parse(r: &[u8]) -> Got {
    if r[..2] == [0x55, 0x10] && r[3..5] == [0, 0] && r[24] <= 3 && r[25] > 0 { pct(r[25], matches!(r[26], 1 | 2)) } else { None }
}

/// AULA's Neos75: 0x51 0x16 and a CRC-16 of the packet.
fn neos75(io: &Io) -> Got {
    io.ask(&[0, 0x51, 0x16, 0, 0, 0, 0, 0xB5, 0x38], 800, |r| if r[..3] == [0x51, 0x16, 0] && r[5] > 0 && r[8] > 0 { pct(r[8], matches!(r[9], 1 | 2)) } else { None })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers() {
        assert_eq!(level(&[0x20, 1, 0, 97]), Some(Some((97, false, false))));
        assert_eq!(level(&[0x20, 1, 0, 0]), OFF);
        assert_eq!(level(&[0x55, 1, 0, 97]), None);
        // As a GANSS GS3104T-Pro answers it, at 77 %.
        let mut r = [0u8; 64];
        r[..3].copy_from_slice(&[0x55, 0x10, 0x18]);
        r[24..27].copy_from_slice(&[2, 77, 0]);
        assert_eq!(info_parse(&r), Some(Some((77, false, false))));
        r[26] = 2;
        assert_eq!(info_parse(&r), Some(Some((77, true, false))));
        r[25] = 0; // not read yet
        assert_eq!(info_parse(&r), None);
    }
}
