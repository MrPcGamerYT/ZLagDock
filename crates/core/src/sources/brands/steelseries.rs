//! SteelSeries: Arctis headsets, Aerox, Prime and Rival mice, Apex wireless keyboards. Most have
//! their commands on FFC0:0001, wired mice and keyboards too: every family lists its products.
use super::*;

pub(super) const FAMS: &[Fam] = &[
    // Arctis 1 Wireless (also Xbox, Cyberpunk), 7P, 7X.
    fam(0x1038, &[0x12B3, 0x12B6, 0x12D0, 0x12D2, 0x12D5, 0x12D7], |c| c.is(0xFF43, 0x202), Audio, |io, _| io.ask(&[6, 0x12], 1000, arctis1)),
    // Arctis 7 (2018, 2019), Pro.
    fam(0x1038, &[0x1260, 0x12AD, 0x1252], |c| c.is(0xFF43, 0x202), Audio, arctis7),
    // Arctis 9: its 0x12C4 is only its volume keys.
    fam(0x1038, &[0x12C2], |c| c.is(0xFFC0, 1) && c.out_len > 0, Audio, |io, _| io.ask(&[0, 0x20], 1000, arctis9)),
    // Arctis Pro Wireless.
    fam(0x1038, &[0x1290], |c| c.iface() == 0 && c.out_len > 0, Audio, pro_wireless),
    // Arctis Nova Pro Wireless.
    fam(0x1038, &[0x12E0, 0x12E5, 0x225D], |c| c.is(0xFFC0, 1), Audio, |io, _| io.ask(&[6, 0xB0], 1000, nova_pro)),
    // Arctis Nova Elite (its base's front port, its rear ones, Sage & Gold), Nova Pro Omni.
    fam(0x1038, &[0x2244, 0x2246, 0x2270, 0x2290], |c| c.is(0xFFC0, 1), Audio, |io, _| io.ask(&[1, 0xB0], 1000, nova_elite)),
    // Arctis 7+, Nova 4 and 4X, Nova 7, 7X and 7P before their firmware of January 2026.
    fam(0x1038, &[0x220E, 0x2212, 0x2216, 0x2236, 0x12F2, 0x12F6, 0x2202, 0x2206, 0x220A, 0x223A, 0x227A, 0x22A4], nova_c, Audio, |io, _| io.ask(&[0, 0xB0], 1000, nova_steps)),
    // The same Nova 7 after it, and their Gen 2.
    fam(0x1038, &[0x22A1, 0x227E, 0x2258, 0x229E, 0x2298, 0x22A5, 0x22A7, 0x22A9, 0x22AB, 0x22AD], nova_c, Audio, |io, _| io.ask(&[0, 0xB0], 1000, nova_7)),
    // Arctis Nova 3P, 3X, 5, 5X.
    fam(0x1038, &[0x2269, 0x226D, 0x2232, 0x2253, 0x2264], nova_c, Audio, |io, _| io.ask(&[0, 0xB0], 1000, nova_5)),
    // Arctis GameBuds, GameBuds X.
    fam(0x1038, &[0x230A, 0x2317], nova_c, Audio, |io, _| io.ask(&[0, 0xB0], 1000, buds)),
    fam(0x1038, AEROX, |c| c.iface() == 3 && c.out_len > 0, Mouse, aerox),
    // Rival 3 Wireless, and its Gen 2.
    fam(0x1038, &[0x1830, 0x1872], |c| c.iface() == 3 && c.out_len > 0, Mouse, rival),
    // Rival 650, on its cable and its receiver.
    fam(0x1038, &[0x172B, 0x1726], |c| c.iface() == 0 && c.out_len > 0, Mouse, rival),
    // Rival Pro's base.
    fam(0x1038, &[0x1880], |c| c.iface() == 2 && c.out_len > 0, Mouse, |io, _| io.ask(&[0, 0x92], 500, rival_pro)),
    // Apex Pro Mini and TKL Wireless, on their receiver and their cable: nothing is sent, the last
    // report of this collection is the battery's unless another event came after it.
    Fam {
        vid: 0x1038,
        pids: &[0x1624, 0x1626, 0x1630, 0x1632],
        coll: |c| c.is(0xFFC1, 1) && c.in_len == 65,
        kind: Keyboard,
        every: 60,
        ask: |io, _| apex(&io.input(0)?),
    },
];

fn nova_c(c: &Coll) -> bool {
    c.is(0xFFC0, 1) && c.out_len > 0
}

/// Link (1: off, 3: on), %.
fn arctis1(r: &[u8]) -> Got {
    if r[..2] != [6, 0x12] {
        None
    } else if r[2] == 1 {
        OFF
    } else {
        pct(r[3], false)
    }
}

/// The link is another request (3: on). It may say more than 100 %; an old firmware, 0 when off.
fn arctis7(io: &Io, _: &Dev) -> Got {
    let link = io.ask(&[6, 0x14], 1000, |r| (r[..2] == [6, 0x14]).then(|| r[2]));
    if link.is_some_and(|l| l != 3) {
        return OFF;
    }
    io.ask(&[6, 0x18], 1000, |r| (r[..2] == [6, 0x18]).then(|| (r[2] > 0).then(|| (r[2].min(100), false, false))))
}

