//! Royal Kludge, as its web driver (drive.rkgaming.com) and its Windows one ask: the mice's
//! "getBasics" frame, the M30 / MO1 / MO3 receiver, the MG6 Pro, and the keyboards on their cable.
//! Its keyboards' receivers are BY's (`by`), or SONiX's (`sonix`).
use super::*;

/// Royal Kludge mice that answer the getBasics frame: their USB ids (the receiver, the cable). The
/// K3's receiver is the MG5's too. Only the M3 has been tried.
pub(in crate::sources) const RK: &[(u16, u16, &str, BtKind)] = &[
    (0x372E, 0x1019, "RK M3", BtKind::Mouse),
    (0x372E, 0x102A, "RK M3", BtKind::Mouse),
    (0x372E, 0x103F, "RK K3 / MG5", BtKind::Mouse),
    (0x372E, 0x1045, "RK K3", BtKind::Mouse),
    (0x372E, 0x1073, "RK MG5", BtKind::Mouse),
];

/// Keyboards on their cable whose feature report is 6, then 9: the ids both of RK's drivers list
/// (the web one tells the report, the Windows one that they have a battery).
const CABLE_6: &[u16] = &[
    0x014A, 0x019F, 0x01E5, 0x01F7, 0x01FC, 0x01FD, 0x01FE, 0x0201, 0x0202, 0x0203, 0x0218, 0x0227, 0x0228, 0x022C, 0x022D, 0x022E, 0x0245, 0x0249, 0x024A, 0x024B, 0x0258, 0x026E, 0x02AC, 0x02C2,
    0x02EB, 0x02EC, 0x02ED, 0x02F0, 0x02F1, 0x02F2, 0x02F4, 0x0302, 0x0303, 0x0304, 0x030D,
];
const CABLE_9: &[u16] = &[
    0x0163, 0x0187, 0x0193, 0x01A2, 0x01AC, 0x01AF, 0x01B8, 0x01CB, 0x01D6, 0x01F5, 0x01FB, 0x0207, 0x020C, 0x020F, 0x0210, 0x0211, 0x0215, 0x0216, 0x021E, 0x0221, 0x0222, 0x0223, 0x0224, 0x0225,
    0x022B, 0x022F, 0x0230, 0x023B, 0x023F, 0x0240, 0x0241, 0x025A, 0x025E, 0x025F, 0x0263, 0x0264, 0x0265, 0x0266, 0x026B, 0x0272, 0x0273, 0x0274, 0x0275, 0x0276, 0x0298, 0x029A, 0x02A0, 0x02B0,
    0x02B1, 0x02B8, 0x02BA, 0x02C0, 0x02C3, 0x02D1, 0x02DA, 0x02DB, 0x02E5, 0x02E6, 0x02F6,
];

pub(super) const FAMS: &[Fam] = &[
    fam(0x258A, CABLE_6, by::cable_c, Keyboard, |io, _| by::cable(io, 6)),
    fam(0x258A, CABLE_9, by::cable_c, Keyboard, |io, _| by::cable(io, 9)),
    // The receiver of the M30, MO1 and MO3 (on their cables the driver asks nothing).
    fam(0x258A, &[0x0138], |c| c.is(0xFF00, 1) && c.feat_len == 520, Mouse, mo),
    // MG6 Pro: its receivers, its cables.
    fam(0x2E3C, &[0x00A6, 0x00E6], |c| lay(c, 0xFF00, 1, 65, 65), Mouse, mg6),
    fam(0x2E3C, &[0x00A5, 0x00E5], |c| lay(c, 0xFFF2, 1, 65, 65), Mouse, mg6),
];

/// The getBasics answer of an RK device on its vendor collection: report 3, the checksum (of all
/// that follows it), 0x50, no payload, sequence 2, command 0x4F 0x81. The reply's byte 6 is the
/// percentage, bit 7 charging. The receiver asks the device over the air: a read too early still
/// has what was there before.
pub(in crate::sources) fn rk(c: &Coll) -> Option<Bat> {
    let io = Io::open(c)?;
    io.set(&rk_query())?;
    [200, 100, 100].iter().find_map(|&wait| {
        sleep(Duration::from_millis(wait));
        rk_parse(&io.get(3)?)
    })
}

