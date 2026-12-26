//! Compx's chip (Nordic mice: ATK, VXE, VGN, Pulsar, Redragon, Attack Shark, Lamzu…).
use super::*;

pub(super) const FAMS: &[Fam] = &[
    fam(0x3554, &[], compx_c, Mouse, compx),
    fam(0x373B, &[], compx_c, Mouse, compx),
    fam(0x33E4, &[], compx_c, Mouse, compx),
    fam(0x3710, &[], compx_c, Mouse, compx),
    fam(0x3770, &[], compx_c, Mouse, compx),
    fam(0x35BB, &[0xD3FA, 0xD3FB, 0xD3FC, 0xD3FD], compx_c, Mouse, compx),
    fam(0x379A, &[0x3328, 0x0CEC, 0x3319], compx_c, Mouse, compx),
    // CHERRY XTRFY's receiver (CHERRY's keyboards: `evision`).
    fam(0x046A, &[0x0330], compx_c, Mouse, compx),
    fam(ANY, &[], compx_c, Mouse, compx),
];

/// Compx's collection. Both lengths count: its keyboards' has 20 bytes, and some ATK cables have a
/// second one, of 19, that takes other commands.
pub(super) fn compx_c(c: &Coll) -> bool {
    lay(c, 0xFF02, 2, 17, 17)
}

/// Compx's 17-byte frame: 8, the command, …, a checksum that makes it all add up to 0x55.
pub(super) fn compx_frame(cmd: u8) -> [u8; 17] {
    let mut q = [0u8; 17];
    (q[0], q[1]) = (8, cmd);
    q[16] = 0x55u8.wrapping_sub(sum(&q[..16]));
    q
}

/// The first two bytes `r` answers `q` with. Some receivers send the request back first: it would
/// read as "not linked".
fn answer(q: &[u8; 17], r: &[u8]) -> Option<[u8; 2]> {
    (r[..17] != q[..] && r[..2] == q[..2] && sum(&r[..17]) == 0x55).then(|| [r[6], r[7]])
}

pub(super) fn compx(io: &Io, d: &Dev) -> Got {
    let id = (d.vid, d.pid);
    // ATK's Duckbill Elite: the same collection on another chip.
    if id == (0x373B, 0x1282) {
        return None;
    }
    let q = |cmd| {
        let f = compx_frame(cmd);
        io.ask(&f, 500, |r| answer(&f, r))
    };
    // Chimera's V2 has another meaning for the link's byte.
    let link = if id == (0x3554, 0xF512) { None } else { q(3) };
    if link.is_some_and(|l| l[0] == 0) {
        return OFF;
    }
    // G-Wolves' WARG often misses the first ones.
    let tries = if id == (0x33E4, 0x3854) { 4 } else { 1 + u8::from(link.is_some()) };
    match (0..tries).find_map(|_| q(4)) {
        Some([p, c]) => pct(p, c != 0),
        None => link.map(|_| None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The battery request and its checksum.
    #[test]
    fn frame() {
        assert_eq!((compx_frame(4)[..2].to_vec(), compx_frame(4)[16]), (vec![8, 4], 0x49));
    }

    /// Two ATK receivers' answers: 75 %, and 95 % charging; the request sent back is none.
    #[test]
    fn answers() {
        let q = compx_frame(4);
        assert_eq!(answer(&q, &[8, 4, 0, 0, 0, 2, 0x4B, 0, 0x10, 0x3A, 0, 0, 0, 0, 0, 0, 0xB2]), Some([75, 0]));
        assert_eq!(answer(&q, &[8, 4, 0, 0, 0, 2, 0x5F, 1, 0x10, 0xE2, 0, 0, 0, 0, 0, 0, 0xF5]), Some([95, 1]));
        assert_eq!(answer(&q, &q), None);
    }
}
