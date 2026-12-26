//! "DriverCore": Lamzu, Glorious, Hitscan, G-Wolves, WLMouse…
use super::*;

pub(super) const FAMS: &[Fam] = &[
    fam(0x373E, &[], core_c, Mouse, core),
    fam(0x37B0, &[], core_c, Mouse, core),
    fam(0x3770, &[], core_c, Mouse, core),
    fam(0x33E4, &[], core_c, Mouse, |io, d| if WOLF_OLD.contains(&d.pid) { wolf(io, d) } else { core(io, d) }),
    // WLMouse: receivers, then cables.
    fam(
        0x36A7,
        &[
            0xA856, 0xA860, 0xA863, 0xA866, 0xA868, 0xA870, 0xA872, 0xA874, 0xA878, 0xA880, 0xA883, 0xA885, 0xA857, 0xA859, 0xA861, 0xA864, 0xA867, 0xA869, 0xA871, 0xA873, 0xA875, 0xA879, 0xA881,
            0xA884, 0xA886,
        ],
        core_c,
        Mouse,
        core,
    ),
    // WLMouse's Beast X 4K: receiver, cable.
    fam(0x36A7, &[0xA887, 0xA888], |c| lay(c, 0xFF1C, 0x92, 64, 64), Mouse, beast),
    // 258A is also Royal Kludge's keyboards': only Glorious's mice.
    fam(
        0x258A,
        &[
            0x2011, 0x2012, 0x2013, 0x2014, 0x2015, 0x2018, 0x2019, 0x201A, 0x201B, 0x201C, 0x201D, 0x2022, 0x2023, 0x2024, 0x2025, 0x2027, 0x2031, 0x2033, 0x2034, 0x2035, 0x2036, 0x2039,
        ],
        core_c,
        Mouse,
        core,
    ),
];

/// "DriverCore" (Lamzu, Glorious, Hitscan, G-Wolves, WLMouse…).
fn core_c(c: &Coll) -> bool {
    c.feat_len == 65 && c.page >= 0xFF00
}

/// An answer's status, whether it charges, and the level. It comes with or without the report id's
/// byte. None: the request itself, or the answer to another program's.
fn core_bat(r: &[u8]) -> Option<[u8; 3]> {
    let r = if r[0] & 0xF0 == 0xA0 { r } else { &r[1..] };
    (r[0] != 0 && r[4..6] == [0, 0x83]).then(|| [r[0], r[6], r[7]])
}

/// "DriverCore" (Lamzu, Glorious, Hitscan, G-Wolves, WLMouse). Statuses: A1 done; A0 and A3 not
/// yet (a mouse waking up); A4 and 2 asleep, but on WLMouse 2 and A2 are done too.
fn core(io: &Io, d: &Dev) -> Got {
    // Bootloaders.
    if matches!((d.vid, d.pid), (0x37B0, 0x0002 | 0x0004 | 0x0008 | 0x000A) | (0x373E, 0xB032 | 0xB033 | 0xB054 | 0xB084)) {
        return None;
    }
    // The mouse is 2, but on these cables 0.
    let mouse = if d.vid == 0x373E && matches!(d.pid, 0x0032 | 0x0054 | 0x006A) { 0 } else { 2 };
    let mut heard = false;
    for _ in 0..2 {
        io.set(&[0, 0, 0, mouse, 2, 0, 0x83])?;
        for _ in 0..12 {
            ms(50);
            let Some([st, c, p]) = core_bat(&io.get(0)?) else { continue };
            heard = true;
            match st {
                0xA1 => return if p == 0 && c != 1 { OFF } else { pct(p, c == 1) },
                2 | 0xA2 if d.vid == 0x36A7 && p > 0 => return pct(p, c == 1),
                2 | 0xA4 => return OFF,
                _ => {}
            }
        }
    }
    heard.then_some(None)
}

/// G-Wolves' mice before "DriverCore".
const WOLF_OLD: &[u16] = &[
    0x001A, 0x00AA, 0x2708, 0x2717, 0x3508, 0x3517, 0x3708, 0x3717, 0x3908, 0x3917, 0x5308, 0x5317, 0x5403, 0x5404, 0x5407, 0x5408, 0x5417, 0x5703, 0x5704, 0x5707, 0x5708, 0x5717, 0x5803, 0x5804,
    0x5807, 0x5808, 0x5817, 0x5903, 0x5904, 0x5907, 0x5908, 0x5917, 0x7203, 0x7204, 0x7704, 0x7708, 0x7713, 0x7717, 0x7904, 0x7908, 0x7913, 0x7917,
];

