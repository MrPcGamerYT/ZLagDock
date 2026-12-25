//! Jabra (not its DECT bases, which answer for themselves).
use super::*;

pub(super) const FAMS: &[Fam] = &[
    fam(0x0B0E, &[], |c| c.page == 0xFF00 && matches!(c.usage, 1 | 5) && c.out_len >= 64, Audio, jabra),
];

/// Jabra's GNP: class 0x12, 2. The headset is 8 on its own cable, 4 behind a Link dongle.
fn jabra(io: &Io, d: &Dev) -> Got {
    let dongle = d.name.contains("Link");
    for to in if dongle { [4, 8] } else { [8, 4] } {
        let seq = 0x20 + to;
        let r = io.ask(&[5, to, 0, seq, 0x46, 0x12, 2], 700, |r| {
            let mine = r[..2] == [5, 0] && r[2] == to && r[3] == seq && r[4] & 0xC0 == 0xC0;
            (mine && (r[5] == 0xFE || r[5..7] == [0x12, 2])).then(|| [r[5], r[6], r[7], r[8]])
        });
        match r {
            // Refused by the dongle: its headset is off.
            Some([0xFE, why, ..]) if to == 4 && (dongle || why == 0xF3) => return OFF,
            Some([0x12, _, flags, p]) => return pct(p, flags & 1 != 0),
            _ => {}
        }
    }
    None
}
