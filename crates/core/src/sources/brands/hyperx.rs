//! HyperX (HP, and Kingston before it). Each generation speaks its own protocol: a receiver is
//! asked only on the collection that answers it, and only a reply to the query counts.
use super::*;

pub(super) const FAMS: &[Fam] = &[
    // Cloud III, Cloud II Core.
    fam(0x03F0, &[0x0FCC, 0x05B7, 0x0C9D, 0x06B7, 0x0E9D, 0x069F, 0x0995, 0x0795], ff13, Audio, |io, _| {
        let q = |cmd| io.ask(&[0x66, cmd], 800, |r| (r[..2] == [0x66, cmd]).then(|| r[2]));
        if q(0x82) == Some(0) {
            return OFF;
        }
        let p = io.ask(&[0x66, 0x89], 800, cloud_3)?;
        // 2: full, still on its cable.
        pct(p, matches!(q(0x8A), Some(1 | 2)))
    }),
    // Cloud III S.
    fam(0x03F0, &[0x06BE, 0x02CC], |c| lay(c, 0x01C0, 1, 64, 64), Audio, |io, _| cloud_3s(io, true)),
    // Cloud Stinger 3 (PlayStation, PC, Xbox), Cloud Mix 2: no query known for the charging.
    fam(0x03F0, &[0x03C6, 0x01C6, 0x0DC5, 0x0FAE], |c| lay(c, 0x01C0, 1, 64, 64), Audio, |io, _| cloud_3s(io, false)),
    // Cloud II, HP's.
    fam(0x03F0, &[0x0696, 0x018B, 0x038B, 0x058B], |c| c.is(0xFF90, 0x0303), Audio, |io, _| cloud_2(io)),
    // Cloud Stinger 2: a burst of queries drops its radio link. No answer about the link, no more.
    Fam { vid: 0x03F0, pids: &[0x0D93], coll: |c| c.is(0xFF90, 0x0303), kind: Audio, every: 60, ask: |io, _| if bb(io, 1)?[0] == 0 { OFF } else { cloud_2(io) } },
    // Cloud II, Cloud Flight S.
    fam(0x0951, &[0x1718, 0x16EA, 0x16EB], ff13, Audio, kingston),
    fam(0x03F0, &[0x0C8A], ff13, Audio, kingston),
    // Cloud Alpha.
    fam(0x03F0, &[0x098D], |c| c.is(0xFF43, 0x0202), Audio, cloud_alpha),
    fam(0x0951, &[0x1743, 0x1765], |c| c.is(0xFF43, 0x0202), Audio, cloud_alpha),
    // Cloud Alpha 2.
    fam(0x03F0, &[0x08BE], |c| c.is(0xFF13, 0xFF00), Audio, universal),
    // Pulsefire Haste 2 (Core, Mini), Saga Pro.
    fam(0x03F0, &[0x0AB5, 0x0D97, 0x0F98, 0x0DA0, 0x06BF], |c| vendor(c, 2), Mouse, universal),
    // Pulsefire Haste 2 S (receiver, cable), Saga Pro on its cable.
    fam(0x03F0, &[0x0BB8, 0x0AB8, 0x04BF], |c| c.is(0xFF90, 0xFF00), Mouse, universal),
    // Cloud Flight 2. It says its level by itself too, so it's heard even if the query isn't sent.
    fam(0x03F0, &[0x0AC1, 0x0CC1], |c| c.is(0xFF90, 0xFF00), Audio, |io, _| {
        _ = io.write(&[0x50, 2]);
        io.hear(1500, flight_2)
    }),
    // Instant Pair receivers.
    fam(0x03F0, &[0x01BF, 0x01C5], |c| c.is(0xFF90, 0xFF00), Audio, instant_pair),
    // Pulsefire Haste.
    fam(0x03F0, &[0x028E, 0x048E], |c| c.is(0xFF00, 1) && vendor(c, 65), Mouse, |io, _| io.ask(&[0, 0x51], 800, haste)),
    // Pulsefire Dart.
    fam(0x0951, &[0x16E1], |c| c.page == 0xFF00 && vendor(c, 2), Mouse, |io, _| io.ask(&[0, 0x51], 1000, dart)),
    fam(0x03F0, &[0x068E], |c| c.page == 0xFF00 && vendor(c, 2), Mouse, |io, _| io.ask(&[0, 0x51], 1000, dart)),
    // Cloud Flight.
    fam(0x0951, &[0x16C4, 0x1723, 0x1749], flight_c, Audio, |io, _| io.ask(&[0x21, 0xFF, 5], 1000, flight)?),
    fam(0x03F0, &[0x0E90], flight_c, Audio, |io, _| io.ask(&[0x21, 0xFF, 5], 1000, flight)?),
    // Cloud Stinger Core, Cloud Core.
    fam(0x03F0, &[0x0A93, 0x0A8E, 0x0B93], stinger_core_c, Audio, stinger_core),
    fam(0x0951, &[0x170B, 0x1713, 0x173F, 0x1740], stinger_core_c, Audio, stinger_core),
];

