//! iKBC's W200 and W210, on Holtek's receiver.
use super::*;

pub(super) const FAMS: &[Fam] = &[fam(0x1A81, &[0x1202], |c| c.iface() == 1 && c.is(0xFF02, 2) && (c.in_len, c.out_len, c.feat_len) == (0, 0, 8), Keyboard, |io, _| level(&io.get(6)?))];

/// The level at 7, a little over 100 with new batteries: the one the receiver had when it was plugged in.
fn level(r: &[u8]) -> Got {
    (1..=127).contains(&r[7]).then(|| Some((r[7].min(100), false, true)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Captured from a W210: 70 %.
    #[test]
    fn levels() {
        assert_eq!(level(&[0, 0, 0, 0, 0, 0, 0, 70]), Some(Some((70, false, true))));
        assert_eq!(level(&[0, 0, 0, 0, 0, 0, 0, 102]), Some(Some((100, false, true))));
        assert_eq!(level(&[0; 8]), None);
    }
}