fn rk_query() -> [u8; 64] {
    let mut q = [0u8; 64];
    q[..7].copy_from_slice(&[3, 0, 0x50, 0, 2, 0x4F, 0x81]);
    q[1] = q[2..].iter().fold(0u8, |a, &b| a.wrapping_add(b));
    q
}

/// The battery in `r`, when it's the query's answer (status 0, its sequence echoed).
fn rk_parse(r: &[u8]) -> Option<Bat> {
    let ok = r[0] == 3 && r[1] == 0x50 && r[2] == 0 && r[4] == 2 && r[5] == 1;
    Some((r[6] & 0x7F, r[6] & 0x80 != 0, false)).filter(|b| ok && b.0 <= 100)
}

/// M30, MO1, MO3: report 9, the checksum of what follows, command 9, one byte of payload.
fn mo(io: &Io, _: &Dev) -> Got {
    io.set(&[9, 0x0C, 9, 1, 1, 0, 1])?;
    (0..3).find_map(|_| {
        ms(50);
        mo_parse(&io.get(9)?)
    })
}

/// 255 in the level's place is charging, without a level: the driver shows 100.
fn mo_parse(r: &[u8]) -> Got {
    match (r[0], r[2], r[8]) {
        (9, 9, 255) => Some(Some((100, true, true))),
        (9, 9, p @ 1..=100) => pct(p, false),
        _ => None,
    }
}

/// MG6 Pro: message 1 (to the mouse), system 1, battery 2, a read. The receiver answers for a mouse
/// that doesn't, sometimes only the first time.
fn mg6(io: &Io, _: &Dev) -> Got {
    let mut got = None;
    for _ in 0..3 {
        got = io.ask(&[0, 1, 1, 2, 1], 400, mg6_parse).or(got);
        if matches!(got, Some(Some(_))) {
            break;
        }
        ms(100);
    }
    got
}

/// Byte 3's bit 4: the mouse answered; then its voltage (mV), its % and, at 10, the cable.
fn mg6_parse(r: &[u8]) -> Got {
    match (r[0] & 0x1F, r[1] & 0x0F, r[2]) {
        (1, 1, 2) if r[3] & 0x10 == 0 => OFF,
        (1, 1, 2) if r[7] == 0 => pct(r[6], r[10] != 0),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers() {
        assert_eq!(rk_query()[..8], [3, 0x22, 0x50, 0, 2, 0x4F, 0x81, 0]);
        // A reply read from an RK M3: 53 %, not charging.
        let mut r = [0u8; 64];
        r[..12].copy_from_slice(&[3, 0x50, 0, 0x0B, 2, 1, 0x35, 0x21, 7, 1, 0x30, 0x75]);
        assert_eq!(rk_parse(&r), Some((53, false, false)));
        r[6] = 0x80 | 90;
        assert_eq!(rk_parse(&r), Some((90, true, false)));
        r[5] = 0; // not an answer
        assert_eq!(rk_parse(&r), None);
    }

    /// The layouts the web driver reads (no capture).
    #[test]
    fn others() {
        assert_eq!(mo_parse(&[9, 0, 9, 1, 1, 0, 1, 0, 64]), Some(Some((64, false, false))));
        assert_eq!(mo_parse(&[9, 0, 9, 1, 1, 0, 1, 0, 255]), Some(Some((100, true, true))));
        assert_eq!(mo_parse(&[9, 0x0C, 9, 1, 1, 0, 1, 0, 0]), None); // the request read back
        assert_eq!(mg6_parse(&[1, 1, 2, 0x11, 0xA0, 0x0F, 80, 0, 0, 0, 1]), Some(Some((80, true, false))));
        assert_eq!(mg6_parse(&[1, 1, 2, 1, 0, 0, 0, 0, 0, 0, 0]), OFF);
        assert_eq!(mg6_parse(&[1, 2, 2, 0x11, 0, 0, 80, 0, 0, 0, 0]), None);
    }
}