/// Not the consumer keys' collection, as long on some.
fn ff13(c: &Coll) -> bool {
    lay(c, 0xFF13, 1, 62, 62)
}

/// Not FF00:0001, which these receivers have too.
fn flight_c(c: &Coll) -> bool {
    c.usage == 0x0303 && vendor(c, 3)
}

fn stinger_core_c(c: &Coll) -> bool {
    c.is(0xFF00, 1) && c.feat_len >= 32
}

/// Cloud III's level, after its voltage (0: not measured yet).
fn cloud_3(r: &[u8]) -> Option<u8> {
    (r[0] == 0x66 && matches!(r[1], 0x89 | 0x0D) && r[2..4] != [0, 0]).then(|| r[4])
}

/// Cloud III S and its kin: 2 the link (0 off; on is 2 on some, 1 on others), 6 the level, 0x48
/// the charging.
fn cloud_3s(io: &Io, charge: bool) -> Got {
    let q = |cmd| io.ask(&[0x0C, 2, 3, 1, 0, cmd], 1000, |r| cloud_3s_val(r, cmd));
    if q(2) == Some(0) {
        return OFF;
    }
    match q(6)? {
        0xFF => OFF,
        p => pct(p, charge && matches!(q(0x48), Some(1 | 2))),
    }
}

fn cloud_3s_val(r: &[u8], cmd: u8) -> Option<u8> {
    (r[..6] == [0x0C, 2, 3, 1, 0, cmd]).then(|| r[6])
}

/// HP's Cloud II: 1 the link, 2 the level, 3 the charging.
fn bb(io: &Io, cmd: u8) -> Option<[u8; 2]> {
    io.ask(&[6, 0xFF, 0xBB, cmd], 1000, |r| bb_val(r, cmd))
}

fn bb_val(r: &[u8], cmd: u8) -> Option<[u8; 2]> {
    (r[..4] == [6, 0xFF, 0xBB, cmd]).then(|| [r[4], r[7]])
}

fn cloud_2(io: &Io) -> Got {
    pct(bb(io, 2)?[1], bb(io, 3).is_some_and(|r| matches!(r[0], 1 | 2)))
}

/// Kingston's Cloud II and Flight S. The Cloud II answers one query per handle, after its input
/// report 6 is read; the Flight S also tells its link.
fn kingston(io: &Io, d: &Dev) -> Got {
    let q = |io: &Io, cmd: u8| io.ask(&[6, 0, 2, 0, 0x9A, 0, 0, 0x68, 0x4A, 0x8E, 0x0A, 0, 0, 0, 0xBB, cmd], 1000, |r| (r[0] == 0x0B && r[2..4] == [0xBB, cmd]).then(|| [r[4], r[7]]));
    let on_cable = |r: Option<[u8; 2]>| r.is_some_and(|r| matches!(r[0], 1 | 2));
    if matches!(d.pid, 0x16EA | 0x16EB) {
        if q(io, 1).is_some_and(|r| r[0] == 0) {
            return OFF;
        }
        return pct(q(io, 2)?[1], on_cable(q(io, 3)));
    }
    _ = io.input(6);
    let p = q(io, 2)?[1];
    let again = d.colls.iter().rev().find(|c| ff13(c)).and_then(Io::open);
    pct(p, on_cable(again.and_then(|io| {
        _ = io.input(6);
        q(&io, 3)
    })))
}

