//! Mice on EVision's chip: Redragon M999, Delux, Ajazz AJ199 Pro, Akko. Its keyboards and other
//! mice are `evision`, Lenovo's `lenovo`.
use super::*;

pub(super) const FAMS: &[Fam] = &[
    fam(0x320F, &[0x226F, 0x225B, 0x2260, 0x2275, 0x228A], ev_c, Mouse, |io, _| ev(io, &[4, 1, 0, 0x1A, 2])),
    fam(0x38EE, &[0x000C, 0x000F, 0x0028], ev_c, Mouse, |io, _| ev(io, &[4, 0x72, 0, 0x1A, 3, 0, 0, 0x55])),
    fam(0x38EE, &[0x0024], ev_c, Mouse, |io, _| ev(io, &[4, 0, 0, 0x1A, 6])),
];

fn ev_c(c: &Coll) -> bool {
    lay(c, 0xFF1C, 0x92, 64, 64)
}

/// `q`: each maker's own form of the command 0x1A; bytes 1 and 2 are its checksum, or an id.
fn ev(io: &Io, q: &[u8]) -> Got {
    (0..2).find_map(|_| io.ask(q, 600, level))
}

fn level(r: &[u8]) -> Got {
    match (r[0], r[3], r[8], r[9]) {
        // Asleep.
        (4, 0xFF, ..) => OFF,
        // At 0 it's the request, read back.
        (4, 0x1A, p @ 1..=100, s @ 0..=2) => pct(p, s != 0),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers() {
        // A Redragon M999, an Akko receiver; the request.
        assert_eq!(level(&[4, 7, 0, 0x1A, 2, 0, 0, 0, 0x61, 0]), pct(97, false));
        assert_eq!(level(&[4, 0, 0, 0x1A, 0, 0, 0, 0, 0x53, 0]), pct(83, false));
        assert_eq!(level(&[4, 0x72, 0, 0x1A, 3, 0, 0, 0x55, 0, 0]), None);
    }
}
