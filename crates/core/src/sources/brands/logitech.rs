//! Logitech's headsets that don't speak HID++ on the usual collections, and ASTRO's (HID++: `hidpp`).
//! Without battery: the G435's first receiver (0ACB), whose sound a read cuts.
use super::*;

pub(super) const FAMS: &[Fam] = &[
    fam(0x046D, &[0x0AF7, 0x0B18, 0x0B19, 0x0B21, 0x0B2E, 0x0B35, 0x0B45], |c| c.is(0xFFA0, 1) && c.out_len >= 64, Audio, centurion),
    fam(0x046D, &[0x0AD8], |c| c.is(0xFF03, 1) && c.out_len > 64, Audio, g735),
    fam(0x046D, &[0x0B39], |c| c.is(0xFF00, 0x0212), Audio, g321),
    fam(0x046D, &[0x0B0B, 0x0B1C], |c| c.is(0xFF32, 0x74), Audio, |io, _| io.ask(&[2, 0x0C, 3, 0, 6, 0x0C], 800, a50_reply)?),
    fam(0x9886, &[], |c| matches!(c.page, 0xFF31 | 0xFF32) && c.usage == 0x74, Audio, astro),
];

/// The G435 (its receiver of now): it tells its voltage only after its radio is put in remote mode, in
/// a session closed after each read. Each one keeps the headset awake: not often.
pub(super) const SWITCH: &[Fam] = &[Fam { every: 900, ..fam(0x046D, &[0x0ADF], |c| lay(c, 0xFF00, 1, 65, 65), Audio, g435) }];

/// Our Centurion software id: G HUB's is 1, and its answers reach us too.
const SW: u8 = 0x0B;

/// A Centurion frame: its prefix, what follows' length, 0, and the message.
fn frame(pre: &[u8], p: &[u8]) -> Vec<u8> {
    [pre, &[p.len() as u8 + 1, 0], p].concat()
}

/// The message in frame `r`.
fn body<'a>(pre: &[u8], r: &'a [u8]) -> Option<&'a [u8]> {
    let h = pre.len();
    let n = usize::from(r[h]);
    if r.starts_with(pre) && n > 1 { r.get(h + 2..h + 1 + n) } else { None }
}

/// What message `p` answers to feature index `feat` of the USB device: its data; Some(None), an
/// error; None, it isn't its answer.
fn direct(p: &[u8], feat: u8) -> Option<Option<Vec<u8>>> {
    match *p {
        [f, SW, ref data @ ..] if f == feat => Some(Some(data.to_vec())),
        [0xFF, f, SW, ..] if f == feat => Some(None),
        _ => None,
    }
}

/// The same for the headset's, behind feature index `bridge` of its receiver. Some(None): it's off.
fn bridged(p: &[u8], bridge: u8, feat: u8) -> Option<Option<Vec<u8>>> {
    match *p {
        [0xFF, b, 0x11, _, ..] if b == bridge => Some(None),
        [b, 0, _, 0, ..] if b == bridge => Some(None),
        [b, 0x10, _, _, 0, f, SW, ref data @ ..] if b == bridge && f == feat => Some(Some(data.to_vec())),
        [b, 0x10, _, _, 0, 0xFF, f, ..] if b == bridge && f == feat => Some(None),
        _ => None,
    }
}

/// The battery feature's (0x0104) data: %, then its status (0 on battery).
fn level(b: &[u8]) -> Got {
    pct(*b.first()?, matches!(b.get(2), Some(1..=3)))
}

/// Logitech's Centurion (G PRO X 2 and X 3, G522, G325, ASTRO A20 X): the receiver's root feature
/// gives the bridge to the headset, the headset's root gives its battery feature. On its cable
/// the headset is the USB device: no bridge.
fn centurion(io: &Io, d: &Dev) -> Got {
    let pre: &[u8] = if d.pid == 0x0AF7 { &[0x51] } else { &[0x50, 0x23] };
    let usb = |feat: u8, params: &[u8]| io.ask(&frame(pre, &[&[feat, SW][..], params].concat()), 1000, |r| direct(body(pre, r)?, feat));
    if matches!(d.pid, 0x0B19 | 0x0B2E) {
        let feat = usb(0, &[1, 4])??.first().copied().filter(|&f| f != 0)?;
        return level(&usb(feat, &[])??);
    }
    let Some(bridge) = usb(0, &[0, 3]).flatten().and_then(|r| r.first().copied()).filter(|&b| b != 0) else {
        return if d.pid == 0x0AF7 { pro_x2(io) } else { None };
    };
    // Some(None): the headset is off.
    let ask = |feat: u8, params: &[u8]| -> Option<Option<Vec<u8>>> {
        let q = [&[bridge, 0x11, 0, 3 + params.len() as u8, 0, feat, SW][..], params].concat();
        let mut acked = false;
        let got = io.ask(&frame(pre, &q), 1500, |r| {
            let p = body(pre, r)?;
            acked |= p.starts_with(&[bridge, 0x11]);
            bridged(p, bridge, feat)
        });
        got.or(acked.then_some(None))
    };
    let Some(root) = ask(0, &[1, 4])? else { return OFF };
    match root.first() {
        Some(0) if d.pid == 0x0AF7 => pro_x2(io),
        Some(0) | None => None,
        Some(&feat) => match ask(feat, &[])? {
            Some(b) => level(&b),
            None => OFF,
        },
    }
}