fn cloud_alpha(io: &Io, _: &Dev) -> Got {
    let q = |cmd| io.ask(&[0x21, 0xBB, cmd], 1000, |r| (r[0] == 0x21 && r[2] == cmd).then(|| r[3]));
    if q(3)? == 1 {
        return OFF;
    }
    pct(q(0x0B)?, q(0x0C) == Some(1))
}

/// Mice whose link was down when last asked: their first level after it is a false 40 %, for some
/// seconds.
static ASLEEP: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// The protocol of HyperX's devices since the Haste 2: 0x52 the link, 0x50 the battery.
fn universal(io: &Io, d: &Dev) -> Got {
    // The receiver only acknowledges while the device wakes up: asked again.
    let q = |cmd: u8, sub: u8, times: u8| {
        (0..times).find_map(|n| {
            if n > 0 {
                ms(30);
            }
            io.ask(&[cmd, sub], 500, |r| universal_val(r, cmd, sub)).flatten()
        })
    };
    // On its cable a mouse says its radio's link is down.
    if !matches!(d.pid, 0x0D97 | 0x0AB8 | 0x04BF) {
        let link = q(0x52, 1, 2).map(|r| r[0]);
        let mut asleep = ASLEEP.lock().unwrap_or_else(|e| e.into_inner());
        let was = asleep.iter().position(|u| *u == d.usb);
        match (link, was) {
            (Some(0), None) => asleep.push(d.usb.clone()),
            (Some(1..), Some(i)) => _ = asleep.swap_remove(i),
            _ => {}
        }
        if link == Some(0) || link.is_some() && was.is_some() && d.pid != 0x08BE {
            return OFF;
        }
    }
    let [p, c] = q(0x50, 2, 4)?;
    pct(p, matches!(c, 1 | 2))
}

/// The answer to `cmd sub`; Some(None): refused for now. An 0xFF report acknowledges any query
/// (device id, then its `cmd sub` and 0 for accepted): the answer comes after it.
fn universal_val(r: &[u8], cmd: u8, sub: u8) -> Option<Option<[u8; 2]>> {
    if r[..2] == [cmd + 1, sub] {
        return Some(Some([r[2], r[3]]));
    }
    (r[0] == 0xFF && r[14..16] == [cmd, sub] && r[16] != 0).then_some(None)
}

/// Its answer, its level by itself, or its goodbye.
fn flight_2(r: &[u8]) -> Got {
    match r[..3] {
        [0x51, 2, p] => pct(p, matches!(r[3], 1 | 2)),
        [0xFB, 0x13, 0] => pct(r[3], false),
        [0xFB, 0x0A, 0] => OFF,
        _ => None,
    }
}

/// A receiver for up to three devices: its table says which slot the headset is in; the headset
/// answers on another collection.
fn instant_pair(io: &Io, d: &Dev) -> Got {
    let from = Io::open(d.colls.iter().find(|c| c.is(0xFFA0, 0xFF00))?)?;
    let Some(slot) = io.ask(&[0x70, 2], 1000, paired)? else { return OFF };
    let sub = 2 | slot << 6;
    io.write(&[0x50, sub])?;
    from.hear(1000, |r| if r[..2] == [0x51, sub] { pct(r[2], matches!(r[3], 1 | 2)) } else { None })
}

/// The slot of the Cloud III S or Cloud Flight 2 connected, in the receiver's table (8 bytes each:
/// connected at 1, USB ids at 2 and 4).
fn paired(r: &[u8]) -> Option<Option<u8>> {
    let is = |b: &[u8]| b[1] == 1 && b[2..4] == [0xF0, 0x03] && matches!(b[4..6], [0xBE, 0x05] | [0xC1, 0x0B]);
    (r[..2] == [0x71, 2]).then(|| (1..=3u8).zip(r[3..27].chunks(8)).find(|(_, b)| is(b)).map(|(n, _)| n))
}