/// AA, link (1: on; else the rest is old), voltage (2 bytes), charging. 55: nothing to tell.
fn arctis9(r: &[u8]) -> Got {
    match r[0] {
        0xAA if r[1] == 1 => steps(r[3], r[4] == 1, 0x64, 0x9A),
        0xAA | 0x55 => OFF,
        _ => None,
    }
}

/// The answers don't say to what: the link's second byte is 2, the battery's 0. Its base drops a
/// request that comes while it still answers the one before.
fn pro_wireless(io: &Io, _: &Dev) -> Got {
    if io.ask(&[0, 0x41, 0xAA], 1000, |r| (matches!(r[0], 2 | 4) && r[1] == 2).then(|| r[0]))? != 4 {
        return OFF;
    }
    ms(100);
    io.ask(&[0, 0x40, 0xAA], 1000, |r| if r[0] <= 4 && r[1] == 0 { steps(r[0], false, 0, 4) } else { None })
}

/// Byte 15: 1 off, 2 charging, 4 charged on its cable, 8 on battery.
fn nova_pro(r: &[u8]) -> Got {
    if r[..2] != [6, 0xB0] {
        None
    } else if r[15] == 1 {
        OFF
    } else {
        steps(r[6], matches!(r[15], 2 | 4), 0, 8)
    }
}

/// Byte 14: its link, 8 when on (off, 4 and level 0); byte 15 as [`nova_pro`]'s.
fn nova_elite(r: &[u8]) -> Got {
    if r[..2] != [1, 0xB0] {
        None
    } else if r[14] != 8 || r[15] == 1 {
        OFF
    } else {
        pct(r[6], matches!(r[15], 2 | 4))
    }
}

/// The Nova's status: B0, link (3: on), the level, then the cable (1 charging, 2 charged, 3 on
/// battery; the 3P says 0). `at`: the level's place.
fn nova(r: &[u8], at: usize, level: fn(u8, bool) -> Got) -> Got {
    match (r[0], r[1]) {
        (0xB0, 3) => level(r[at], matches!(r[at + 1], 1 | 2)),
        (0xB0, _) => OFF,
        _ => None,
    }
}

/// 5 levels, from 0. Over 4 it's a later firmware's %.
fn nova_steps(r: &[u8]) -> Got {
    nova(r, 2, |v, c| if v > 4 { pct(v, c) } else { steps(v, c, 0, 4) })
}

fn nova_7(r: &[u8]) -> Got {
    nova(r, 2, pct)
}

fn nova_5(r: &[u8]) -> Got {
    nova(r, 3, pct)
}

/// Each bud's link (3: on; in its case it says 0 %) and %: the lowest.
fn buds(r: &[u8]) -> Got {
    if r[0] != 0xB0 {
        return None;
    }
    [(r[3], r[5]), (r[4], r[6])].iter().filter(|b| b.0 == 3).map(|b| b.1).min().map_or(OFF, |p| pct(p, false))
}

/// Aerox 3, 5 and 9, Prime, Prime Mini: the receiver's, and the mouse's on its cable.
const AEROX: &[u16] = &[
    0x1838, 0x183A, 0x1878, 0x187A, 0x1890, 0x1892, 0x1852, 0x1854, 0x185C, 0x185E, 0x1860, 0x1862, 0x1858, 0x185A, 0x1874, 0x1876, 0x1840, 0x1842, 0x1848, 0x184A,
];

fn aerox(io: &Io, d: &Dev) -> Got {
    let wired = matches!(d.pid, 0x183A | 0x187A | 0x1892 | 0x1854 | 0x185E | 0x1862 | 0x185A | 0x1876 | 0x1842 | 0x184A);
    let cmd = if wired { 0x92 } else { 0xD2 };
    let gen2 = matches!(d.pid, 0x1890 | 0x1892);
    // The receiver only answers the last request: one of SteelSeries GG's may have replaced this.
    (0..4).find_map(|_| io.ask(&[0, cmd], 250, |r| aerox_bat(r, cmd, gen2)))
}

/// 40 FF: the receiver doesn't reach the mouse (off, asleep). Gen 2: on battery, charging or
/// charged (0 to 2), then %, FF for a minute after the cable goes in or out.
fn aerox_bat(r: &[u8], cmd: u8, gen2: bool) -> Got {
    if r[..2] == [0x40, 0xFF] {
        return OFF;
    }
    if r[0] != cmd {
        return None;
    }
    match (gen2, r[1], r[2]) {
        (false, b, _) => gauge(b),
        (true, 0..=2, 0xFF) => OFF,
        (true, 0..=2, p) => pct(p, r[1] != 0),
        _ => None,
    }
}

/// Steps of 5 %, from 1; bit 7: charging.
fn gauge(b: u8) -> Got {
    match b & 0x7F {
        n @ 1..=21 => pct((n - 1) * 5, b & 0x80 != 0),
        _ => OFF,
    }
}

