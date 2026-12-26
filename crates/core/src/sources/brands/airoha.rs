//! Airoha's headset chip, on many brands' dongles (Audeze, Skullcandy, Endorfy, Edifier, AKG…).
use super::*;

pub(super) const FAMS: &[Fam] = &[
    fam(0x3329, &[], |c| c.is(0xFF13, 1) && c.out_len == 62, Audio, airoha),
    // AKG N9 Hybrid.
    fam(0x0ECB, &[0x20D9], |c| lay(c, 0xFF13, 1, 62, 62), Audio, airoha),
    fam(ANY, &[], |c| lay(c, 0xFF13, 1, 62, 62), Audio, airoha),
];

/// RACE "get battery" (0x0CD6) of the headset behind the dongle; the answer waits in input report
/// 7, in pieces. Another program can take it first, so it's asked up to three times.
fn airoha(io: &Io, d: &Dev) -> Got {
    // Audeze Maxwell: on its own cable it's charging. Its dongle calls itself "… Dongle" while no
    // headset is linked, and would repeat an old level.
    let cable = d.vid == 0x3329 && matches!(d.pid, 0x4B1A | 0x4B1E);
    if d.vid == 0x3329 && !cable && d.name.trim_end().to_lowercase().ends_with("dongle") {
        return OFF;
    }
    // What was waiting isn't the answer.
    let mut last = vec![];
    for _ in 0..32 {
        let Some(r) = io.input(7) else { break };
        let empty = r[1] == 0;
        last = r;
        if empty {
            break;
        }
        ms(5);
    }
    for _ in 0..3 {
        io.write(&[6, 7, 0x80, 5, 0x5A, 3, 0, 0xD6, 0x0C, 0])?;
        let mut got = vec![];
        for _ in 0..12 {
            ms(60);
            let Some(r) = io.input(7) else { continue };
            // The same piece can be handed over twice.
            if r != last {
                got.extend_from_slice(piece(&r));
            }
            last = r;
            if let (true, Some(p)) = race(&got) {
                return pct(p, cable);
            }
        }
        if let (_, Some(p)) = race(&got) {
            return pct(p, cable);
        }
    }
    None
}

/// What input report 7 really brings: its byte 1 says how many bytes from the third on; the rest
/// are left over from older ones.
pub(super) fn piece(r: &[u8]) -> &[u8] {
    &r[3..r.len().min(3 + usize::from(r[1]))]
}

/// The RACE messages in `b` (05, type, length, command…): whether the query was acknowledged
/// (05 5B 03 00 D6 0C), and the last level since (05 5D 05 00 D6 0C, status 0, role, %). Just
/// turned on it says 0, then the real one.
fn race(mut b: &[u8]) -> (bool, Option<u8>) {
    let (mut acked, mut level) = (false, None);
    while b.len() >= 4 {
        // The start of its first message can be missing.
        if b[0] != 5 || !matches!(b[1], 0x5A..=0x5D) {
            b = &b[1..];
            continue;
        }
        let end = 4 + usize::from(u16::from_le_bytes([b[2], b[3]]));
        let Some(m) = b.get(4..end) else { break };
        match (b[1], m) {
            (0x5B, [0xD6, 0x0C, ..]) => (acked, level) = (true, None),
            (0x5D, [0xD6, 0x0C, 0, _, p @ 1..=100, ..]) => level = Some(*p),
            _ => {}
        }
        b = &b[end..];
    }
    (acked, level)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers() {
        // A Maxwell's dongle: the acknowledgement split over two reports, then 97 %.
        let (a, b) = ([7, 5, 0x80, 5, 0x5B, 3, 0, 0xD6], [7, 0x0B, 0x80, 0x0C, 0, 5, 0x5D, 5, 0, 0xD6, 0x0C, 0, 0, 97]);
        assert_eq!(race(&[piece(&a), piece(&b)].concat()), (true, Some(97)));
        assert_eq!(race(piece(&a)), (false, None));
        // Only the acknowledgement is new: the level after it is an old one.
        let old = [7, 7, 0x80, 5, 0x5B, 3, 0, 0xD6, 0x0C, 0, 5, 0x5D, 5, 0, 0xD6, 0x0C, 0, 0, 77];
        assert_eq!(race(piece(&old)), (true, None));
        assert_eq!(race(&old[3..]), (true, Some(77)));
        // An AKG N9 Hybrid at 50 %.
        assert_eq!(race(&[5, 0x5D, 5, 0, 0xD6, 0x0C, 0, 0, 0x32]), (false, Some(50)));
    }
}