/// 0 or 0xFF: asleep.
fn haste(r: &[u8]) -> Got {
    match (r[0], r[4]) {
        (0x51, 0 | 0xFF) => OFF,
        (0x51, p) => pct(p, matches!(r[5], 1 | 2)),
        _ => None,
    }
}

fn dart(r: &[u8]) -> Got {
    match r[..4] {
        [0x51, 0, 0, 3] => pct(r[4], r[5] == 1),
        [0x51, ..] => OFF,
        _ => None,
    }
}

/// Cloud Flight's voltage. Some(None): it's the charger's, no level to tell.
fn flight(r: &[u8]) -> Option<Got> {
    (r[..3] == [0x21, 0xFF, 5]).then(|| match u16::from_be_bytes([r[3], r[4]]) {
        mv @ 2500..=4115 => pct(curve(mv, &[(3975, 100), (3950, 93), (3900, 82), (3850, 71), (3800, 55), (3750, 36), (3700, 16), (3650, 5), (3400, 0)]), false),
        _ => None,
    })
}

/// Cloud Stinger Core: feature report 0xFF, first the link, then the battery. A reply takes some
/// 40 ms; until then the last one is there.
fn stinger_core(io: &Io, _: &Dev) -> Got {
    io.set(&[0xFF, 7, 0, 0xFD, 4, 0, 0, 2, 0x82, 3, 5, 0x29, 0x0F, 0, 0, 3, 0x68, 0x10])?;
    let link = (0..10).find_map(|_| {
        ms(20);
        stinger_core_link(&io.get(0xFF)?)
    });
    if link == Some(false) {
        return OFF;
    }
    io.set(&[0xFF, 7, 0, 0xFD, 4, 0x0C, 0xF1, 2, 1, 4, 0xF0, 0x0C])?;
    (0..15).find_map(|_| {
        ms(20);
        stinger_core_bat(&io.get(0xFF)?)
    })
}

/// Whether it's on. Not the query itself, nor an empty or battery reply left from before.
fn stinger_core_link(r: &[u8]) -> Option<bool> {
    match (r[1], r[11]) {
        (7 | 1 | 0x12, _) => None,
        (_, 1) => Some(true),
        (_, 3) => Some(false),
        _ => None,
    }
}

