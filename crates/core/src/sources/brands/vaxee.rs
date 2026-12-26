//! VAXEE, and Pulsar's eS mice.
use super::*;

pub(super) const FAMS: &[Fam] = &[fam(0x3057, &[], vaxee_c, Mouse, vaxee)];

pub(super) fn vaxee_c(c: &Coll) -> bool {
    c.is(0xFF05, 1) && c.feat_len >= 64
}

/// The value read `cmd` got. One of 0 can't be told from the request read back.
fn value(r: &[u8], cmd: u8) -> Option<u8> {
    (r[..4] == [0x0E, 0xA5, cmd, 1] && r[4] > 0 && r[5] > 0).then(|| r[5])
}

/// 0B: the level in 5 % steps; 10: charging.
pub(super) fn vaxee(io: &Io, _: &Dev) -> Got {
    let q = |cmd, looks: u8| {
        io.set(&[0x0E, 0xA5, cmd, 1, 1])?;
        (0..looks).find_map(|_| {
            ms(100);
            value(&io.get(0x0E)?, cmd)
        })
    };
    let p = q(0x0B, 6).or_else(|| {
        ms(300);
        q(0x0B, 6)
    })?;
    if p > 20 { None } else { pct(p * 5, q(0x10, 2).is_some()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An E1 behind the 4K receiver (35 %, on battery), an NP-01S V3 (50 %).
    #[test]
    fn answers() {
        assert_eq!(value(&[0x0E, 0xA5, 0x0B, 1, 1, 7, 0], 0x0B), Some(7));
        assert_eq!(value(&[0x0E, 0xA5, 0x10, 1, 1, 0, 0], 0x10), None);
        assert_eq!(value(&[0x0E, 0xA5, 0x0B, 1, 1, 0x0A, 0], 0x0B), Some(10));
        assert_eq!(value(&[0x0E, 0xA5, 0x0B, 3, 1, 1, 0], 0x0B), None);
    }
}
