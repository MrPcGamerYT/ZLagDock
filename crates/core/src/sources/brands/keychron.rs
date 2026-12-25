//! Keychron's mice (Lemokey's and JZ's too, on the vendor id 362D).
use super::darmoshark::{nordic, nordic_c};
use super::realtek::power;
use super::telink::{status, telink_c};
use super::*;

pub(super) const FAMS: &[Fam] = &[
    // The 1K Link, on Telink's chip.
    fam(0x3434, &[], telink_c, Mouse, |_, d| link(&status(d, false)?)),
    fam(0x362D, &[0xD030], telink_c, Mouse, |_, d| link(&status(d, false)?)),
    // Nape Pro: on its cable, or on the Link-KM, which other mice share (below).
    fam(0x3434, &[0x0440, 0xD026], |c| lay(c, 0xFF60, 0x61, 33, 33), Mouse, |io, d| {
        if d.pid == 0xD026 && !io.ask(&[0, 0xB2], 600, |r| (r[0] == 0xB2).then(|| nape_there(r)))? {
            return None;
        }
        io.ask(&[0, 0xA7, 0x31], 600, |r| (r[..2] == [0xA7, 0x31]).then(|| pct(r[2], r[3] != 0)))?
    }),
    // The 8K ones, on Realtek's chip: receivers (Ultra-Link, Link-KM, TurboLink…), then cables.
    fam(
        0x3434,
        &[0xD024, 0xD026, 0xD027, 0xD028, 0xD029, 0xD05A, 0xD048, 0xD049, 0xD050, 0xD051, 0xD052, 0xD053, 0xD054, 0xD055, 0xD056, 0xD060, 0xD09D],
        realtek_c,
        Mouse,
        realtek,
    ),
    fam(0x362D, &[0xD107, 0xD108], realtek_c, Mouse, realtek),
    // On Nordic's: the 4K Link; the newer 8K receivers; their mice (G3 Air, LM7 Air) on the cable.
    fam(0x3434, &[0xD038], nordic_c, Mouse, |io, _| nordic(io, 0x41, false)),
    fam(0x3434, &[0xD05B, 0xD078], nordic_c, Mouse, |io, _| nordic(io, 0x41, true)),
    fam(0x3434, &[0xD077, 0x2801], nordic_c, Mouse, |io, _| nordic(io, 1, true)),
];

/// The mouse names itself (3434:D0xx); a keyboard on the same receiver is asked otherwise.
fn link(r: &[u8]) -> Got {
    if r[2] != 1 || r[4..6] != [0x34, 0x34] || r[7] != 0xD0 {
        return None;
    }
    if r[11] == 0 { OFF } else { pct(r[11], matches!(r[12], 1 | 2)) }
}

/// The receiver's three slots: vendor and product (big-endian), whether it is linked.
fn nape_there(r: &[u8]) -> bool {
    [2, 7, 12].iter().any(|&i| r[i + 2..i + 5] == [0x40, 4, 1])
}

fn realtek_c(c: &Coll) -> bool {
    c.is(0xFFC1, 1) && c.in_len >= 21 && c.out_len >= 21
}

fn realtek(io: &Io, _: &Dev) -> Got {
    io.ask(&[0xB3, 6], 600, |r| if r[..2] == [0xB4, 6] { power(r[20]) } else { None })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers() {
        // An M3 on the 1K Link; a keyboard there.
        let r = |pid: u8| [0x51, 6, 1, 0, 0x34, 0x34, 0x33, pid, 0, 0, 0, 76, 1];
        assert_eq!((link(&r(0xD0)), link(&r(0x0A))), (pct(76, true), None));
        let mut b = [0u8; 32];
        b[..12].copy_from_slice(&[0xB2, 3, 0, 0, 0, 0, 0, 0x34, 0x34, 0x40, 4, 1]);
        assert!(nape_there(&b));
        b[11] = 0;
        assert!(!nape_there(&b));
    }
}