/// Whether an old G-Wolves id is the mouse on its cable (…4, …8), not its receiver.
fn wolf_cable(pid: u16) -> bool {
    pid == 0x001A || matches!(pid & 0xF, 4 | 8)
}

/// An old G-Wolves mouse's status, whether it charges, and the level.
fn wolf_bat(r: &[u8]) -> Option<[u8; 3]> {
    (r[1] != 0 && r[2..4] == [2, 0x8F]).then(|| [r[1], r[5], r[6]])
}

/// A1 done, 2 asleep; A0 not yet, and for as long as the mouse is off or away.
fn wolf(io: &Io, d: &Dev) -> Got {
    let mut heard = false;
    for _ in 0..2 {
        io.set(&[0, 0, 2, 0x8F, u8::from(!wolf_cable(d.pid))])?;
        for _ in 0..10 {
            ms(50);
            let Some([st, c, p]) = wolf_bat(&io.get(0)?) else { continue };
            heard = true;
            match st {
                0xA1 => return if p == 0 && c == 0 { OFF } else { pct(p, c != 0) },
                2 => return OFF,
                _ => {}
            }
        }
    }
    heard.then_some(None)
}

/// CRC-16/MODBUS.
fn crc16(b: &[u8]) -> u16 {
    b.iter().fold(0xFFFF, |c, &x| (0..8).fold(c ^ u16::from(x), |c, _| if c & 1 == 0 { c >> 1 } else { (c >> 1) ^ 0xA001 }))
}

/// Beast X 4K: the receiver wants bytes 3 to 31 checked in 1 and 2, the cable zeros there.
fn beast_frame(cable: bool) -> [u8; 64] {
    let mut q = [0u8; 64];
    (q[0], q[3]) = (4, 0x1A);
    if !cable {
        let crc = crc16(&q[3..32]).to_le_bytes();
        q[1..3].copy_from_slice(&crc);
    }
    q
}

fn beast_bat(r: &[u8]) -> Option<Got> {
    (r[0] == 4 && r[3] == 0x1A && r[8] > 0).then(|| pct(r[8], r[9] != 0))
}

fn beast(io: &Io, d: &Dev) -> Got {
    let q = beast_frame(d.pid == 0xA888);
    (0..2).find_map(|_| io.ask(&q, 500, beast_bat))?
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A Hitscan (89 %), a WLMouse charging (96 %), without the report id's byte; the request.
    #[test]
    fn core_answers() {
        assert_eq!(core_bat(&[0, 0xA1, 0, 2, 2, 0, 0x83, 0, 0x59]), Some([0xA1, 0, 89]));
        assert_eq!(core_bat(&[0, 0xA1, 0, 2, 2, 0, 0x83, 1, 0x60]), Some([0xA1, 1, 96]));
        assert_eq!(core_bat(&[0xA1, 0, 2, 2, 0, 0x83, 1, 0x60]), Some([0xA1, 1, 96]));
        assert_eq!(core_bat(&[0, 0, 0, 2, 2, 0, 0x83, 0, 0]), None);
    }

    #[test]
    fn wolves() {
        assert_eq!(wolf_bat(&[0, 0xA1, 2, 0x8F, 1, 0, 70]), Some([0xA1, 0, 70]));
        assert_eq!(wolf_bat(&[0, 0, 2, 0x8F, 1, 0, 0]), None);
        assert!(wolf_cable(0x3508) && wolf_cable(0x001A) && !wolf_cable(0x3517) && !wolf_cable(0x00AA) && !wolf_cable(0x5403));
    }

    /// A Beast X 4K receiver's request and answer.
    #[test]
    fn beasts() {
        assert_eq!(beast_frame(false)[..5], [4, 0x6B, 0xAF, 0x1A, 0]);
        assert_eq!(beast_bat(&[4, 0xC0, 0x13, 0x1A, 0, 0, 0, 0, 0x60, 0]), Some(pct(96, false)));
        assert_eq!(beast_bat(&beast_frame(false)), None);
    }
}