/// 3 on battery, 5 charging, 6 full; then its voltage, on a curve of its own while charging.
fn stinger_core_bat(r: &[u8]) -> Got {
    let mv = u16::from_le_bytes([r[11], r[12]]);
    if r[..3] != [0xFF, 0x12, 5] || !(2500..=4500).contains(&mv) {
        return None;
    }
    match r[9] {
        3 => pct(curve(mv, &[(4121, 100), (4042, 90), (3954, 80), (3905, 70), (3838, 60), (3785, 50), (3763, 40), (3738, 30), (3700, 20), (3651, 10), (3517, 0)]), false),
        5 => pct(curve(mv, &[(4130, 100), (4090, 90), (4050, 80), (4000, 70), (3967, 60), (3946, 50), (3930, 40), (3916, 30), (3871, 20), (3831, 10), (3400, 0)]), true),
        6 => pct(100, true),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b(p: u8, c: bool) -> Got {
        Some(Some((p, c, false)))
    }

    /// As `Io` hands a report over.
    fn r(b: &[u8]) -> Vec<u8> {
        let mut v = b.to_vec();
        v.resize(64, 0);
        v
    }

    /// Answers recorded by owners of each, unless said.
    #[test]
    fn headsets() {
        // Cloud III; no voltage yet (made up).
        assert_eq!((cloud_3(&r(&[0x66, 0x89, 0x0E, 0xD7, 0x30])), cloud_3(&r(&[0x66, 0x89, 0, 0, 0x30]))), (Some(48), None));
        // Cloud III S, and the query itself with another operation (made up).
        assert_eq!(cloud_3s_val(&r(&[0x0C, 2, 3, 1, 0, 6, 0x47, 0x0F, 0x40]), 6), Some(71));
        assert_eq!((cloud_3s_val(&r(&[0x0C, 2, 3, 1, 0, 2, 2]), 6), cloud_3s_val(&r(&[0x0C, 2, 3, 0, 0, 6, 1]), 6)), (None, None));
        // Cloud II, HP's.
        assert_eq!(bb_val(&r(&[6, 0xFF, 0xBB, 2, 0, 0x0F, 0x12, 0x3E]), 2), Some([0, 62]));
        assert_eq!(bb_val(&r(&[6, 0xFF, 0xBB, 1, 1]), 2), None);
        // Cloud Flight 2: asked, by itself, off, a heartbeat.
        assert_eq!((flight_2(&r(&[0x51, 2, 0x2C, 0, 0x1A])), flight_2(&r(&[0xFB, 0x13, 0, 0x28, 0x5F]))), (b(44, false), b(40, false)));
        assert_eq!((flight_2(&r(&[0xFB, 0x0A, 0])), flight_2(&r(&[0x45, 2]))), (OFF, None));
    }

    /// Made up from the documented layouts.
    #[test]
    fn voltages() {
        assert_eq!(flight(&r(&[0x21, 0xFF, 5, 0x0E, 0xD8])), Some(b(55, false)));
        assert_eq!((flight(&r(&[0x21, 0xFF, 5, 0x10, 0x14])), flight(&r(&[0x21, 0xFF, 4, 0x0E, 0xD8]))), (Some(None), None));
        let core = |s: u8, mv: u16| stinger_core_bat(&r(&[0xFF, 0x12, 5, 0, 0, 0, 0, 0, 0, s, 0, mv as u8, (mv >> 8) as u8]));
        assert_eq!((core(3, 3954), core(5, 4000), core(6, 4200), core(3, 0)), (b(80, false), b(70, true), b(100, true), None));
        // The link's query, read back: 0x0F29 isn't its voltage.
        let q = r(&[0xFF, 7, 0, 0xFD, 4, 0, 0, 2, 0x82, 3, 5, 0x29, 0x0F]);
        assert_eq!((stinger_core_bat(&q), stinger_core_link(&q)), (None, None));
        let link = |v: u8| stinger_core_link(&r(&[0xFF, 0x0C, 5, 0, 0, 0, 0, 0, 0, 0, 0, v]));
        assert_eq!((link(1), link(3), stinger_core_link(&r(&[0xFF, 1, 0]))), (Some(true), Some(false), None));
    }

    #[test]
    fn instant_pair_slots() {
        // Made up from the documented layout: a mouse first, then a Cloud III S.
        let mut t = r(&[0x71, 2]);
        t[3..9].copy_from_slice(&[0, 1, 0xF0, 0x03, 0xBF, 0x04]);
        t[11..17].copy_from_slice(&[0, 1, 0xF0, 0x03, 0xBE, 0x05]);
        assert_eq!(paired(&t), Some(Some(2)));
        t[12] = 0;
        assert_eq!((paired(&t), paired(&r(&[0x45, 2]))), (Some(None), None));
    }

    #[test]
    fn mice() {
        // Haste 2 S, then a Haste 2's receiver accepting the query, and refusing it (made up).
        assert_eq!(universal_val(&r(&[0x51, 2, 0x2F, 0, 0x1C, 0, 0xE8, 0x0E]), 0x50, 2), Some(Some([47, 0])));
        let mut ack = r(&[0xFF, 1, 0xBF, 0xB4, 0xC7, 0x20, 0x22, 0x98, 0x5E, 0xF9, 0x75, 0xCF, 0x11, 0x76, 0x50, 2, 0]);
        assert_eq!((universal_val(&ack, 0x50, 2), universal_val(&ack, 0x52, 1)), (None, None));
        ack[16] = 1;
        assert_eq!((universal_val(&ack, 0x50, 2), universal_val(&ack, 0x52, 1)), (Some(None), None));
        // Dart, then asleep.
        assert_eq!((dart(&r(&[0x51, 0, 0, 3, 0x45, 0, 0x0F, 0x44])), dart(&r(&[0x51, 0, 2, 0xEC, 5]))), (b(69, false), OFF));
        // Haste (made up).
        assert_eq!((haste(&r(&[0x51, 0, 0, 0, 80, 1])), haste(&r(&[0x51])), haste(&r(&[0x52]))), (b(80, true), OFF, None));
    }
}
