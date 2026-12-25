//! Machenike's L7 mice.
use super::*;

pub(super) const FAMS: &[Fam] = &[fam(0x248A, &[0xFF4C, 0xFF4E], |c| c.is(0x008C, 1) && c.feat_len >= 21, Mouse, l7)];

/// Feature report 51, get 06. The ids are the radio chip maker's, so only a device named as theirs
/// is asked. The report is 21 bytes, though the collection has longer ones.
fn l7(_: &Io, d: &Dev) -> Got {
    if !d.name.starts_with("L7") {
        return None;
    }
    let c = d.colls.iter().find(|c| c.is(0x008C, 1))?;
    let io = Io::open(&Coll { path: c.path.clone(), feat_len: 21, ..Default::default() })?;
    io.set(&[0x51, 6])?;
    (0..12).find_map(|_| {
        ms(15);
        state(&io.get(0x51)?, d.pid == 0xFF4E)
    })?
}

/// Bytes 4 to 7: the mouse's own ids. 10: how it's connected (1, its receiver; 0, its cable), and
/// bit 3 while the receiver has it. 11: the level; 12: charging.
fn state(r: &[u8], cable: bool) -> Option<Got> {
    let ok = r[..2] == [0x51, 6] && r[4..8] == [0x8A, 0x24, 0x4E, 0xFF] && r[10] & 7 == u8::from(!cable);
    ok.then(|| if cable || r[10] & 8 != 0 { pct(r[11], r[12] == 1) } else { OFF })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// On its receiver at 64 %, on its cable at 74 %, and the receiver while it's on the cable.
    #[test]
    fn levels() {
        let r = |link: u8, level: u8, charging: u8| [0x51, 6, 1, 0, 0x8A, 0x24, 0x4E, 0xFF, 5, 1, link, level, charging];
        let b = |p, c| Some(Some(Some((p, c, false))));
        assert_eq!(state(&r(9, 0x40, 0), false), b(64, false));
        assert_eq!(state(&r(0, 0x4A, 1), true), b(74, true));
        assert_eq!(state(&r(1, 0x40, 1), false), Some(OFF));
        assert_eq!(state(&r(9, 0x40, 0), true), None);
    }
}
