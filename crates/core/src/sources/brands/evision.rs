//! EVision's chip: keyboards of VGN, VXE, ATK, Redragon, Endorfy and CHERRY, mice of AULA, HECATE and Machenike.
use super::*;

pub(super) const FAMS: &[Fam] = &[
    // CHERRY: MX 3.0S, MX 8.3, MX 8.2, then the MX 2.0S.
    slow(0x046A, &[0x00EA, 0x00E3, 0x01B7, 0x01B2, 0x01E4, 0x01DA, 0x01DB, 0x01CF, 0x01C3], |io, _| evision(io, &[3, 0, 0, 0x55], 0)),
    slow(0x046A, &[0x01E0, 0x01DE], |io, _| evision(io, &[6], 0)),
    // ATK's Z87 and V100.
    slow(0x373B, &[0x1012, 0x305F], |io, _| evision(io, &[6], 0)),
    // The receiver and the cable of many: VGN's own software sends 6.
    slow(0x320F, &[0x5088, 0x5055], |io, d| if vgn(&d.name) { evision(io, &[6], 0) } else { evision(io, &[], 0) }),
    // Mice. HECATE G3M Pro (on its receiver 1 isn't charging) and Machenike G7 (its driver reads no charging).
    fam(0x320F, &[0x706B], evision_c, Mouse, |io, _| evision(io, &[6], 0)),
    fam(0x320F, &[0x706E], evision_c, Mouse, |io, _| evision(io, &[6], 1)),
    fam(0x320F, &[0x22A4], evision_c, Mouse, |io, _| evision(io, &[6], 2)),
    fam(0x320F, &[0x22BA, 0x22B6, 0x22B7, 0x22B8], evision_c, Mouse, aula),
    slow(ANY, &[], |io, _| evision(io, &[], 0)),
];

/// A keyboard: a query keeps it awake.
const fn slow(vid: u16, pids: &'static [u16], ask: fn(&Io, &Dev) -> Got) -> Fam {
    Fam { vid, pids, coll: evision_c, kind: Keyboard, every: 600, ask }
}

fn evision_c(c: &Coll) -> bool {
    lay(c, 0xFF1C, 0x92, 64, 64)
}

/// A keyboard VGN HUB drives, by its USB name; the V75X is ATK's.
fn vgn(name: &str) -> bool {
    let n = name.to_uppercase();
    (n.contains("VGN") || n.contains("VXE")) && !n.contains("V75X")
}

/// Type 0x1A, with `tail` the maker's; bytes 1 and 2 are the checksum, which most echo as an id. A
/// keyboard takes up to 2.5 s to answer. Charging: a state over `idle`.
fn evision(io: &Io, tail: &[u8], idle: u8) -> Got {
    let mut q = [0u8; 64];
    (q[0], q[3]) = (4, 0x1A);
    q[4..4 + tail.len()].copy_from_slice(tail);
    let ck = q[3..].iter().map(|&b| u16::from(b)).sum::<u16>().to_le_bytes();
    q[1..3].copy_from_slice(&ck);
    io.ask(&q, 2500, |r| parse(r, idle))
}

/// AULA's V9 and X9 mice, without a checksum: the length asked, 0 for the V9 Pro+.
fn aula(io: &Io, d: &Dev) -> Got {
    let len = match d.pid {
        0x22BA if d.name.contains("V9Pro+") => 0,
        0x22BA => 0x18,
        _ => 0x38,
    };
    io.ask(&[4, 0, 0, 0x1A, len], 700, |r| parse(r, 0))
}

/// The level at 8 (0 in the request read back), the state at 9: 0 on battery, 1 or 2 on the charger.
/// CHERRY's first report only acknowledges (0xAA at 3); 0xFE and 0xFF at 7 are errors.
fn parse(r: &[u8], idle: u8) -> Got {
    if r[0] == 4 && r[3] == 0x1A && r[7] < 0xFE && r[8] > 0 && r[9] <= 2 { pct(r[8], r[9] > idle) } else { None }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers() {
        // Captured from a Reccazr R66's receiver: 87 %.
        assert_eq!(parse(&[4, 1, 0, 0x1A, 0, 0, 0, 0, 0x57, 0], 0), Some(Some((87, false, false))));
        assert_eq!(parse(&[4, 0x20, 0, 0x1A, 6, 0, 0, 0, 58, 1], 0), Some(Some((58, true, false))));
        assert_eq!(parse(&[4, 0x20, 0, 0x1A, 6, 0, 0, 0, 58, 1], 1), Some(Some((58, false, false))));
        assert_eq!(parse(&[4, 0x72, 0, 0x1A, 3, 0, 0, 0x55, 0, 0], 0), None); // the request read back
        assert_eq!(parse(&[4, 0x72, 0, 0xAA, 3, 0, 0, 0x55, 1, 0], 0), None);
        assert!(vgn("VGN VXE75 V2 2.4G Dongle") && !vgn("VXE V75X") && !vgn("Wireless Gaming Keyboard"));
    }
}
