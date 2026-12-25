//! Delux M800 and M800 Pro, and what is built on them: Ninjutso Sora, Machenike M7 Pro, Lenovo
//! Legion M6X, AULA SC580 SE.
use super::*;
use std::sync::atomic::{AtomicU8, Ordering};

pub(super) const FAMS: &[Fam] = &[
    // Receiver, cable.
    fam(0x248A, &[0x5B2F, 0x5B2E], delux_c, Mouse, delux),
    fam(0x248D, &[0x5B5F, 0x5B5E], delux_c, Mouse, delux),
    fam(0x17EF, &[0x61AF], delux_c, Mouse, delux),
];

fn delux_c(c: &Coll) -> bool {
    c.is(0xFF00, 1) && c.feat_len >= 33
}

/// The receiver wants a higher number in each question; its first answer is often empty.
fn delux(io: &Io, _: &Dev) -> Got {
    static N: AtomicU8 = AtomicU8::new(1);
    let mut heard = None;
    for _ in 0..3 {
        io.set(&[0x0C, 1, 0x20, 0, N.fetch_add(1, Ordering::Relaxed)])?;
        ms(20);
        heard = level(&io.get(0x0C)?).or(heard);
        if matches!(heard, Some(Some(_))) {
            break;
        }
    }
    heard
}

/// [6], whether the mouse is there; [18] the level, 100 as soon as it charges ([19] is 1): it is
/// one only on battery (0) and full (2).
fn level(r: &[u8]) -> Got {
    if r[0] != 0x0C || r[2] != 0x20 || r[19] > 2 {
        return None;
    }
    if r[6] == 0 || r[18] == 0 || r[19] == 1 { OFF } else { pct(r[18], r[19] == 2) }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A Machenike M7 Pro and a Delux M800.
    #[test]
    fn answers() {
        assert_eq!(level(&[0x0C, 1, 0x20, 0, 3, 1, 0x10, 0, 0x4D, 0x32, 0x36, 0x33, 0x27, 1, 0, 0x95, 0x36, 0xFF, 0x35, 0]), pct(53, false));
        assert_eq!(level(&[0x0C, 1, 0x20, 0, 2, 1, 0x10, 0, 0x4D, 0x38, 0x30, 0x30, 0x29, 1, 0, 0x25, 0x25, 0xFF, 0x28, 0]), pct(40, false));
        assert_eq!(level(&[0x0C, 1, 0x20, 0, 2, 1, 0x10, 0, 0x4D, 0x38, 0x30, 0x30, 0x29, 1, 0, 0x25, 0x25, 0xFF, 0x64, 1]), OFF);
    }
}
