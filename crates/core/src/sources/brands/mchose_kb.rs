//! MCHOSE's keyboards with a receiver of their own (the others' are BY's, `by`).
use super::*;

pub(super) const FAMS: &[Fam] = &[
    // G75 V2, G87 V2, K99 V3, Mix 87-III: the same collection twice. A query wakes the keyboard.
    Fam { vid: 0x3837, pids: &[0x3033, 0x300D], coll: |c| lay(c, 1, 0, 65, 65) || lay(c, 0xFF31, 0x74, 65, 65), kind: Keyboard, every: 600, ask: glw },
    // K87 V3, G98 V3, G87 V3.
    Fam { vid: 0x3837, pids: &[0x1015], coll: |c| lay(c, 0xFF80, 1, 64, 64), kind: Keyboard, every: 300, ask: v3 },
];

/// Command 5, 56 bytes of its settings from 0.
fn glw(io: &Io, _: &Dev) -> Got {
    (0..2).find_map(|_| io.ask(&[0, 0x55, 5, 0, 56, 56], 500, glw_parse))
}

/// The sum of all from the length on at 3, the settings from 8: the battery is their byte 32, bit 7
/// charging.
fn glw_parse(r: &[u8]) -> Got {
    let n = usize::from(r[4]);
    let ok = r[..2] == [0xAA, 5] && r[5..7] == [0, 0] && (33..=56).contains(&n) && r[3] == sum(&r[4..8 + n]);
    if ok { pct(r[40] & 0x7F, r[40] & 0x80 != 0) } else { None }
}

/// Report 0x4D: 1, the flags, the payload's length, the command (low byte first), 0, 0, the xor of all
/// from the flags on. The G87 V3 is asked its battery (0x0904), the others their device info (0x0900).
fn v3(io: &Io, d: &Dev) -> Got {
    let q: [u8; 9] = if d.name.contains("G87 V3") { [0x4D, 1, 3, 0, 4, 9, 0, 0, 0x0E] } else { [0x4D, 1, 1, 0, 0, 9, 0, 0, 8] };
    (0..2).find_map(|_| io.ask(&q, 500, v3_parse))
}

fn v3_parse(r: &[u8]) -> Got {
    let n = usize::from(r[3]);
    match (r[..2] == [0x4D, 1], r[4], r[5], n) {
        // The state (1 charging, 2 full), the level.
        (true, 4, 9, 2) if r[8] <= 2 => pct(r[9], r[8] == 1),
        // No keyboard behind it.
        (true, 0, 9, 1) if r[8] == 0xFF => OFF,
        // Its maker and model (2023, 2025), the link at 18, the charger at 19, the level at 20.
        (true, 0, 9, 20..=55) if r[8..10] == [0x37, 0x38] && r[8 + n] == xor(&r[2..8 + n]) => if r[18] == 0 { OFF } else { pct(r[20], r[19] == 1) },
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers() {
        // 85 %, as read from a G75 V2, in the layout of MCHOSE's M HUB.
        let mut r = [0u8; 64];
        r[..5].copy_from_slice(&[0xAA, 5, 0, 0, 56]);
        r[40] = 85;
        r[3] = sum(&r[4..64]);
        assert_eq!(glw_parse(&r), Some(Some((85, false, false))));
        r[3] ^= 1;
        assert_eq!(glw_parse(&r), None);

        let mut r = [0u8; 64];
        r[..10].copy_from_slice(&[0x4D, 1, 3, 2, 4, 9, 0, 0, 1, 57]);
        assert_eq!(v3_parse(&r), Some(Some((57, true, false))));

        // A G98 V3 at 68 %.
        let mut r = [0u8; 64];
        r[..12].copy_from_slice(&[0x4D, 1, 1, 20, 0, 9, 0, 0, 0x37, 0x38, 0x25, 0x20]);
        r[18..21].copy_from_slice(&[2, 0, 68]);
        r[28] = xor(&r[2..28]);
        assert_eq!(v3_parse(&r), Some(Some((68, false, false))));
        r[..9].copy_from_slice(&[0x4D, 1, 1, 1, 0, 9, 0, 0, 0xFF]);
        assert_eq!(v3_parse(&r), OFF);
    }
}