/// A PRO X 2 whose firmware doesn't tell where its battery feature is: read where it always was.
fn pro_x2(io: &Io) -> Got {
    io.ask(&[0x51, 8, 0, 3, 0x1A, 0, 3, 0, 4, 0x0A], 1000, pro_x2_reply)?
}

/// Its answers: 03 the receiver's own, 05 whether the headset is on, 0B the battery.
fn pro_x2_reply(r: &[u8]) -> Option<Got> {
    match (r[0], r[1]) {
        (0x51, 5) if r[6] == 0 => Some(OFF),
        (0x51, 0x0B) if r[8] == 4 => Some(pct(r[10], r[12] == 2)),
        _ => None,
    }
}

/// Logitech G735: HID++ 2.0 inside its dongle's own report (0xF2).
fn g735(io: &Io, _: &Dev) -> Got {
    let ask = |feat: u8, params: &[u8]| {
        let q = [&[0xF2, 1, 5, 0x1E, 0xFA, 0x82, 0x40, 0xCE, 0, 0, 0, 0x20, 0, 0, 0, 0, feat, SW][..], params].concat();
        io.ask(&q, 800, |r| (r[0] == 0xF2 && r[16..18] == [feat, SW]).then(|| [r[18], r[20]]))
    };
    let [feat, _] = ask(0, &[1, 4])?;
    if feat == 0 {
        return None;
    }
    let [p, charging] = ask(feat, &[])?;
    pct(p, matches!(charging, 1 | 2))
}

fn g321(io: &Io, _: &Dev) -> Got {
    io.set(&[0x24, 0x2B, 0])?;
    io.hear(800, g321_reply)?
}

fn g321_reply(r: &[u8]) -> Option<Got> {
    (r[..4] == [0x27, 0x2B, 0, 0x0B]).then(|| pct(r[14], false))
}

/// The A50 X's and A50 Gen 5's: %, a second level, whether it's docked. Its sixth byte is the
/// request's or 0.
fn a50_reply(r: &[u8]) -> Option<Got> {
    (r[..2] == [2, 0x0C] && r[4] == 6 && matches!(r[5], 0 | 0x0C)).then(|| pct(r[6], r[8] != 0))
}

/// ASTRO A50 (Gen 3, Gen 4) and A20: the headset's state, then its battery.
fn astro(io: &Io, _: &Dev) -> Got {
    let q = |cmd| io.ask(&[2, cmd], 800, |r| (r[0] == 2 && matches!(r[1], 1 | 2)).then(|| (r[1] == 2).then_some(r[3])))?;
    if q(0x54)? & 3 == 0 {
        return OFF;
    }
    let b = q(0x7C)?;
    pct(b & 0x7F, b & 0x80 != 0)
}

/// A G435 message: what it is, its data's length, a checksum of the whole report, its data.
fn g435_frame(cmd: u8, data: &[u8]) -> [u8; 65] {
    let mut q = [0u8; 65];
    (q[1], q[2]) = (cmd, data.len() as u8);
    q[5..5 + data.len()].copy_from_slice(data);
    let crc = xmodem(&q[1..]).to_le_bytes();
    q[3..5].copy_from_slice(&crc);
    q
}

/// The voltage in an answer: 00 07 00 06, ?, 00, mV.
fn g435_mv(r: &[u8]) -> Option<u16> {
    let mv = |w: &[u8]| u16::from_le_bytes([w[6], w[7]]);
    r.windows(8).find(|w| w[..4] == [0, 7, 0, 6] && w[5] == 0 && (2500..=4500).contains(&mv(w))).map(mv)
}

