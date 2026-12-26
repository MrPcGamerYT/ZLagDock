//! Valve's Steam Controllers: nothing is sent, they tell their battery every few seconds.
use super::*;

pub(super) const FAMS: &[Fam] = &[
    // The 2026 one, on its cable or its puck (a collection for each of the puck's controllers).
    Fam { every: 60, ..fam(0x28DE, &[0x1302, 0x1304, 0x1305], |c| c.is(0xFF00, 1) && c.in_len >= 15, Gamepad, |io, _| listen(io, state)) },
    // The 2015 one's receiver.
    Fam { every: 60, ..fam(0x28DE, &[0x1142], |c| c.is(0xFF00, 1) && c.in_len >= 64, Gamepad, |io, _| listen(io, state_2015)) },
];

/// Five seconds, only where a controller is there: its input never stops.
fn listen(io: &Io, f: fn(&[u8]) -> Option<Got>) -> Got {
    io.hear(400, |r| Some(f(r)))?.or_else(|| io.hear(5000, f))?
}

/// Report 43: 1 on battery, 2 charging, 4 full, then the level. 46 and 79: 1, the
/// controller is gone from this collection, so the next is tried.
fn state(r: &[u8]) -> Option<Got> {
    match (r[0], r[1]) {
        (0x43, 1 | 2 | 4) => Some(pct(r[2], r[1] == 2)),
        (0x43, _) => Some(OFF),
        (0x46 | 0x79, 1) => Some(None),
        _ => None,
    }
}

/// Event 04, 11 bytes long: byte 14, the level.
fn state_2015(r: &[u8]) -> Option<Got> {
    (r[..4] == [1, 0, 4, 11]).then(|| pct(r[14], false))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels() {
        let b = |p, c| Some(Some(Some((p, c, false))));
        assert_eq!([[0x43, 1, 0x5F], [0x43, 2, 0x5F], [0x43, 4, 0x64]].map(|r| state(&r)), [b(95, false), b(95, true), b(100, false)]);
        assert_eq!([[0x42, 1, 0], [0x79, 1, 0], [0x79, 2, 0]].map(|r| state(&r)), [None, Some(None), None]);
        assert_eq!(state_2015(&[1, 0, 4, 11, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 87]), b(87, false));
    }
}