/// %, a byte unused, charging (the Rival 3 Wireless Gen 2 answers only the first two).
fn rival(io: &Io, d: &Dev) -> Got {
    io.ask(&[0, 0xAA, 1], 300, |r| pct(r[0], d.pid != 0x1872 && r[2] != 0))
}

/// 92 0, the mouse's %, a flag, the % of the battery in its base.
fn rival_pro(r: &[u8]) -> Got {
    if r[..2] == [0x92, 0] { pct(r[2], false) } else { None }
}

/// 0 (no report id), 12, the level as [`gauge`]'s.
fn apex(r: &[u8]) -> Got {
    if r[..2] == [0, 0x12] { gauge(r[2]) } else { None }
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

    /// Answers owners recorded, but for those said to be made up.
    #[test]
    fn headsets() {
        assert_eq!(arctis9(&r(&[0xAA, 1, 1, 0x77, 0, 0, 0, 0, 0xEE])), b(35, false));
        assert_eq!((arctis9(&r(&[0xAA, 3, 1, 0x9C])), arctis9(&r(&[0x55]))), (OFF, OFF));
        // Made up from the documented layouts.
        assert_eq!((arctis1(&r(&[6, 0x12, 3, 80])), arctis1(&r(&[6, 0x12, 1, 80])), arctis1(&r(&[6, 0x14, 3]))), (b(80, false), OFF, None));
        assert_eq!(nova_pro(&r(&[6, 0xB0, 0, 0, 0, 0, 4, 8, 0, 0, 0, 0, 0, 0, 8, 2])), b(50, true));
        // Nova Pro Omni; Nova Elite on, and off.
        assert_eq!(nova_elite(&r(&[1, 0xB0, 0, 2, 1, 0, 0x11, 0x64, 8, 1, 2, 1, 2, 0, 8, 8, 3])), b(17, false));
        assert_eq!(nova_elite(&r(&[1, 0xB0, 0, 0, 4, 1, 0x2D, 0, 9, 1, 0, 1, 5, 0, 8, 8, 3])), b(45, false));
        assert_eq!(nova_elite(&r(&[1, 0xB0, 0, 0, 1, 0, 0, 0, 9, 1, 0, 1, 5, 0, 4, 1, 3])), OFF);
        // 7P+, Nova 4 charging, and a % where steps are expected (made up).
        assert_eq!((nova_steps(&r(&[0xB0, 3, 2, 3])), nova_steps(&r(&[0xB0, 3, 4, 1, 0x31, 0x2E]))), (b(50, false), b(100, true)));
        assert_eq!((nova_steps(&r(&[0xB0, 3, 76, 3])), nova_steps(&r(&[0xB0, 2, 3, 0]))), (b(76, false), OFF));
        assert_eq!(nova_7(&r(&[0xB0, 3, 0x64, 3, 0x63, 0x64, 0, 0, 1])), b(100, false));
        // Nova 3P.
        assert_eq!((nova_5(&r(&[0xB0, 3, 0, 27])), nova_5(&r(&[0xB0, 3, 0, 64, 1])), nova_5(&r(&[0xB0, 2, 0, 64]))), (b(27, false), b(64, true), OFF));
        // GameBuds X, then both in their case (made up).
        assert_eq!((buds(&r(&[0xB0, 1, 1, 3, 3, 0x0C, 0x56, 0x0A])), buds(&r(&[0xB0, 1, 1, 2, 2]))), (b(12, false), OFF));
    }

    #[test]
    fn mice_and_keyboards() {
        let old = |a: &[u8]| aerox_bat(&r(a), a[0], false);
        assert_eq!((old(&[0xD2, 0x0A]), old(&[0x92, 0x8B]), old(&[0xD2, 0])), (b(45, false), b(50, true), OFF));
        // Aerox 3 Wireless Gen 2.
        let new = |a: &[u8]| aerox_bat(&r(a), 0xD2, true);
        assert_eq!((new(&[0xD2, 0, 0x61]), new(&[0xD2, 0, 0xFF]), new(&[0x40, 0xFF]), new(&[0x11])), (b(97, false), OFF, OFF, None));
        assert_eq!(aerox_bat(&r(&[0x92, 2, 0x64]), 0x92, true), b(100, true));
        // Apex Pro Mini Wireless, then after another event.
        assert_eq!((apex(&r(&[0, 0x12, 0x13])), apex(&r(&[0, 0x12, 0x91])), apex(&r(&[0, 0xBC]))), (b(90, false), b(80, true), None));
    }

    /// All of these have FFC0:0001 on interface 3.
    #[test]
    fn who_is_who() {
        let is = |pid: u16| {
            let c = Coll { inst: "HID\\VID_1038&MI_03\\1".into(), page: 0xFFC0, usage: 1, in_len: 65, out_len: 65, ..Default::default() };
            kind(&Dev { usb: String::new(), vid: 0x1038, pid, name: String::new(), colls: vec![c] })
        };
        // An Aerox 3 Wireless, a Nova 5, and a wired Rival 3: not asked.
        assert_eq!((is(0x1838), is(0x2232), is(0x1824)), (Some(Mouse), Some(Audio), None));
    }
}
