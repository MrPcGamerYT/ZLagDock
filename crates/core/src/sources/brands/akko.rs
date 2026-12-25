//! Akko's "2.4G Wireless Device" receiver (ROYALAXE's too). Its others are RongYuan's (`rongyuan`).
use super::*;

pub(super) const FAMS: &[Fam] = &[
    // The feature report of its keyboard's collection: Windows gives it without the keys.
    fam(0x25A7, &[0x2420], |c| c.iface() == 0 && c.is(1, 6) && c.feat_len == 65, Keyboard, |io, _| {
        if query(io, 0xFD)?[..2] != [0xAA, 0x55] {
            return None;
        }
        level(&query(io, 0xFB)?)
    }),
];

/// The answer to `cmd` after its report id, once it isn't empty nor the request read back.
fn query(io: &Io, cmd: u8) -> Option<Vec<u8>> {
    io.set(&[0, cmd])?;
    (0..4).find_map(|_| {
        ms(20);
        io.get(0).map(|r| r[1..].to_vec()).filter(|r| r[0] != cmd && r.iter().any(|&b| b != 0))
    })
}

/// 1 when the keyboard can be read, the level (kept when it can't). It doesn't tell the charger.
fn level(r: &[u8]) -> Got {
    match (r[0], r[1]) {
        (0, _) => OFF,
        (1, p @ 1..=100) => pct(p, false),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels() {
        assert_eq!(level(&[1, 64, 0, 1]), Some(Some((64, false, false))));
        assert_eq!(level(&[1, 64, 1, 1]), Some(Some((64, false, false)))); // idle
        assert_eq!(level(&[0, 64, 1, 0]), OFF);
    }
}
