//! DAREU's keyboards, on its own firmware ("Togran"; its A980 Pro mouse, asked alike: `dareu`).
use super::*;

pub(super) const FAMS: &[Fam] = &[
    // The receivers of the A98, A87 Pro…, the EK75, the A75 Pro, the FLEX 87.
    fam(0x260D, &[0x0037, 0x0042, 0x0112, 0x0211], dareu_c, Keyboard, receiver),
    fam(0x260D, &[0x0030, 0x0043, 0x0045, 0x0046, 0x0051, 0x0056, 0x0060, 0x0070, 0x0101, 0x0136, 0x0161, 0x0178, 0x0206, 0x0210], dareu_c, Keyboard, cable),
];

fn dareu_c(c: &Coll) -> bool {
    c.is(0x0C, 1) && c.feat_len == 65
}

/// The feature report of each firmware (Windows refuses the one the device hasn't), and the lengths
/// its driver writes in the links' request and in the battery's.
const REPORTS: [(u8, u8, u8); 2] = [(0, 7, 3), (0x0A, 6, 4)];

fn cable(io: &Io, _: &Dev) -> Got {
    REPORTS.iter().find_map(|&(id, _, n)| level(&query(io, id, 0, [n, 7, 0x80])?))
}

/// What is linked first (from 8, three bytes each: 1, its product), then that one's battery.
fn receiver(io: &Io, d: &Dev) -> Got {
    REPORTS.iter().find_map(|&(id, links, n)| {
        let r = query(io, id, 0, [links, 0, 0xA0])?;
        let Some(slot) = (0..r[7].min(5)).find(|&i| r[8 + 3 * usize::from(i)] != 0) else { return OFF };
        let n = if d.pid == 0x0112 { 4 } else { n };
        level(&query(io, id, (slot + 1) << 4, [n, 7, 0x80])?)
    })
}

/// Asks `to` (0: the device itself, or its slot in the high half) a length, class and command, until
/// the low half of the answer's byte 1 is 2: done.
fn query(io: &Io, id: u8, to: u8, q: [u8; 3]) -> Option<Vec<u8>> {
    io.set(&[id, to, q[0], q[1], q[2]])?;
    (0..12).find_map(|_| {
        ms(40);
        io.get(id).filter(|r| r[..2] == [id, to | 2] && r[3..5] == q[1..])
    })
}

/// The charger at 7, the level at 8, its maximum at 9 (0: 100).
fn level(r: &[u8]) -> Got {
    let max = if r[9] == 0 { 100 } else { r[9] };
    if r[8] == 0 || r[8] > max { None } else { pct((u16::from(r[8]) * 100 / u16::from(max)) as u8, matches!(r[7], 1 | 2)) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels() {
        assert_eq!(level(&[0, 0x12, 3, 7, 0x80, 0, 0, 0, 85, 100]), Some(Some((85, false, false))));
        assert_eq!(level(&[0x0A, 2, 4, 7, 0x80, 0, 0, 1, 3, 4]), Some(Some((75, true, false))));
        assert_eq!(level(&[0x0A, 2, 4, 7, 0x80, 0, 0, 0, 60, 0]), Some(Some((60, false, false))));
        assert_eq!(level(&[0x0A, 2, 4, 7, 0x80, 0, 0, 0, 0, 0]), None);
    }
}
