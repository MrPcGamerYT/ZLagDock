//! ATK's and VXE's mice that aren't on Compx's chip (those: `compx`), as ATK HUB asks them.
use super::*;

pub(super) const FAMS: &[Fam] = &[
    fam(0x373B, BIT_AIR, bit_c, Mouse, |io, _| bit(io, 1)),
    fam(0x373B, BIT_CABLE, bit_c, Mouse, |io, _| bit(io, 0)),
    // 8K Nano (Holtek).
    fam(0x373B, &[0x1178, 0x10F0, 0x10F1], |c| c.is(0xFF10, 1) && c.feat_len >= 9 && c.in_len >= 11, Mouse, |io, _| {
        io.set(&[0, 0x82])?;
        io.hear(600, nano)?
    }),
    // X1, F1 and A9 Ultimate Nearlink (Evision): receivers, then cables.
    fam(0x373B, &[0x108C, 0x1179, 0x11B5], |c| lay(c, 0xFFB3, 1, 64, 64), Mouse, |io, _| near(io, 5)),
    fam(0x373B, &[0x108B, 0x1156], |c| lay(c, 0xFFB2, 1, 64, 64), Mouse, |io, _| near(io, 4)),
    // A9 Pro Max: its cable, its receivers.
    fam(0x373B, &[0x1147, 0x1148, 0x1196], |c| c.is(0xFFA0, 2) && c.out_len >= 21 && c.in_len >= 21, Mouse, |io, d| {
        io.ask(&[0x0B, 0x13], 800, |r| hechi(r, d.pid == 0x1147))?
    }),
];

/// NearLink ("BITMOUSE") receivers: they pass the question on to their mouse.
const BIT_AIR: &[u16] = &[
    0x1155, 0x11DC, 0x1216, 0x124F, 0x1290, 0x1291, 0x12AF, 0x12CD, 0x12D1, 0x12EA, 0x12F5, 0x1302, 0x1315, 0x1332, 0x133E, 0x133F, 0x1346, 0x1347, 0x1348, 0x134B, 0x1375,
];

/// NearLink mice on their cable.
const BIT_CABLE: &[u16] = &[
    0x1154, 0x11DB, 0x1211, 0x1213, 0x1214, 0x1215, 0x1222, 0x1223, 0x1224, 0x123A, 0x124C, 0x124D, 0x1251, 0x1263, 0x1264, 0x1268, 0x127B, 0x1287, 0x1288, 0x128F, 0x1299, 0x129A, 0x129E, 0x12A3,
    0x12B1, 0x12CE, 0x12D0, 0x12D2, 0x12D8, 0x12D9, 0x12DC, 0x12DE, 0x12E1, 0x12E3, 0x12EC, 0x12F1, 0x1300, 0x1301, 0x1304, 0x1305, 0x1306, 0x1307, 0x1308, 0x130B, 0x130E, 0x130F, 0x1310, 0x1311,
    0x1312, 0x1314, 0x1324, 0x1325, 0x1326, 0x1331, 0x1337, 0x1338, 0x133C, 0x133D, 0x1343, 0x1344, 0x1345, 0x134C, 0x134D, 0x134E, 0x134F, 0x1350, 0x1357, 0x135A, 0x135B, 0x135C, 0x135D, 0x135E,
    0x1366, 0x1367, 0x1368, 0x1369, 0x1371, 0x1372, 0x1374, 0x1376, 0x137E, 0x1385,
];

fn bit_c(c: &Coll) -> bool {
    lay(c, 0xFF05, 1, 64, 64)
}

/// A NearLink read of value `cmd` from `target` (1: the mouse behind the receiver); byte 1 is the
/// sum of those after it.
fn bit_frame(target: u8, cmd: u8) -> [u8; 64] {
    let mut q = [0u8; 64];
    q[..8].copy_from_slice(&[8, 0, 0x72, 2, 0, target, cmd, 1]);
    q[1] = sum(&q[2..]);
    q
}

/// The value `cmd` in an answer; its byte 2 is FF where the mouse doesn't have it.
fn bit_value(r: &[u8], cmd: u8) -> Option<u8> {
    (r[..2] == [8, 0x72] && r[2] != 0xFF && r[5] == cmd && r[6] == 1).then(|| r[7])
}

/// 7: the level (0, no mouse); 0x0F: on power.
fn bit(io: &Io, target: u8) -> Got {
    let q = |cmd| (0..2).find_map(|_| io.ask(&bit_frame(target, cmd), 500, |r| bit_value(r, cmd)));
    match q(7)? {
        0 => OFF,
        p => pct(p, q(0x0F) == Some(1)),
    }
}

fn nano(r: &[u8]) -> Option<Got> {
    (r[0] == 0x82).then(|| if r[9] == 0 || r[8] & 0x7F == 0 { OFF } else { pct(r[8] & 0x7F, r[8] & 0x80 != 0) })
}

/// Bytes 1 and 2 number the request; report `id` 5 on a receiver, 4 on a cable.
fn near(io: &Io, id: u8) -> Got {
    io.ask(&[id, 1, 0, 0x1A], 600, |r| (r[0] == id && r[3] == 0x1A && r[8] > 0).then(|| pct(r[8], r[9] != 0)))?
}

fn hechi(r: &[u8], cable: bool) -> Option<Got> {
    let ours = r[..2] == [0x0B, 0x13] && r[2] != 0 && r[3] != 0xFF;
    ours.then(|| if !cable && r[20] != 1 || r[18] == 0 { OFF } else { pct(r[18], r[17] == 1) })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A NearLink receiver's and a cable's requests, and the receiver's answers: 45 %, charging.
    #[test]
    fn nearlink() {
        assert_eq!(bit_frame(1, 7)[..8], [8, 0x7D, 0x72, 2, 0, 1, 7, 1]);
        assert_eq!(bit_frame(0, 7)[1], 0x7C);
        let r = |b: [u8; 8], cmd| bit_value(&b, cmd);
        assert_eq!(r([8, 0x72, 0, 5, 0, 7, 1, 0x2D], 7), Some(45));
        assert_eq!(r([8, 0x72, 0, 5, 0, 0x0F, 1, 1], 0x0F), Some(1));
        assert_eq!(r([8, 0x72, 0xFF, 5, 0, 7, 1, 0], 7), None);
        assert!(BIT_AIR.iter().all(|p| !BIT_CABLE.contains(p)));
    }

    #[test]
    fn others() {
        assert_eq!(nano(&[0x82, 0, 0, 0, 0, 0, 0, 0, 0x80 | 55, 1]), Some(pct(55, true)));
        assert_eq!(nano(&[0x82, 0, 0, 0, 0, 0, 0, 0, 55, 0]), Some(OFF));
        let mut r = [0u8; 64];
        (r[0], r[1], r[2], r[18]) = (0x0B, 0x13, 4, 63);
        assert_eq!((hechi(&r, true), hechi(&r, false)), (Some(pct(63, false)), Some(OFF)));
    }
}
