//! The "BY" keyboards (AULA, MCHOSE, Redragon, Royal Kludge, VGN, LORGAR, Hellyberry): report 0x13 on
//! their receivers, a 520-byte feature report on their cables.
use super::*;

pub(super) const FAMS: &[Fam] = &[
    // Shared by many makers' keyboards.
    receiver(0x3554, &[0xFA08, 0xFA09, 0xFB40], by_c),
    receiver(0x41E4, &[0x2001, 0x2004], by_c),
    receiver(0x05AC, &[0x024F], |c| c.iface() == 1 && by_20(c)),
    // Royal Kludge (0030, 0148, 0150, 01BB, 0233, and the M20 on its cable, 0208), MCHOSE (01BB), LORGAR
    // (01E4), VGN (024F, 027B, 027F).
    receiver(0x258A, &[0x0030, 0x0148, 0x0150, 0x01BB, 0x01E4, 0x0208, 0x0233, 0x024F, 0x027B, 0x027F], by_20),
    receiver(0x3837, &[0x201B], by_20),
    receiver(0x391D, &[0x2A01, 0x2A02], by_20),
    receiver(0x379A, &[0xA002, 0xA006, 0xA009], by_20),
    // VGN's, VXE's and LEOBOG's cables.
    fam(0x258A, &[0x024E, 0x026A, 0x027E], cable_c, Keyboard, |io, _| cable(io, 9)),
    fam(0x258A, &[0x010C], cable_c, Keyboard, |io, _| cable(io, 6)),
    fam(0x391D, &[0x2003, 0x2004, 0x2005, 0x2006], cable_c, Keyboard, |io, _| cable(io, 9)),
];

/// A query starts the keyboard's sleep timer over: not at every refresh.
const fn receiver(vid: u16, pids: &'static [u16], coll: fn(&Coll) -> bool) -> Fam {
    Fam { vid, pids, coll, kind: Keyboard, every: 300, ask: by }
}

fn by_c(c: &Coll) -> bool {
    matches!(c.page, 0xFF02 | 0xFF04) && c.usage == 2 && c.out_len >= 20 && c.in_len >= 20
}

fn by_20(c: &Coll) -> bool {
    lay(c, 0xFF02, 2, 20, 20)
}

pub(super) fn cable_c(c: &Coll) -> bool {
    c.page >= 0xFF00 && c.feat_len == 520
}

/// Report 0x13, the command, 0 or 1, the sum of the rest at the end.
fn by_query(cmd: u8, packets: u8) -> [u8; 20] {
    let mut q = [0u8; 20];
    (q[0], q[1], q[2]) = (0x13, cmd, packets);
    q[19] = sum(&q[..19]);
    q
}

/// The receivers' command 0x4A. A keyboard dozing misses the first one. AULA's software sends 0
/// packets, RK's, MCHOSE's and VGN's 1.
fn by(io: &Io, d: &Dev) -> Got {
    let packets = match d.vid {
        0x3554 | 0x41E4 => [0, 1],
        0x05AC => [1, 0],
        _ => [1, 1],
    };
    let got = packets.iter().find_map(|&p| io.ask(&by_query(0x4A, p), 1300, by_parse));
    if got.is_none() && d.pid == 0xFA09 { k673(io) } else { got }
}

/// The level at 5, the state at 6: its high half, charging. (Some give a fixed level while they
/// charge: 50 on the MCHOSE G98 V2, 17 on the F84.)
fn by_parse(r: &[u8]) -> Got {
    let ok = r[0] == 0x13 && r[1] & 0x7F == 0x4A && (r[19] == sum(&r[..19]) || r[19] == 0) && r[5] > 0;
    if ok { pct(r[5], r[6] & 0xF0 != 0) } else { None }
}

/// Redragon's K673 PRO tells its battery (0x0A, subtype 5) after being asked its model (0x05): only
/// with that model's bytes.
fn k673(io: &Io) -> Got {
    let (mut model, mut bat) = (false, None);
    io.ask(&by_query(5, 1), 2000, |r| k673_parse(r, &mut model, &mut bat))
}

fn k673_parse(r: &[u8], model: &mut bool, bat: &mut Got) -> Got {
    if r[0] == 0x13 && r[19] == sum(&r[..19]) {
        if r[1..4] == [5, 1, 0] && r[5..11] == [3, 0, 0, 0, 0, 0xBA] {
            *model = true;
        } else if r[1..6] == [0x0A, 1, 0, 4, 5] {
            *bat = pct(r[6], r[7] & 0x10 != 0);
        }
    }
    if *model { *bat } else { None }
}

/// The cables' command 0x87, on their feature report `id`.
pub(super) fn cable(io: &Io, id: u8) -> Got {
    io.set(&[id, 0x87, 0, 0, 1, 0, 2, 0])?;
    (0..4).find_map(|_| {
        ms(25);
        cable_parse(id, &io.get(id)?)
    })
}

/// The query echoed, the level at 8, the state at 9: its high half 1, charging.
fn cable_parse(id: u8, r: &[u8]) -> Got {
    if r[..7] == [id, 0x87, 0, 0, 1, 0, 2] && r[8] > 0 { pct(r[8], r[9] >> 4 == 1) } else { None }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(b: &[u8], check: u8) -> [u8; 64] {
        let mut r = [0u8; 64];
        r[..b.len()].copy_from_slice(b);
        r[19] = check;
        r
    }

    /// Captured answers: an AULA F87 Pro on its charger, a full VGN V108, another at 47 %.
    #[test]
    fn receivers() {
        assert_eq!(by_query(0x4A, 1)[19], 0x5E);
        assert_eq!(by_parse(&frame(&[0x13, 0x4A, 1, 0, 2, 0x52, 0x10], 0xC2)), Some(Some((82, true, false))));
        assert_eq!(by_parse(&frame(&[0x13, 0x4A, 1, 0, 2, 0x64, 1], 0xC5)), Some(Some((100, false, false))));
        assert_eq!(by_parse(&frame(&[0x13, 0x4A, 1, 0, 2, 0x2F, 1], 0x90)), Some(Some((47, false, false))));
        assert_eq!(by_parse(&frame(&[0x13, 0x4A, 1], 0x5E)), None); // the request read back
        assert_eq!(by_parse(&frame(&[0x13, 0x4A, 1, 0, 2, 0x2F, 1], 0x91)), None);
    }

    /// Captured from a Redragon K673 PRO; without its model, nothing.
    #[test]
    fn k673s() {
        let push = frame(&[0x13, 0x0A, 1, 0, 4, 5, 0x64, 0x11], 0x9C);
        let mut who = frame(&[0x13, 5, 1, 0, 0x0A, 3, 0, 0, 0, 0, 0xBA], 0);
        who[19] = sum(&who[..19]);
        let (mut model, mut bat) = (false, None);
        assert_eq!(k673_parse(&push, &mut model, &mut bat), None);
        assert_eq!(k673_parse(&who, &mut model, &mut bat), Some(Some((100, true, false))));
    }

    /// Captured from a VGN V98 Pro V3's cable.
    #[test]
    fn cables() {
        let r = [9, 0x87, 0, 0, 1, 0, 2, 0, 0x64, 0x11];
        assert_eq!(cable_parse(9, &r), Some(Some((100, true, false))));
        assert_eq!(cable_parse(6, &r), None);
        assert_eq!(cable_parse(9, &[9, 0x87, 0, 0, 1, 0, 2, 0, 0, 0]), None);
    }
}
