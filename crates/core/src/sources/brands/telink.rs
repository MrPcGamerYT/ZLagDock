//! Mice on Telink's receivers: Darmoshark M3, M3S and N3 (Keychron's on its 1K Link and Machenike's
//! L7, `machenike`, speak the same), LEOBOG GM5 SE, Niceboy MW400, Genesis Zircon 660. The vendor id is the chip
//! maker's, shared by many brands: each is asked by its product only.
use super::*;

pub(super) const FAMS: &[Fam] = &[
    // Receivers, then the same mice on their cable.
    fam(0x248A, &[0xFF30, 0xFF31], telink_c, Mouse, |_, d| level(&status(d, true)?, true)),
    fam(0x248A, &[0xFF10, 0xFF12, 0xFF18], telink_c, Mouse, |_, d| level(&status(d, false)?, false)),
    // LEOBOG GM5 SE: by itself, every 3 s; it tells no charging.
    fam(0x248A, &[0x5B4A], |c| c.iface() == 2 && c.is(0xFF05, 1) && c.in_len == 9, Mouse, |io, _| io.hear(3500, |r| (r[0] == 9 && r[1] > 0).then(|| pct(r[1], false)))?),
    fam(0x248A, &[0xFA02], |c| c.iface() == 0 && lay(c, 1, 0, 33, 33), Mouse, |io, _| io.ask(&[5, 0x24, 0xFA, 0x48], 500, volts)),
    fam(0x331A, &[0x502D], |c| lay(c, 1, 0, 33, 33), Mouse, |io, _| io.ask(&[5, 0x24, 0xFA, 0x48], 500, volts)),
];

pub(super) fn telink_c(c: &Coll) -> bool {
    c.page == 0x8C && c.feat_len >= 21
}

/// Its status: a command written in the feature report 0x51, whose answer takes its place, never
/// when the mouse sleeps. `bond`: the receiver's bonds are read first, so that an old status isn't
/// taken for the new one.
pub(super) fn status(d: &Dev, bond: bool) -> Option<Vec<u8>> {
    let c = d.colls.iter().rev().find(|c| telink_c(c))?;
    // The report takes 21 bytes; the collection declares 1001, and with those it fails.
    let io = Io::open(&Coll { path: c.path.clone(), feat_len: 21, ..Default::default() })?;
    let ask = |cmd: u8| {
        io.set(&[0x51, cmd])?;
        (0..15).find_map(|_| {
            ms(30);
            io.get(0x51).filter(|r| r[..2] == [0x51, cmd])
        })
    };
    if bond {
        ask(3)?;
    }
    ask(6)
}

/// [10]: bit 3, whether the receiver reaches the mouse (it repeats its last level when not).
fn level(r: &[u8], receiver: bool) -> Got {
    if r[2] != 1 {
        return None;
    }
    if r[11] == 0 || receiver && r[10] & 8 == 0 { OFF } else { pct(r[11], matches!(r[12], 1 | 2)) }
}

/// Niceboy MW400, Genesis Zircon 660: a voltage, in 240ths of 990 mV, on their app's scale.
fn volts(r: &[u8]) -> Got {
    if r[0] != 5 || r[2..4] != [0xFA, 0x48] {
        return None;
    }
    if r[4..7] == [0, 0, 0] {
        return OFF;
    }
    let mv = (u32::from(u16::from_le_bytes([r[4], r[5]])) * 990 / 240).min(5000) as u16;
    let p = curve(mv, &[(4200, 100), (4100, 90), (4000, 80), (3900, 70), (3800, 60), (3700, 50), (3500, 40), (3400, 30), (3200, 20)]);
    Some(Some((p, r[6] != 0, true)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A Machenike L7: on its receiver, away from it, charging on its cable (the same report). A Zircon 660.
    #[test]
    fn answers() {
        let r = |link: u8, p: u8, c: u8| [0x51, 6, 1, 0, 0x8A, 0x24, 0x4E, 0xFF, 5, 1, link, p, c];
        assert_eq!(level(&r(9, 0x40, 0), true), pct(64, false));
        assert_eq!(level(&r(1, 0x40, 1), true), OFF);
        assert_eq!(level(&r(0, 0x4A, 1), false), pct(74, true));
        assert_eq!(volts(&[5, 0x28, 0xFA, 0x48, 8, 4, 0]), Some(Some((100, false, true))));
        assert_eq!(volts(&[5, 0x28, 0xFA, 0x48, 0, 0, 0]), OFF);
    }
}
