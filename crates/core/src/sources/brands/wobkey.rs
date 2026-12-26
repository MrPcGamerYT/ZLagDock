//! WOBKEY's Rainy75 V2 and Rainy98, and URX's Core75, on the vendor id they share.
use super::*;

pub(super) const FAMS: &[Fam] = &[
    // Their receivers and cables tell the battery every 5 s: nothing is sent (a query needs a session).
    Fam { vid: 0x36B0, pids: &[0x3071, 0x3075, 0x3091, 0x3098], coll: |c| lay(c, 0xFF60, 0x61, 257, 257), kind: Keyboard, every: 300, ask: |io, _| io.hear(5600, rainy) },
    // Other makers' keyboards, with a protocol of their own, have the same receiver.
    fam(0x36B0, &[0x3002], |c| c.iface() == 1 && lay(c, 0xFF60, 0x61, 33, 33), Keyboard, |io, d| if d.name.to_uppercase().contains("URX") { io.ask(&[0, 8, 0, 7], 800, urx) } else { None }),
];

/// 0xBE 0xBB, the frame's length, the level, the state (1 full, 2 charging), …, 0xED.
fn rainy(r: &[u8]) -> Got {
    let n = usize::from(r[2]);
    if r[..2] == [0xBE, 0xBB] && matches!(n, 6 | 10 | 14) && r[n - 1] == 0xED && r[3] > 0 && r[4] <= 2 { pct(r[3], r[4] == 2) } else { None }
}

/// VIA's custom value 7 of channel 0.
fn urx(r: &[u8]) -> Got {
    if r[..3] == [8, 0, 7] && r[3] > 0 { pct(r[3], false) } else { None }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Captured from a Rainy75 V2 (87 %) and a Core75 (76 %).
    #[test]
    fn answers() {
        assert_eq!(rainy(&[0xBE, 0xBB, 6, 0x57, 0, 0xED]), Some(Some((87, false, false))));
        assert_eq!(rainy(&[0xBE, 0xBB, 4, 0xED, 0]), None); // the request read back
        assert_eq!(urx(&[8, 0, 7, 76]), Some(Some((76, false, false))));
        assert_eq!(urx(&[8, 0, 7, 0]), None);
    }
}
