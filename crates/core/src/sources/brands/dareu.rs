//! DAREU's A980 Pro. Its other mice are Compx's and Areson's.
use super::*;

pub(super) const FAMS: &[Fam] = &[
    fam(0x260D, &[0x1131], togran_c, Mouse, |io, _| {
        // What is paired with the receiver, three bytes each: present, and its product.
        let r = ask(io, 0, [6, 0, 0xA0])?;
        (1..=r[7].min(8)).filter(|&s| r[5 + 3 * usize::from(s)] != 0).find_map(|s| level(&ask(io, s, [4, 7, 0x80])?)).or(OFF)
    }),
    fam(0x260D, &[0x1148], togran_c, Mouse, |io, _| level(&ask(io, 0, [4, 7, 0x80])?)),
];

fn togran_c(c: &Coll) -> bool {
    c.is(0x0C, 1) && c.feat_len == 65
}

/// `q` (length, class, command) to the device in `slot`; its answer takes the question's place.
fn ask(io: &Io, slot: u8, q: [u8; 3]) -> Option<Vec<u8>> {
    io.set(&[0x0A, slot << 4, q[0], q[1], q[2]])?;
    (0..15).find_map(|_| {
        ms(30);
        io.get(0x0A).filter(|r| r[1] & 0x0F == 2 && r[3..5] == q[1..])
    })
}

/// The level counts up to [9] (0: 100).
fn level(r: &[u8]) -> Got {
    let max = if r[9] == 0 { 100 } else { u16::from(r[9]) };
    if r[8] == 0 { OFF } else { pct((u16::from(r[8]) * 100 / max).min(100) as u8, r[7] == 1) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels() {
        assert_eq!(level(&[0x0A, 0x12, 4, 7, 0x80, 0, 0, 1, 76, 0]), pct(76, true));
        assert_eq!(level(&[0x0A, 0x12, 4, 7, 0x80, 0, 0, 0, 5, 10]), pct(50, false));
    }
}
