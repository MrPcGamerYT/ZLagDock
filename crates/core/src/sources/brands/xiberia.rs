//! XIBERIA, and the headset chip others share with it (requests that start with 0x55).
use super::*;

pub(super) const FAMS: &[Fam] = &[
    // The K06S always says 100 at once, and its level by itself 6 to 9 s later.
    Fam {
        every: 120,
        ..fam(0x36F9, &[0xF002], |c| lay(c, 0xFF90, 1, 64, 64), Audio, |io, _| io.ask(&[0x55, 0x65], 10_000, |r| (r[..4] == [0x55, 0x10, 9, 1] && (1..=100).contains(&r[4])).then(|| pct(r[4], false)))?)
    },
    fam(0x36F9, &[], |c| matches!(c.page, 0xFF90 | 0xFF82 | 0xFF00) && lay(c, c.page, 1, 64, 64), Audio, xiberia),
    fam(ANY, &[], |c| c.is(0xFF90, 1) && c.in_len == c.out_len && matches!(c.in_len, 64 | 65) && c.feat_len == 0, Audio, blk),
    // The same request on C-Media's receivers: iKF V11 Max, TAIDU THS326.
    fam(0x0D8C, &[0x0334, 0x035B], |c| lay(c, 0xFF02, 2, 64, 64), Audio, blk),
];

fn xiberia(io: &Io, d: &Dev) -> Got {
    match d.pid {
        0xF002 => None,
        // K03S, K02S Pro, K05S, S21: the level, then the state.
        0xC000..=0xC0FF => blk(io, d),
        _ => io.ask(&[0x55, 0x65, 1], 800, indexed).or_else(|| io.ask(&[0x55, 0x10, 1], 800, status))?,
    }
}

/// 55 65, the device asked for, %. Device 0 is the receiver, always at 100; 1 is the headset.
fn indexed(r: &[u8]) -> Option<Got> {
    (r[..3] == [0x55, 0x65, 1] && (1..=100).contains(&r[3])).then(|| pct(r[3], false))
}

/// 55 10 01, ?, link (0 none, 1 radio, 2 cable), volume, volume, % (bit 7 isn't part of it).
fn status(r: &[u8]) -> Option<Got> {
    (r[..3] == [0x55, 0x10, 1]).then(|| if r[4] == 1 { pct(r[7] & 0x7F, false) } else { OFF })
}

fn blk(io: &Io, d: &Dev) -> Got {
    // Now and then it doesn't answer the first time.
    (0..2).find_map(|_| io.ask(&[0x55, 0x65, 1], 1000, |r| level(r, d.vid, d.pid, &d.name)))?
}

/// 55 65, %, state: 0 on the cable, 2 in use, 3 charging, 4 full, 0x1A the headset is off (as
/// 55 0A is).
fn level(r: &[u8], vid: u16, pid: u16, name: &str) -> Option<Got> {
    // Dark Project HS5 V2: the device asked for, then its %, which can look like a state.
    if name == "DP-HS-1015" {
        return indexed(r);
    }
    match r[..4] {
        [0x55, 0x0A, ..] => Some(OFF),
        // The request itself, read back.
        [0x55, 0x65, 0 | 1, 0] => None,
        [0x55, 0x65, _, 0x1A] => Some(OFF),
        // On XIBERIA's the level on the cable is only near; the V9 Pro also says 0 off the cable.
        [0x55, 0x65, p @ 0..=100, 0] => Some(Some(Some((p, (vid, pid) != (0x291D, 0x385D), true)))),
        [0x55, 0x65, p, s @ (2 | 3)] => Some(pct(p, s == 3)),
        [0x55, 0x65, 1, p @ 4..=100] => Some(pct(p, false)),
        [0x55, 0x65, _, 4] => Some(pct(100, true)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers() {
        let blk = |r: &[u8]| level(r, 0x3837, 0x6045, "MCHOSE X9");
        // FIFINE HT6 at 80 %, MCHOSE V9 Pro at 40 %, ATK N9 V2 at 100 %, all in use.
        assert_eq!(blk(&[0x55, 0x65, 0x50, 2, 2, 0, 0, 0xFF]), Some(pct(80, false)));
        assert_eq!(blk(&[0x55, 0x65, 0x28, 2]), Some(pct(40, false)));
        assert_eq!(blk(&[0x55, 0x65, 0x64, 2]), Some(pct(100, false)));
        // XIBERIA K03S on the cable, off, and the request read back.
        assert_eq!(blk(&[0x55, 0x65, 0x34, 0]), Some(Some(Some((52, true, true)))));
        assert_eq!(blk(&[0x55, 0x65, 0x34, 0x1A]), Some(OFF));
        assert_eq!(blk(&[0x55, 0x65, 1, 0]), None);
        // MCHOSE V9 Pro, in use though it says 0.
        assert_eq!(level(&[0x55, 0x65, 0x28, 0], 0x291D, 0x385D, "MCHOSE V9 PRO"), Some(Some(Some((40, false, true)))));
        // Dark Project HS5 V2 at 28 %, and at the 26 % others mean "off" with.
        assert_eq!(level(&[0x55, 0x65, 1, 0x1C], 0x10D6, 0xB011, "DP-HS-1015"), Some(pct(28, false)));
        assert_eq!(level(&[0x55, 0x65, 1, 0x1A], 0x10D6, 0xB011, "DP-HS-1015"), Some(pct(26, false)));
        // XIBERIA T7: its receiver, then its headset at 37 %.
        assert_eq!(indexed(&[0x55, 0x65, 0, 0x64]), None);
        assert_eq!(indexed(&[0x55, 0x65, 1, 0x25]), Some(pct(37, false)));
        assert_eq!(status(&[0x55, 0x10, 1, 0, 1, 0, 0, 0xD0]), Some(pct(80, false)));
        assert_eq!(status(&[0x55, 0x10, 9, 1, 0x0D, 0, 0, 0]), None);
    }
}