/// The session: opened, started, the radio's mode read, set to remote and read again, the battery;
/// then closed, whatever came of it. It doesn't tell its charger. None: no answer, it's off.
fn g435(io: &Io, _: &Dev) -> Got {
    const STEPS: [(u8, &[u8], u32); 7] = [
        (0x84, &[1], 50),
        (0x85, &[1], 50),
        (0x80, &[0x50, 0x41, 6, 1, 0x0D, 0, 0x25, 0x34, 0x12, 0x5A, 0x5A, 1, 0, 0, 0, 0xF0, 0, 0, 0], 450),
        (0x80, &[0x50, 0x41, 0x0E, 2, 1, 0xE0], 120),
        (0x80, &[0x50, 0x41, 0x0E, 3, 2, 0xE1, 1], 120),
        (0x80, &[0x50, 0x41, 0x0E, 4, 1, 0xE0], 120),
        (0x80, &[0x50, 0x41, 6, 5, 1, 0, 0x31], 250),
    ];
    let say = |(cmd, data, wait): (u8, &[u8], u32)| io.ask(&g435_frame(cmd, data), wait, g435_mv);
    let mv = STEPS.into_iter().map(say).last().flatten();
    say((0x85, &[2], 50));
    let p = curve(mv?, &[
        (4200, 100), (4150, 95), (4100, 90), (4050, 85), (4000, 80), (3950, 75), (3900, 70), (3850, 62), (3800, 55), (3750, 45), (3700, 35), (3650, 25), (3600, 15), (3550, 10), (3500, 5), (3400, 0),
    ]);
    pct(p, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    const P: &[u8] = &[0x50, 0x23];

    fn report(b: &[u8]) -> [u8; 64] {
        let mut r = [0; 64];
        r[..b.len()].copy_from_slice(b);
        r
    }

    #[test]
    fn centurion_answers() {
        assert_eq!(frame(P, &[0, SW, 1, 4]), [0x50, 0x23, 5, 0, 0, 0x0B, 1, 4]);
        // A G522 on its cable: its battery feature is its fifth; 67 %, charging.
        let r = report(&[0x50, 0x23, 6, 0, 0, 0x0B, 5, 0, 3]);
        assert_eq!(body(P, &r).and_then(|p| direct(p, 0)), Some(Some(vec![5, 0, 3])));
        let r = report(&[0x50, 0x23, 6, 0, 5, 0x0B, 0x43, 0x46, 2]);
        assert_eq!(body(P, &r).and_then(|p| direct(p, 5)).flatten().map(|b| level(&b)), Some(Some(Some((67, true, false)))));
        // A G325 through its receiver, 90 % (captured with software id 0x0A: not ours).
        let mut r = report(&[0x50, 0x23, 0x0B, 0, 3, 0x10, 0, 6, 0, 7, 0x0A, 0x5A, 0x5A, 0]);
        assert_eq!(body(P, &r).and_then(|p| bridged(p, 3, 7)), None);
        r[10] = SW;
        assert_eq!(body(P, &r).and_then(|p| bridged(p, 3, 7)).flatten().map(|b| level(&b)), Some(Some(Some((90, false, false)))));
        // Off, and refused.
        assert_eq!((bridged(&[3, 0, 0, 0], 3, 7), bridged(&[0xFF, 3, 0x11, 5], 3, 7)), (Some(None), Some(None)));
        assert_eq!(body(P, &report(&[0x51, 0x23, 6])), None);
    }

    #[test]
    fn g435s() {
        let mut q = g435_frame(0x85, &[1]);
        let crc = [q[3], q[4]];
        (q[3], q[4]) = (0, 0);
        assert_eq!((q[1], q[2], q[5], xmodem(&q[1..]).to_le_bytes()), (0x85, 1, 1, crc));
        // 3900 mV, wherever it is in the answer; one that can't be a cell's.
        assert_eq!(g435_mv(&report(&[0x80, 0x0B, 0x50, 0x49, 0, 7, 0, 6, 1, 0, 0x3C, 0x0F])), Some(3900));
        assert_eq!(g435_mv(&report(&[0x80, 0x0B, 0x50, 0x49, 0, 7, 0, 6, 1, 0, 0x3C, 0x01])), None);
    }

    #[test]
    fn other_answers() {
        assert_eq!(pro_x2_reply(&report(&[0x51, 0x0B, 0, 0, 0, 0, 0, 0, 4, 0, 64, 0, 2])), Some(Some(Some((64, true, false)))));
        assert_eq!((pro_x2_reply(&report(&[0x51, 5])), pro_x2_reply(&report(&[0x51, 3]))), (Some(OFF), None));
        // A G321 at 77 %.
        assert_eq!(g321_reply(&report(&[0x27, 0x2B, 0, 0x0B, 0, 0, 0, 0, 0, 0, 1, 1, 1, 0, 0x4D])), Some(Some(Some((77, false, false)))));
        assert_eq!(a50_reply(&report(&[2, 0x0C, 6, 0, 6, 0, 80, 0, 1])), Some(Some(Some((80, true, false)))));
        assert_eq!(a50_reply(&report(&[2, 0x0C, 4, 0, 0x0A, 0x0C, 6])), None);
    }
}
