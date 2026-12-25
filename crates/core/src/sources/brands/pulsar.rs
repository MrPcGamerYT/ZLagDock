//! Pulsar's mice that aren't on Compx's chip.
use super::*;

pub(super) const FAMS: &[Fam] = &[
    // Receivers (54xx) and mice on their cable (34xx).
    fam(0x3710, &[0x3402, 0x3404, 0x3406, 0x3409, 0x3410, 0x5402, 0x5403, 0x5404], |c| c.is(0xFFFF, 1) && c.feat_len == 65, Mouse, pulsar),
    // The PRO receiver, ZYWOO's mouse on its cable.
    fam(0x3710, &[0x5405, 0x7401], |c| lay(c, 1, 0, 65, 65), Mouse, |io, _| io.ask(&[0, 0xB4], 1000, b4)?),
    // eS: VAXEE's protocol.
    fam(0x3710, &[0x5602, 0x9604, 0x9605], vaxee::vaxee_c, Mouse, vaxee::vaxee),
];

/// Pulsar X2 V3 and the like (Sonix's 64-byte frame): the status and value of read `cmd`. Status 1
/// done, 5 no mouse, others not yet.
fn value(io: &Io, cmd: u8) -> Option<[u8; 2]> {
    let mut q = [0u8; 65];
    // Its last two bytes are the sum of the rest.
    (q[2], q[3], q[4], q[63]) = (8, cmd, 1, cmd.wrapping_add(9));
    let mut last = None;
    for _ in 0..3 {
        io.set(&q)?;
        for _ in 0..6 {
            ms(50);
            let r = io.get(0)?;
            if r[2..5] == [8, cmd, 1] {
                last = Some([r[1], r[7]]);
                if r[1] == 1 {
                    return last;
                }
            }
        }
    }
    last
}

fn pulsar(io: &Io, d: &Dev) -> Got {
    let cable = d.pid >> 8 == 0x34;
    match value(io, 0x81)? {
        [1, 0] if !cable => OFF,
        [1, p] => pct(p, cable || value(io, 0x83) == Some([1, 1])),
        [5, _] => OFF,
        _ => None,
    }
}

fn b4(r: &[u8]) -> Option<Got> {
    (r[0] == 0xB4 && r[5] == 0x40 && r[6] <= 1).then(|| pct(r[1], r[6] == 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pro() {
        assert_eq!(b4(&[0xB4, 80, 0, 0, 0, 0x40, 1]), Some(pct(80, true)));
        assert_eq!(b4(&[0xB4, 0, 0, 0, 0, 0, 0]), None);
    }
}
