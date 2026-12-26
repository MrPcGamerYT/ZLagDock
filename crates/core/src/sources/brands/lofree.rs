//! Lofree's Flow Lite84 (the Flow2 is SONiX's, `sonix`).
use super::*;

pub(super) const FAMS: &[Fam] = &[
    fam(0x3554, &[0xFA0A], |c| lay(c, 0xFF02, 2, 17, 17), Keyboard, flow),
    fam(0x05AC, &[0x024F], |c| c.iface() == 1 && lay(c, 0xFF02, 2, 17, 17), Keyboard, flow),
];

/// Compx's 17-byte frame (`compx`) with 0x80 at 5, a keyboard's: it adds up to 0x55.
fn frame(cmd: u8) -> [u8; 17] {
    let mut q = [0u8; 17];
    (q[0], q[1], q[5]) = (8, cmd, 0x80);
    q[16] = 0x55u8.wrapping_sub(sum(&q[..16]));
    q
}

/// Whether the keyboard is on (3), then its level and charger (4).
fn flow(io: &Io, _: &Dev) -> Got {
    let ask = |cmd: u8| io.ask(&frame(cmd), 800, |r| parse(r, cmd));
    match ask(3)? {
        [0, _] => OFF,
        [1, _] => ask(4).and_then(|[p, c]| if p > 0 { pct(p, c == 1) } else { None }),
        _ => None,
    }
}

/// Bytes 6 and 7 of the answer to `cmd` (not the request read back).
fn parse(r: &[u8], cmd: u8) -> Option<[u8; 2]> {
    (r[..3] == [8, cmd, 0] && sum(&r[..17]) == 0x55 && r[..17] != frame(cmd)).then(|| [r[6], r[7]])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers() {
        let mut r = frame(4);
        assert_eq!((r[16], parse(&r, 4)), (0xC9, None));
        (r[6], r[7]) = (80, 1);
        r[16] = r[16].wrapping_sub(81);
        assert_eq!(parse(&r, 4), Some([80, 1]));
        assert_eq!(parse(&r, 3), None);
    }
}
