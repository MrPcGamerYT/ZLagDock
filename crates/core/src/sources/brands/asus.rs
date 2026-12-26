//! ASUS ROG, TUF, TX and ProArt: mice, keyboards, headsets and controllers. All but two old
//! headsets answer `12` and a command of their kind, as ASUS's web driver (gearlink.asus.com) asks
//! it; most ids, names and bytes here are the driver's own. Bytes are counted from the report id,
//! 0 on a collection without them.
use super::*;
use std::ops::Range;

/// A mouse or keyboard: product id, name, keyboard, its level's byte and what it's multiplied by
/// (an older gauge of 4 steps). A model's id on its cable and on its receiver have the same name:
/// plugged in, it's one device.
type Model = (u16, &'static str, bool, u8, u8);

const ROG: &[Model] = &[
    (0x1A85, "ROG Azoth", true, 6, 1),
    (0x1A83, "ROG Azoth", true, 6, 1),
    (0x1DA0, "ROG Azoth II", true, 6, 1),
    (0x1D9E, "ROG Azoth II", true, 6, 1),
    (0x1C12, "ROG Azoth 96 HE", true, 6, 1),
    (0x1C10, "ROG Azoth 96 HE", true, 6, 1),
    (0x1B42, "ROG Azoth Extreme", true, 6, 1),
    (0x1B3F, "ROG Azoth Extreme", true, 6, 1),
    (0x1DA4, "ROG Azoth Extreme Edition 20", true, 6, 1),
    (0x1DA2, "ROG Azoth Extreme Edition 20", true, 6, 1),
    (0x1CF1, "ROG Azoth Extreme SE", true, 6, 1),
    (0x1CEF, "ROG Azoth Extreme SE", true, 6, 1),
    (0x1C25, "ROG Azoth X", true, 6, 1),
    (0x1C24, "ROG Azoth X", true, 6, 1),
    (0x196B, "ROG Claymore II", true, 6, 1),
    (0x1C31, "ROG Falcata", true, 6, 1),
    (0x1C2F, "ROG Falcata", true, 6, 1),
    (0x193E, "ROG Falchion", true, 11, 1),
    (0x193C, "ROG Falchion", true, 11, 1),
    (0x1DF1, "ROG Falchion Ace HE Wireless", true, 6, 1),
    (0x1DEF, "ROG Falchion Ace HE Wireless", true, 6, 1),
    (0x1E3D, "ROG Falchion Ace HE Wireless", true, 6, 1),
    (0x1E3B, "ROG Falchion Ace HE Wireless", true, 6, 1),
    (0x1E05, "ROG Falchion Ace TKL HE Wireless", true, 6, 1),
    (0x1E03, "ROG Falchion Ace TKL HE Wireless", true, 6, 1),
    (0x1E41, "ROG Falchion Ace TKL HE Wireless", true, 6, 1),
    (0x1E3F, "ROG Falchion Ace TKL HE Wireless", true, 6, 1),
    (0x1B06, "ROG Falchion RX Low Profile", true, 11, 1),
    (0x1B04, "ROG Falchion RX Low Profile", true, 11, 1),
    (0x1CEA, "ROG Strix Morph 96 Wireless", true, 6, 1),
    (0x1CE8, "ROG Strix Morph 96 Wireless", true, 6, 1),
    (0x1E5D, "ROG Strix Morph 96 Wireless PBZ", true, 6, 1),
    (0x1E5B, "ROG Strix Morph 96 Wireless PBZ", true, 6, 1),
    (0x1E0C, "ROG Strix Morph 96 X Wireless", true, 6, 1),
    (0x1E0A, "ROG Strix Morph 96 X Wireless", true, 6, 1),
    (0x19F8, "ROG Strix Scope NX Wireless Deluxe", true, 6, 1),
    (0x1A07, "ROG Strix Scope RX TKL", true, 6, 1),
    (0x1AB0, "ROG Strix Scope II 96", true, 6, 1),
    (0x1AAE, "ROG Strix Scope II 96", true, 6, 1),
    (0x1B7A, "ROG Strix Scope II 96 RX", true, 6, 1),
    (0x1B78, "ROG Strix Scope II 96 RX", true, 6, 1),
    (0x1D6A, "ASUS TX75 Analog", true, 6, 1),
    (0x1D68, "ASUS TX75 Analog", true, 6, 1),
    (0x1D47, "ProArt Keyboard KD300", true, 6, 1),
    (0x1D45, "ProArt Keyboard KD300", true, 6, 1),
    (0x18E5, "ROG Chakram", false, 5, 25),
    (0x18E3, "ROG Chakram", false, 5, 25),
    (0x1A1A, "ROG Chakram X", false, 5, 1),
    (0x1A18, "ROG Chakram X", false, 5, 1),
    (0x1DC2, "ROG Chakram II", false, 5, 1),
    (0x1DC0, "ROG Chakram II", false, 5, 1),
    (0x18A0, "ROG Gladius II Wireless", false, 5, 25),
    (0x197F, "ROG Gladius III Wireless", false, 5, 1),
    (0x197D, "ROG Gladius III Wireless", false, 5, 1),
    (0x1A72, "ROG Gladius III Aimpoint", false, 5, 1),
    (0x1A70, "ROG Gladius III Aimpoint", false, 5, 1),
    (0x1B0C, "ROG Gladius III Aimpoint EVA-02", false, 5, 1),
    (0x1B0A, "ROG Gladius III Aimpoint EVA-02", false, 5, 1),
    (0x1DBF, "ROG Gladius IV Ace", false, 5, 1),
    (0x1DB0, "ROG Gladius IV Ace", false, 5, 1),
    (0x1E4F, "ROG Gladius IV Ace Max", false, 5, 1),
    (0x1E4E, "ROG Gladius IV Ace Max", false, 5, 1),
    (0x1A94, "ROG Harpe Ace", false, 5, 1),
    (0x1A92, "ROG Harpe Ace", false, 5, 1),
    (0x1B68, "ROG Harpe Ace Extreme", false, 5, 1),
    (0x1B69, "ROG Harpe Ace Extreme", false, 5, 1),
    (0x1B67, "ROG Harpe Ace Extreme", false, 5, 1),
    (0x1B65, "ROG Harpe Ace Mini", false, 5, 1),
    (0x1B63, "ROG Harpe Ace Mini", false, 5, 1),
    (0x1C6B, "ROG Harpe II Ace", false, 5, 1),
    (0x1C69, "ROG Harpe II Ace", false, 5, 1),
    (0x1E4B, "ROG Harpe II Ace PBZ", false, 5, 1),
    (0x1E4A, "ROG Harpe II Ace PBZ", false, 5, 1),
    (0x1E32, "ROG Harpe II Ace Mini", false, 5, 1),
    (0x1E2F, "ROG Harpe II Ace Mini", false, 5, 1),
    (0x1E52, "ROG Harpe II Ace Mini Demon1 Edition", false, 5, 1),
    (0x1E51, "ROG Harpe II Ace Mini Demon1 Edition", false, 5, 1),
    (0x1D7C, "ROG Harpe II Extreme Edition 20", false, 5, 1),
    (0x1D7A, "ROG Harpe II Extreme Edition 20", false, 5, 1),
    (0x1960, "ROG Keris Wireless", false, 5, 25),
    (0x195E, "ROG Keris Wireless", false, 5, 25),
    (0x1A59, "ROG Keris Wireless EVA", false, 5, 25),
    (0x1A57, "ROG Keris Wireless EVA", false, 5, 25),
    (0x1A68, "ROG Keris Wireless Aimpoint", false, 5, 1),
    (0x1A6A, "ROG Keris Wireless Aimpoint", false, 5, 1),
    (0x1A66, "ROG Keris Wireless Aimpoint", false, 5, 1),
    (0x1B1A, "ROG Keris II Ace", false, 5, 1),
    (0x1B18, "ROG Keris II Ace", false, 5, 1),
    (0x1B16, "ROG Keris II Ace", false, 5, 1),
    (0x1C0E, "ROG Keris II Origin", false, 5, 1),
    (0x1C0C, "ROG Keris II Origin", false, 5, 1),
    (0x1D4E, "ROG Keris II Origin KJP", false, 5, 1),
    (0x1D4C, "ROG Keris II Origin KJP", false, 5, 1),
    (0x1908, "ROG Pugio II", false, 5, 25),
    (0x1906, "ROG Pugio II", false, 5, 25),
    (0x1979, "ROG Spatha X", false, 5, 1),
    (0x1977, "ROG Spatha X", false, 5, 1),
    (0x1DE0, "ROG Spatha X 65K", false, 5, 1),
    (0x1DDE, "ROG Spatha X 65K", false, 5, 1),
    (0x18B4, "ROG Strix Carry", false, 7, 25),
    (0x1949, "ROG Strix Impact II Wireless", false, 5, 25),
    (0x1947, "ROG Strix Impact II Wireless", false, 5, 25),
    (0x1AD7, "ROG Strix Impact III Wireless", false, 5, 1),
    (0x19F4, "TUF Gaming M4 Wireless", false, 5, 1),
    (0x1A8D, "TX Gaming Mouse", false, 5, 1),
    (0x1AF5, "TX Gaming Mouse Mini", false, 5, 1),
    (0x1AF3, "TX Gaming Mouse Mini", false, 5, 1),
    (0x1C5A, "TX Gaming Mouse Mini Miku", false, 5, 1),
    (0x1C57, "TUF Gaming Mini", false, 5, 1),
    (0x1C56, "TUF Gaming Mini", false, 5, 1),
    (0x1A24, "ProArt Mouse MD200", false, 5, 1),
    (0x1CD3, "ProArt Mouse MD301", false, 5, 1),
    (0x1CD5, "ProArt Mouse MD301", false, 5, 1),
];

/// The headsets and controllers whose collections don't say what they are.
pub(super) fn kind(pid: u16) -> Option<BtKind> {
    match pid {
        0x1B82 | 0x1B84 | 0x1E1B | 0x1E1D | 0x1AFA | 0x1D41 | 0x1E6B | 0x1AD3 | 0x1CAC | 0x1D18 | 0x1DE5 | 0x1A31 | 0x18D6 | 0x194F | 0x1963 => Some(Audio),
        0x1C91 | 0x1C92 | 0x1C64 | 0x1C65 => Some(Gamepad),
        _ => None,
    }
}

/// What `d` is or has behind it. None: it doesn't answer.
pub(super) fn rog(d: &Dev) -> Option<Vec<Hit>> {
    let one = |name: Option<&str>, kind: BtKind, bat: Option<Bat>| vec![Hit { slot: 0, name: name.map(Into::into), kind: Some(kind), bat }];
    let bat = match d.pid {
        // The Omni receiver, the SpeedNova 8K one and the one without a name of its own.
        0x1ACE | 0x1AD0 | 0x1D54 => return receiver(d),
        // Pelta (two generations), Delta II, its KJP and PBZ editions.
        0x1B82 | 0x1B84 | 0x1E1B | 0x1E1D | 0x1AFA | 0x1D41 | 0x1E6B => headset(d, 0xCC, 7, 6..7, 8, 1),
        // Cetra True Wireless SpeedNova: left, right (and its case, left out).
        0x1AD3 => headset(d, 0xCC, 7, 6..8, 8, 3),
        // Cetra Open Wireless, Cetra True Wireless II OLED: the same, a byte before.
        0x1CAC | 0x1D18 => headset(d, 0xCC, 0x12, 5..7, 0x11, 3),
        // Delta II X.
        0x1DE5 => headset(d, 0xCC, 0x12, 5..6, 0x11, 1),
        // Delta S Wireless: it never says that it charges.
        0x1A31 => headset(d, 0, 7, 6..7, 0, 0),
        // Strix Go 2.4 and its Electro Punk edition.
        0x18D6 | 0x194F => {
            let c = d.colls.iter().find(|c| c.iface() == 3 && c.is(0xFF00, 1) && c.feat_len > 12)?;
            feature(c, &[0xFF, 8, 0, 0xFD, 4, 0x12, 0xF1, 3, 0x52, 1], strix_go)
        }
        // TUF Gaming H3 Wireless.
        0x1963 => {
            let c = d.colls.iter().find(|c| c.iface() == 3 && c.feat_len >= 64)?;
            feature(c, &[0xFF, 7, 0, 0xFD, 4, 0x0C, 0xF1, 2, 1], tuf_h3)
        }
        // Raikiri II (Xbox Wireless) and Raikiri II Pro PC, on their receiver and their cable.
        p @ (0x1C92 | 0x1C91 | 0x1C65 | 0x1C64) => {
            let bat = d.colls.iter().filter(|c| c.is(0xFF03, 1) && c.out_len >= 12).find_map(|c| {
                let io = Io::open(c)?;
                [0xB0, 0].into_iter().find_map(|id| ask(&io, id, 4, 600))
            })?;
            let name = if p > 0x1C90 { "ROG Raikiri II" } else { "ROG Raikiri II Pro" };
            return Some(one(Some(name), Gamepad, bat.and_then(|r| rog_bat(&r, false, 5, 1))));
        }
        p => {
            let &m = ROG.iter().find(|m| m.0 == p)?;
            let mut colls: Vec<&Coll> = d.colls.iter().filter(|c| vendor(c, 12)).collect();
            // A mouse's own page and a keyboard's first; the older ones have others.
            colls.sort_by_key(|c| !c.is(page(m.2), 1));
            // The receivers since 2025 are as the Omni with the model's own id, some with its
            // report ids (Windows refuses one the collection doesn't have: nothing is sent).
            let both = [0, channel(m.2)];
            let ids = if p < 0x1D00 { &both[..1] } else { &both[..] };
            let bat = colls.into_iter().find_map(|c| ids.iter().find_map(|&id| level(c, id, m)))?;
            return Some(one(Some(m.1), if m.2 { Keyboard } else { Mouse }, bat));
        }
    };
    Some(one(None, Audio, bat?))
}

/// The page of a keyboard's or a mouse's collection.
fn page(kb: bool) -> u16 {
    if kb { 0xFF00 } else { 0xFF01 }
}

/// The report id a receiver for several devices reaches its keyboard or its mouse on.
fn channel(kb: bool) -> u8 {
    if kb { 2 } else { 3 }
}

/// `12 sub` on report `id`, and its answer. Some(None): FF AA or nothing but zeros, the device is
/// asleep or off.
fn ask(io: &Io, id: u8, sub: u8, wait: u32) -> Option<Option<Vec<u8>>> {
    io.ask(&[id, 0x12, sub], wait, |r| {
        let r = if id == 0 { [&[0][..], r].concat() } else { r.to_vec() };
        let asleep = r[1..3] == [0xFF, 0xAA] || r[5..7] == [0xFF, 0xAA] || r[1..16].iter().all(|&b| b == 0);
        (r[0] == id && (asleep || r[1..3] == [0x12, sub])).then(|| (!asleep).then_some(r))
    })
}

/// A mouse's or keyboard's battery. A mouse that wakes up refuses the first request: it's asked
/// once more.
fn level(c: &Coll, id: u8, (_, _, kb, at, times): Model) -> Got {
    let io = Io::open(c)?;
    let sub = if kb { 1 } else { 7 };
    let mut r = ask(&io, id, sub, 600)?;
    if r.is_none() && !kb {
        ms(40);
        r = ask(&io, id, sub, 600).flatten();
    }
    Some(r.and_then(|r| rog_bat(&r, kb, at, times)))
}

/// A keyboard's charging is byte 9, a mouse's and a controller's 10; the Strix Carry (byte 7) runs
/// on AA cells. A level of 0: asleep.
fn rog_bat(r: &[u8], kb: bool, at: u8, times: u8) -> Option<Bat> {
    let p = r[usize::from(at)].saturating_mul(times);
    let charging = if kb { r[9] == 1 } else { r[10] != 0 && at != 7 };
    (1..=100).contains(&p).then_some((p, charging, times > 1))
}

/// The keyboard and the mouse on a receiver for several devices: it lists their ids and channels,
/// also of models newer than this table.
fn receiver(d: &Dev) -> Option<Vec<Hit>> {
    let on = |page: u16| d.colls.iter().filter(move |c| c.is(page, 1) && c.out_len >= 12);
    let list = on(0xFF02).find_map(|c| Io::open(c)?.ask(&[1, 0xA0, 0], 600, |r| (r[..3] == [1, 0xA0, 0]).then(|| paired(r))))?;
    let hit = |((pid, id), slot): ((u16, u8), u8)| {
        let kb = [true, false].into_iter().find(|&kb| channel(kb) == id)?;
        let new = if kb { (pid, "ROG Keyboard", true, 6, 1) } else { (pid, "ROG Mouse", false, 5, 1) };
        let m = ROG.iter().find(|m| m.0 == pid && m.2 == kb).copied().unwrap_or(new);
        let bat = on(page(kb)).find_map(|c| level(c, id, m))?;
        Some(Hit { slot, name: Some(m.1.into()), kind: Some(if kb { Keyboard } else { Mouse }), bat })
    };
    Some(list.into_iter().zip(1..).filter_map(hit).collect())
}

/// A receiver's list: how many (bytes 3 and 4), then 4 bytes each: product id, the report id it's
/// asked on and the one of its events.
fn paired(r: &[u8]) -> Vec<(u16, u8)> {
    let n = u16::from_le_bytes([r[3], r[4]]);
    r[5..].chunks_exact(4).take(n.into()).map(|e| (u16::from_le_bytes([e[0], e[1]]), e[2])).collect()
}

/// A headset asked `sub`, its level in the bytes `at` (two earbuds: the lower one of those it
/// tells); asked `charge`, byte 5 has a bit of `sides` per side charging (0: it doesn't say).
fn headset(d: &Dev, id: u8, sub: u8, at: Range<usize>, charge: u8, sides: u8) -> Got {
    d.colls.iter().filter(|c| c.is(0xFF00, 1) && c.out_len >= 8).find_map(|c| {
        let io = Io::open(c)?;
        // One that has just turned on takes its time.
        let Some(p) = ask(&io, id, sub, 1200)?.and_then(|r| lowest(&r[at.clone()])) else { return OFF };
        let charging = sides != 0 && matches!(ask(&io, id, charge, 600), Some(Some(r)) if r[5] & sides != 0);
        Some(Some((p, charging, false)))
    })
}

/// The lowest level told: 0 and those over 100 (0xFE) aren't known yet.
fn lowest(levels: &[u8]) -> Option<u8> {
    levels.iter().copied().filter(|p| (1..=100).contains(p)).min()
}

/// An older headset, on feature report FF: `q`, then its answer. Until the headset's comes, the
/// receiver gives back an older one (`read`: None): asked again, and then it's off.
fn feature(c: &Coll, q: &[u8], read: fn(&[u8]) -> Option<Bat>) -> Got {
    let io = Io::open(c)?;
    for _ in 0..4 {
        io.set(q)?;
        ms(40);
        if let Some(b) = read(&io.get(0xFF)?) {
            return Some(Some(b));
        }
    }
    OFF
}

/// The Strix Go 2.4's voltage as Armoury Crate's 4 steps, which are others while charging.
fn strix_go(r: &[u8]) -> Option<Bat> {
    if (r[1], r[3], r[8]) != (0x1B, 0xFE, 1) {
        return None;
    }
    let (mv, charging) = (u16::from_le_bytes([r[11], r[12]]), (1..=4).contains(&r[10]));
    let tops: [u16; 3] = if charging { [3970, 4060, 4110] } else { [3670, 3760, 3930] };
    let step = tops.iter().filter(|&&t| mv > t).count() as u8;
    Some((25 + 25 * step, charging, true))
}

/// The TUF H3 Wireless's voltage in the same 4 steps.
fn tuf_h3(r: &[u8]) -> Option<Bat> {
    let mv = u16::from_le_bytes([r[11], r[12]]);
    (r[1] == 0x12 && (3000..=4500).contains(&mv)).then(|| (volt_pct(mv).max(1).div_ceil(25) * 25, r[9] == 5, true))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A report as `Io` hands it over: 64 bytes at least.
    fn rep(b: &[u8]) -> Vec<u8> {
        let mut r = b.to_vec();
        r.resize(64, 0);
        r
    }

    /// Answers of a mouse and keyboards of their own, and of ones on an Omni and a SpeedNova
    /// receiver.
    #[test]
    fn levels() {
        let mouse = |b: &[u8]| rog_bat(&rep(b), false, 5, 1);
        let kb = |b: &[u8], at| rog_bat(&rep(b), true, at, 1);
        // Harpe Ace, charging and not; Harpe II Ace; Keris II Origin.
        assert_eq!(mouse(&[0, 0x12, 7, 0, 0, 0x48, 3, 0x0A, 0x67, 0x10, 1]), Some((72, true, false)));
        assert_eq!(mouse(&[0, 0x12, 7, 0, 0, 0x48, 3, 0x0A, 0x75, 0x0F]), Some((72, false, false)));
        assert_eq!(mouse(&[3, 0x12, 7, 0, 0, 0x50, 2, 0x14, 0xD8, 0x0F, 0, 0, 1]), Some((80, false, false)));
        assert_eq!(mouse(&[3, 0x12, 7, 0, 0, 0x13, 2, 0x14, 0x84, 0x0E]), Some((19, false, false)));
        // Claymore II; Azoth 96 HE; Falchion RX Low Profile on its receiver and its cable.
        assert_eq!(kb(&[0, 0x12, 1, 0, 0, 0, 0x2D, 2, 1, 0, 0x19, 0x2D, 0xA9, 0x0E], 6), Some((45, false, false)));
        assert_eq!(kb(&[2, 0x12, 1, 0, 0, 0, 0x24, 2, 1, 0, 0x14, 0x24], 6), Some((36, false, false)));
        assert_eq!(kb(&[2, 0x12, 1, 0, 0, 0, 0x34, 2, 1, 0, 0x14, 0x34, 0xFF, 0x0E], 11), Some((52, false, false)));
        assert_eq!(kb(&[0, 0x12, 1, 0, 0, 0, 0x34, 2, 1, 1, 0x14, 0x34, 0x84, 0x0F], 11), Some((52, true, false)));
        // Gladius II Wireless, 4 steps; one that says 0.
        assert_eq!(rog_bat(&rep(&[0, 0x12, 7, 0, 0, 4]), false, 5, 25), Some((100, false, true)));
        assert_eq!(mouse(&[0, 0x12, 7]), None);
    }

    /// An Omni receiver's list with a keyboard and a mouse, a SpeedNova's with a keyboard.
    #[test]
    fn receivers() {
        assert_eq!(paired(&rep(&[1, 0xA0, 0, 2, 0, 6, 0x1B, 2, 4, 0x65, 0x1B, 3, 5])), [(0x1B06, 2), (0x1B65, 3)]);
        assert_eq!(paired(&rep(&[1, 0xA0, 0, 1, 0, 0x12, 0x1C, 2, 4])), [(0x1C12, 2)]);
        assert!(paired(&rep(&[1, 0xA0, 0])).is_empty());
    }

    /// No id twice.
    #[test]
    fn models() {
        assert!(ROG.iter().enumerate().all(|(i, m)| ROG[..i].iter().all(|n| n.0 != m.0)));
    }

    #[test]
    fn headsets() {
        // Cetra Open Wireless: left, right; one earbud alone; Delta S Wireless, not known yet.
        let r = rep(&[0xCC, 0x12, 0x12, 0, 0, 0x63, 0x63, 0x56]);
        assert_eq!((lowest(&r[5..7]), lowest(&[0, 40]), lowest(&[0xFE])), (Some(99), Some(40), None));
        // Strix Go 2.4 on battery (3744 mV), charging (3870 mV) and an old answer.
        let go = |b: &[u8]| strix_go(&rep(b));
        assert_eq!(go(&[0xFF, 0x1B, 5, 0xFE, 0x12, 4, 0x1F, 0x14, 1, 3, 5, 0xA0, 0x0E, 0x40]), Some((50, false, true)));
        assert_eq!(go(&[0xFF, 0x1B, 5, 0xFE, 0x12, 4, 0x1F, 0x14, 1, 0x0A, 1, 0x1E, 0x0F]), Some((25, true, true)));
        assert_eq!(go(&[0xFF, 1, 0, 0xFE]), None);
        // TUF H3 Wireless, 3904 mV: 75 % in Armoury Crate.
        assert_eq!(tuf_h3(&rep(&[0xFF, 0x12, 5, 0xFE, 0x0C, 4, 0x1F, 0x0B, 1, 3, 5, 0x40, 0x0F])), Some((75, false, true)));
    }
}
