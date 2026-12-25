//! Attack Shark, Delux, Inphic, ARDOR and other mice on Xenta's receivers: they say the battery by
//! themselves, nothing is sent.
use super::*;

pub(super) const FAMS: &[Fam] = &[
    // A frame every 2 s. The one a mouse sends when it links up always says 100 %: that level
    // counts only the second time.
    fam(0x1D57, &[], |c| c.in_len >= 5 && (c.page == 0x000A || c.is(0xFF00, 1)), Mouse, |io, d| {
        let tens = d.name.trim().eq_ignore_ascii_case("MS420DS");
        let mut full = false;
        let heard = io.hear(4600, |r| {
            let b = xenta(r, tens)?;
            if b == Some((100, false, false)) && !full {
                full = true;
                return None;
            }
            Some(b)
        });
        heard.or(full.then_some(None))
    }),
];

/// `03 model event state level`; `tens`: the level counts in tens (Dell's MS420DS, by its name).
fn xenta(r: &[u8], tens: bool) -> Got {
    if r[0] != 3 || !matches!(r[2], 0x40 | 0x41 | 0x43) {
        return None;
    }
    match (r[1], r[3], r[4]) {
        // ARDOR Fury V2: four levels, a bit each.
        (0, 0x10..=0xFF, _) => {
            let p = match r[3] >> 4 {
                1 => 25,
                3 => 50,
                7 => 75,
                0xF => 100,
                _ => return None,
            };
            Some(Some((p, false, true)))
        }
        (_, 4..=0xFF, _) => None,
        // Not measured yet; or a model (V6, X6 on its web driver) whose low levels may be tens.
        (_, _, 0) | (0x24 | 0x85, _, 1..=10) => OFF,
        // X6 and R1, Press Play Atlas.
        (m, s, v @ 1..=10) if tens || matches!(m, 0x10 | 0xB3) => pct(v * 10, s >= 2),
        (_, s, v) => pct(v, s >= 2),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Frames read on the mice.
    #[test]
    fn frames() {
        let x = |r: [u8; 5]| xenta(&r, false);
        // V3 Pro, X11 charging, G3 Pro, FURYCUBE F1 Pro (another event).
        assert_eq!(x([3, 0xE5, 0x40, 1, 0x4B]), pct(75, false));
        assert_eq!(x([3, 0x55, 0x40, 3, 0x32]), pct(50, true));
        assert_eq!(x([3, 0x0E, 0x40, 1, 0x4F]), pct(79, false));
        assert_eq!(x([3, 5, 0x43, 1, 0x57]), pct(87, false));
        // X6 / R1: tens.
        assert_eq!(x([3, 0x10, 0x40, 1, 9]), pct(90, false));
        assert_eq!(x([3, 0x10, 0x40, 3, 7]), pct(70, true));
        assert_eq!(xenta(&[3, 0, 0x40, 1, 10], true), pct(100, false));
        // ARDOR Fury V2.
        assert_eq!(x([3, 0, 0x40, 0xF3, 10]), Some(Some((100, false, true))));
        assert_eq!(x([3, 0, 0x40, 0x33, 7]), Some(Some((50, false, true))));
        // Its DPI, its polling rate.
        assert_eq!(x([3, 0x10, 0x50, 1, 9]), None);
        assert_eq!(x([3, 0xE5, 1, 0, 0]), None);
    }
}
