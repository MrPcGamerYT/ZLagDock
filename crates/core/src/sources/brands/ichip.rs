//! I-CHIP's keyboard receiver: YUNZII B87, MageGee Light87.
use super::*;

pub(super) const FAMS: &[Fam] = &[fam(0x056D, &[0xC077], |c| c.iface() == 1 && lay(c, 0xFF00, 1, 64, 64) && c.feat_len == 0, Keyboard, |io, _| io.ask(&[0x0A, 5], 500, parse))];

/// The level at 14: the one the keyboard told when it connected.
fn parse(r: &[u8]) -> Got {
    (r[..2] == [0x0A, 5] && (1..=100).contains(&r[14])).then(|| Some((r[14], false, true)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers() {
        let mut r = [0u8; 64];
        r[..2].copy_from_slice(&[0x0A, 5]);
        assert_eq!(parse(&r), None); // the request read back
        (r[14], r[15]) = (80, 39);
        assert_eq!(parse(&r), Some(Some((80, false, true))));
    }
}
