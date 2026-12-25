//! A mouse on SinoWealth's vendor id (Glorious's: `drivercore`).
use super::*;

pub(super) const FAMS: &[Fam] = &[
    // The receiver says first whether it reaches the mouse. Other makers' keyboards are on this
    // vendor id: the exact collection only.
    fam(0x258A, &[0x002F], |c| c.iface() == 1 && lay(c, 0xFF00, 1, 0, 0) && c.feat_len == 8, Mouse, |io, _| {
        let q = |cmd| {
            io.set(&[5, cmd])?;
            ms(100);
            io.get(5).filter(|r| r[..2] == [5, cmd])
        };
        if q(0x80)?[2] != 1 {
            return OFF;
        }
        q(0x90).filter(|r| r[2] == 0x11).and_then(|r| pct(r[3], false))
    }),
];
