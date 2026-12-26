//! Razer: mice, keyboards and a controller (a 90-byte command), and the headsets, each
//! generation its own.
//! Not here: the BlackShark V2 Pro for PlayStation (1014), whose sound a read cuts, and the Kraken
//! V3 Pro (052C), read on a serial port.
use super::*;
use std::sync::atomic::{AtomicU8, Ordering};

const V: u16 = 0x1532;

pub(super) const FAMS: &[Fam] = &[
    // A V3 was seen to drop its radio link when asked every few seconds.
    Fam { every: 300, ..fam(V, &[0x0576, 0x0577, 0x0579, 0x057A, 0x0A4E, 0x0A55, 0x101B], mtk, Audio, |io, d| headset(io, d, true)) },
    Fam {
        every: 60,
        ..fam(V, &[0x0565, 0x0567, 0x0568, 0x056B, 0x056C, 0x056E, 0x0574, 0x0587, 0x0588], mtk, Audio, |io, d| headset(io, d, false))
    },
    // Its interface has another collection with that feature report, FF90, which refuses it.
    Fam { every: 300, ..fam(V, &[0x057C, 0x057D, 0x0A5B], |c| c.is(0xFF82, 1) && c.feat_len == 64, Audio, blackshark_v3x) },
    fam(V, &[0x051A, 0x051C, 0x0528, 0x0536], |c| c.is(0xFF00, 1) && c.feat_len == 64, Audio, avnera),
    Fam { every: 60, ..fam(V, &[0x0A64], |c| c.is(0xFF82, 1) && c.feat_len >= 64, Audio, hammerhead) },
    // Wolverine V3 Pro in PC mode. A query counts as use: more often than its sleep timer (15
    // minutes), it would never sleep.
    Fam { every: 1200, ..fam(V, &[0x0A4C], |c| c.page == 0xFF00 && feat90(c), Gamepad, |io, _| known(io, 4, 0x1F, 60, true)) },
    // Keyboards: on their receiver, then on their cable (the Joro has only that id).
    fam(V, &[0x025C, 0x0271, 0x027B, 0x0290, 0x0296, 0x02BA, 0x02C2, 0x02C9, 0x02D2, 0x02D5], feat90, Keyboard, |io, _| known(io, 0, 0x9F, 60, true)),
    fam(V, &[0x0258, 0x0277, 0x0292, 0x0298, 0x02B9, 0x02C4, 0x02CC, 0x02CD, 0x02D4, 0x02D7], feat90, Keyboard, |io, _| known(io, 0, 0x1F, 60, true)),
    fam(V, &[0x025A], feat90, Keyboard, |io, _| known(io, 0, 0x3F, 60, true)),
    // Mice up to 2020.
    fam(V, &[0x001F, 0x0024, 0x0025, 0x0032, 0x003E, 0x003F, 0x0044, 0x0045, 0x007A, 0x007B], feat90, Mouse, |io, _| known(io, 0, 0xFF, 60, true)),
    fam(V, &[0x0059, 0x005A, 0x0072, 0x0073, 0x007C, 0x007D], feat90, Mouse, |io, _| known(io, 0, 0x3F, 60, true)),
    // On AA batteries: nothing to charge. The first ones take 400 ms to answer.
    fam(V, &[0x0062, 0x0094, 0x0095, 0x00E0], feat90, Mouse, |io, _| known(io, 0, 0x1F, 400, false)),
    fam(V, &[0x0083], feat90, Mouse, |io, _| known(io, 0, 0xFF, 60, false)),
    fam(V, &[0x009C, 0x00B4, 0x00B8, 0x00B9], feat90, Mouse, |io, _| known(io, 0, 0x1F, 60, false)),
    // Naga V3 Pro's receiver.
    fam(V, &[0x00E8], feat90, Mouse, |io, _| known(io, 0, 0x1F, 100, true)),
    // Every mouse since, on its receiver or cable, and the HyperPolling dongle (00B3) and Mouse
    // Dock Pro (00A4), which pass the query on to their mouse.
    fam(
        V,
        &[
            0x006F, 0x0070, 0x0077, 0x0080, 0x0086, 0x0088, 0x008F, 0x0090, 0x009A, 0x009E, 0x009F, 0x00A4, 0x00A5, 0x00A6, 0x00A7, 0x00A8, 0x00AA, 0x00AB, 0x00AF, 0x00B0, 0x00B3, 0x00B6, 0x00B7, 0x00BE, 0x00BF, 0x00C0,
            0x00C1, 0x00C2, 0x00C3, 0x00C4, 0x00C5, 0x00C7, 0x00C8, 0x00CC, 0x00CD, 0x00D0, 0x00D1, 0x00D3, 0x00D4, 0x00D6, 0x00D7, 0x00DA, 0x00DB, 0x00DE, 0x00DF, 0x00E2, 0x00E3, 0x00E5, 0x00E6, 0x00E7, 0x00EA, 0x00EB,
            0x00EF, 0x00F0,
        ],
        feat90,
        Mouse,
        |io, _| known(io, 0, 0x1F, 60, true),
    ),
    fam(V, &[], feat90, Other, unknown),
];

/// Their receiver passes a question on to the headset only in its remote mode. Asked every few
/// seconds a Barracuda X was seen to go mute until its receiver was plugged in again.
pub(super) const SWITCH: &[Fam] = &[
    // BlackShark V2 Pro 2023 and its Xbox edition, Barracuda Pro, Barracuda, Barracuda X 2022.
    Fam { every: 300, ..fam(V, &[0x0555, 0x0A49, 0x053A, 0x053C, 0x054E, 0x0550, 0x0552], |c| c.page == 0xFF00 && c.out_len >= 64 && c.in_len >= 17, Audio, remote) },
];

/// Razer's 90-byte feature report, after its report id. It's on the mouse collection of interface
/// 0, on interface 2 or 3 of the keyboards and on 3 of the newest mice: only one takes it.
fn feat90(c: &Coll) -> bool {
    c.feat_len == 91
}

/// The command collection of the headsets with a MediaTek radio (their FF13 one isn't).
fn mtk(c: &Coll) -> bool {
    matches!(c.page, 0xFF14 | 0xFF00) && vendor(c, 64)
}

/// Commands: argument bytes, class, command, first argument.
const LEVEL: [u8; 4] = [2, 7, 0x80, 0];
const CHARGING: [u8; 4] = [2, 7, 0x84, 0];

/// A command in feature report `report` (0 and 4: 90 bytes; 2 and 7, some headsets' shorter form:
/// 63): [2] transaction id, which the answer repeats, [6] arguments' length, [7] class, [8]
/// command, [9..] arguments, the last byte but one the xor of all from [3].
fn query(report: u8, tid: u8, c: [u8; 4]) -> Vec<u8> {
    let n = if matches!(report, 0 | 4) { 91 } else { 64 };
    let mut q = vec![0u8; n];
    (q[0], q[2]) = (report, tid);
    q[6..10].copy_from_slice(&c);
    q[n - 2] = xor(&q[3..n - 2]);
    q
}

/// The first two arguments of the answer to `c`, first read after `wait` ms. Err(true): the device
/// is off or asleep; Err(false): it doesn't have it. The device keeps one answer, for whoever asked
/// last: with Synapse sending its lighting frames there, ours is soon gone.
fn cmd(io: &Io, report: u8, tid: u8, c: [u8; 4], wait: u64) -> Option<Result<[u8; 2], bool>> {
    let q = query(report, tid, c);
    let (mut send, mut gap, mut spent, mut busy, mut off) = (true, wait, 0, 0, false);
    while spent < 600u64.max(2 * wait) {
        if send {
            io.set(&q)?;
        }
        ms(gap);
        spent += gap;
        (send, gap) = (true, wait);
        let Some(r) = io.get(report) else { continue };
        if r[2] != tid || r[7..9] != c[1..3] {
            // Another program's: asked again, and read before its next one.
            gap = 15;
            continue;
        }
        match r[1] {
            // Not taken yet (our own query, read back), or busy: only read again.
            0 | 1 => {
                busy += 1;
                (send, gap) = (busy % 5 == 0, 40);
            }
            2 => return Some(Ok([r[9], r[10]])),
            // No answer over the radio, twice.
            4 if !off => off = true,
            4 => break,
            _ => return Some(Err(false)),
        }
    }
    off.then_some(Err(true))
}

fn charged(io: &Io, report: u8, tid: u8, wait: u64) -> bool {
    matches!(cmd(io, report, tid, CHARGING, wait), Some(Ok([_, 1])))
}

/// A level from 0 to 255 as a percentage.
fn of_255(v: u8) -> u8 {
    ((u32::from(v) * 100 + 127) / 255) as u8
}

/// A model whose transaction id is known. `charges`: it has a charging state to ask.
fn known(io: &Io, report: u8, tid: u8, wait: u64, charges: bool) -> Got {
    match cmd(io, report, tid, LEVEL, wait)? {
        // 0: what a receiver says of one that is just waking up.
        Ok([_, 0]) | Err(true) => OFF,
        Ok([_, v]) => pct(of_255(v), charges && charged(io, report, tid, wait)),
        Err(false) => None,
    }
}

/// The HyperFlux V2 mat, a receiver for a mouse and a keyboard: each has its transaction id.
pub(super) fn flux(d: &Dev) -> Option<Vec<Hit>> {
    d.colls.iter().rev().filter(|c| feat90(c)).find_map(|c| {
        let io = Io::open(c)?;
        let hits: Vec<Hit> = [(0x1F, Mouse), (0x9F, Keyboard)]
            .into_iter()
            .filter_map(|(tid, kind)| known(&io, 0, tid, 60, true).map(|bat| Hit { slot: tid, name: None, kind: Some(kind), bat }))
            .collect();
        (!hits.is_empty()).then_some(hits)
    })
}

/// Any other model: with each transaction id they use (0x1F every mouse of now, 0x9F the
/// keyboards on their receiver).
fn unknown(io: &Io, d: &Dev) -> Got {
    if FAMS.iter().any(|f| f.pids.contains(&d.pid)) {
        return None;
    }
    let mut off = false;
    for tid in [0x1F, 0x9F, 0x3F, 0xFF, 8] {
        match cmd(io, 0, tid, LEVEL, 60) {
            // A wired one: it has no battery to speak of.
            Some(Ok([_, 0])) => return None,
            Some(Ok([_, v])) => return pct(of_255(v), charged(io, 0, tid, 60)),
            Some(Err(o)) => off |= o,
            None => {}
        }
    }
    off.then_some(None)
}

/// BlackShark V3 X HyperSpeed (its Xbox edition too): the same command in feature report 7, the
/// level in %. 0xFF: its headset is off; 0: not heard from yet.
fn blackshark_v3x(io: &Io, _: &Dev) -> Got {
    match cmd(io, 7, 0x41, LEVEL, 60)? {
        Ok([_, p @ 1..=100]) => pct(p, charged(io, 7, 0x41, 60)),
        Ok(_) | Err(true) => OFF,
        Err(false) => None,
    }
}

/// Hammerhead V3 X HyperSpeed, on its case's receiver: in feature report 2, which earbuds are
/// connected, then their levels.
fn hammerhead(io: &Io, _: &Dev) -> Got {
    match cmd(io, 2, 2, [1, 0x18, 0x9A, 1], 110)? {
        Ok([1, on @ 1..=3]) => match cmd(io, 2, 3, [0, 7, 0x80, 0], 110)? {
            Ok(levels) => earbuds(on, levels),
            Err(_) => None,
        },
        Ok(_) | Err(true) => OFF,
        Err(false) => None,
    }
}

/// The lower level of the connected earbuds (`on`: bit 0 left, bit 1 right); 0xFF: not known.
fn earbuds(on: u8, [l, r]: [u8; 2]) -> Got {
    let low = [(1, l), (2, r)].into_iter().filter(|&(bit, p)| on & bit != 0 && p <= 100).map(|e| e.1).min();
    Some(low.map(|p| (p, false, false)))
}

/// A read of the MediaTek headsets, output report 2: [6] the length from [9] on, [9] who it's for
/// (0x80 the headset behind the receiver, 0 the one on this cable, or the receiver itself), [10]
/// the command (0x21 the level, 0x2A charging), [62] the xor of the rest.
fn mtk_query(to: u8, cmd: u8, args: u8) -> [u8; 64] {
    let mut b = [0u8; 64];
    (b[0], b[2], b[6], b[9], b[10]) = (2, 0x60, 4 + args, to, cmd);
    b[62] = xor(&b[..62]);
    b
}

/// The value in the answer to it: [1] 2 done, [11] 1 an answer (2: told unasked), [12] how many
/// values, [13] the first. The checksum counts the report id on the V3s only. On its cable a
/// BlackShark V2 HyperSpeed answers as the headset.
fn mtk_answer(r: &[u8], to: u8, cmd: u8) -> Option<u8> {
    let from = r[9] == to || (to == 0 && r[9] == 0x80);
    (r[..3] == [2, 2, 0x60] && from && r[10..12] == [cmd, 1] && r[12] >= 1 && matches!(xor(&r[1..63]), 0 | 2)).then(|| r[13])
}

/// BlackShark V2 HyperSpeed, V3 and V3 Pro, Barracuda X Chroma, Kraken V4, V4 Pro and Kitty V3 Pro.
/// Charging first, then the level, as Synapse asks them. 0xFF, or silence but for a `v3`: off.
fn headset(io: &Io, d: &Dev, v3: bool) -> Got {
    let cable = matches!(d.pid, 0x0567 | 0x056B | 0x056E | 0x0576 | 0x0579 | 0x0587 | 0x0A4E);
    let to: &[u8] = if cable { &[0, 0x80] } else { &[0x80] };
    // None: not sent; Some(None): no answer.
    let ask = |to: u8, cmd: u8, args: u8, t: u32| -> Option<Option<u8>> {
        io.write(&mtk_query(to, cmd, args))?;
        Some(io.hear(t, |r| mtk_answer(r, to, cmd)))
    };
    let mut got: Got = None;
    for i in 0..2 {
        if v3 {
            if i > 0 {
                // 0xFF also while the radio link comes up.
                ms(700);
            }
            // The two reads Synapse wakes the receiver with: without them it may pass on no other.
            for cmd in [2, 0x2A] {
                io.write(&mtk_query(0, cmd, 0))?;
                ms(3);
            }
        }
        for &to in to {
            let on = ask(to, 0x2A, 0, 300)?;
            ms(20);
            // A V3 Pro may want the level asked with an argument, 0.
            let args = u8::from(i > 0 && matches!(d.pid, 0x0576 | 0x0577));
            match ask(to, 0x21, args, 600)? {
                // A Kraken V4 Pro on its cable charges, and doesn't tell.
                Some(p @ 0..=100) => return pct(p, on == Some(1) || (d.pid == 0x0567 && on.is_none() && p < 100)),
                Some(_) => got = OFF,
                None => {}
            }
        }
    }
    got.or(if v3 || cable { None } else { OFF })
}

/// BlackShark V2 Pro (2020), Barracuda X (2021), Nari and Nari Ultimate: feature report 0xFF, the
/// answer about 100 ms later.
fn avnera(io: &Io, _: &Dev) -> Got {
    io.set(&[0xFF, 0x0A, 0, 0xFD, 4, 0x12, 0xF1, 2, 5])?;
    let mut stale = false;
    for _ in 0..5 {
        ms(100);
        let Some(r) = io.get(0xFF) else { continue };
        if let Some(got) = avnera_answer(&r) {
            return got;
        }
        // The last answer, kept: the headset doesn't answer now.
        stale = r[..3] == [0xFF, 1, 0];
    }
    stale.then_some(None)
}

/// [11] the power (1 to 3 on battery, 9 charging, 6 charged), [12..14] the voltage (mV, 0: off),
/// [14] the level, in a few steps (100, 80, 50, 30, 10), and 80 or more on its charger: approximate.
fn avnera_answer(r: &[u8]) -> Option<Got> {
    if r[..9] != [0xFF, 0x0F, 5, 0xFE, 0x12, 4, 0x1F, 8, 5] {
        return None;
    }
    Some(match (&r[12..14], r[14]) {
        ([0, 0], _) => OFF,
        (_, p @ 0..=100) => Some(Some((p, matches!(r[11], 9 | 6), true))),
        _ => None,
    })
}

/// A command for the headset in its receiver's report: 02 80, its length, a checksum of the whole
/// report (only some look at it), the command; or 01 80, its length, the command.
fn pass(report: u8, check: bool, cmd: &[u8]) -> [u8; 64] {
    let mut q = [0u8; 64];
    let at = if report == 2 { 5 } else { 3 };
    q[..3].copy_from_slice(&[report, 0x80, cmd.len() as u8]);
    q[at..at + cmd.len()].copy_from_slice(cmd);
    if check {
        let crc = xmodem(&q).to_le_bytes();
        q[3..5].copy_from_slice(&crc);
    }
    q
}

/// The part of the headset's answers in report `r` of the receiver.
fn passed(r: &[u8], report: u8) -> &[u8] {
    let (at, n) = match (report, r[0], r[1]) {
        (2, 2, n) => (2, n),
        (1, 1, 0x80) => (3, r[2]),
        _ => return &[],
    };
    &r[at..r.len().min(at + usize::from(n))]
}

/// The value read `cmd` got: 50 49 08, …, its payload from 10: the command, 1 or 2, how many
/// values, the first.
fn value(s: &[u8], cmd: u8) -> Option<u8> {
    s.windows(14).find(|w| w[..3] == [0x50, 0x49, 8] && w[10] == cmd && matches!(w[11], 1 | 2) && (1..=32).contains(&w[12])).map(|w| w[13])
}

/// The receivers of [`SWITCH`]: remote mode on, the level (0x21) and the cable (0x2A), remote mode
/// off, always, whatever came of it. None: no answer, the headset is off or away.
fn remote(io: &Io, d: &Dev) -> Got {
    static SEQ: AtomicU8 = AtomicU8::new(0);
    let x = matches!(d.pid, 0x054E | 0x0550 | 0x0552);
    let shark = matches!(d.pid, 0x0555 | 0x0A49);
    let report = if matches!(d.pid, 0x053A | 0x053C | 0x0552) { 1 } else { 2 };
    let check = x && report == 2;
    // The Barracuda X numbers its commands.
    let seq = || match (x, shark) {
        (true, _) => SEQ.fetch_add(1, Ordering::Relaxed) % 127 + 1,
        (_, true) => 0,
        _ => 8,
    };
    let send = |cmd: &[u8]| {
        (0..5).find_map(|_| {
            io.write(&pass(report, check, cmd))?;
            // The Barracuda X's says in its input report whether it took it (F: it was busy).
            if check && io.input(2).is_some_and(|r| r[1] == b'F') {
                ms(50);
                return None;
            }
            Some(())
        })
    };
    let mode = |on: bool| send(&[0x50, 0x41, 0x0E, seq(), 2, 0xE1, u8::from(on)]);
    // An answer can come in pieces.
    let hear = |t: u32, f: &dyn Fn(&[u8]) -> Option<u8>| {
        let mut s = vec![];
        io.hear(t, |r| {
            s.extend_from_slice(passed(r, report));
            f(&s)
        })
    };
    let (tries, wait) = if x { (1, 1500) } else if shark { (3, 150) } else { (4, 600) };
    let get = |cmd: u8| {
        (0..tries).find_map(|_| {
            if shark {
                // Its link dozes off: woken before each question.
                mode(true)?;
                ms(35);
            }
            send(&[0x50, 0x41, 8, seq(), 3, cmd, 0, 0])?;
            hear(wait, &|s| value(s, cmd))
        })
    };
    if d.pid == 0x0552 {
        io.ask(&[1, 0x40], 500, |r| (r[..2] == [1, 0x40]).then_some(()));
    }
    let on = mode(true).and_then(|()| {
        if x {
            // Its headset says that it's there.
            return hear(800, &|s| s.windows(3).any(|w| w == [0x50, 0x49, 0x0E]).then_some(1));
        }
        ms(50);
        Some(1)
    });
    let p = on.and_then(|_| get(0x21));
    let charging = p.is_some() && get(0x2A).is_some_and(|c| c != 0);
    _ = mode(false).or_else(|| mode(false));
    pct(p?, charging)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 64-byte report: its first bytes and its checksum.
    fn rep(head: &[u8], sum: u8) -> [u8; 64] {
        let mut r = [0u8; 64];
        r[..head.len()].copy_from_slice(head);
        r[62] = sum;
        r
    }

    /// The battery request: its checksum is the xor of size, class and command.
    #[test]
    fn queries() {
        let q = query(0, 0x1F, LEVEL);
        assert_eq!((q.len(), q[2], q[6], q[7], q[8], q[89]), (91, 0x1F, 2, 7, 0x80, 2 ^ 7 ^ 0x80));
        assert_eq!(query(7, 0x41, LEVEL), rep(&[7, 0, 0x41, 0, 0, 0, 2, 7, 0x80], 0x85));
        // Synapse's own to a BlackShark V3: the wake-up, charging, the level.
        assert_eq!(mtk_query(0, 2, 0), rep(&[2, 0, 0x60, 0, 0, 0, 4, 0, 0, 0, 2], 0x64));
        assert_eq!(mtk_query(0x80, 0x2A, 0), rep(&[2, 0, 0x60, 0, 0, 0, 4, 0, 0, 0x80, 0x2A], 0xCC));
        assert_eq!(mtk_query(0x80, 0x21, 0), rep(&[2, 0, 0x60, 0, 0, 0, 4, 0, 0, 0x80, 0x21], 0xC7));
    }

    /// A DeathAdder V4 Pro's level, 0xAB.
    #[test]
    fn levels() {
        assert_eq!((of_255(0xAB), of_255(255), of_255(1)), (67, 100, 0));
        // Hammerhead: both at 94 %; only the right one in, the left one's level unknown; none.
        assert_eq!(earbuds(3, [0x5E, 0x5E]), Some(Some((94, false, false))));
        assert_eq!(earbuds(2, [20, 0x5E]), Some(Some((94, false, false))));
        assert_eq!(earbuds(1, [0xFF, 0x5E]), OFF);
    }

    /// Captured from Synapse: a BlackShark V3 at 97 %, a Kraken V4 at 44 %.
    #[test]
    fn headsets() {
        let v3 = rep(&[2, 2, 0x60, 0, 0, 0, 5, 0, 0, 0x80, 0x21, 1, 1, 0x61], 0xA5);
        assert_eq!((mtk_answer(&v3, 0x80, 0x21), mtk_answer(&v3, 0x80, 0x2A)), (Some(97), None));
        let v4 = rep(&[2, 2, 0x60, 0, 0, 0, 5, 0, 0x80, 0x80, 0x21, 1, 1, 0x2C], 0x6A);
        assert_eq!((mtk_answer(&v4, 0x80, 0x21), mtk_answer(&v4, 0, 0x21)), (Some(44), Some(44)));
        // The receiver's own charging state isn't the headset's; what it tells unasked, no answer.
        let own = rep(&[2, 2, 0x60, 0, 0, 0, 8, 0, 0, 0, 0x2A, 1, 4, 0xFF], 0x92);
        assert_eq!(mtk_answer(&own, 0x80, 0x2A), None);
        let told = rep(&[2, 0x0A, 0x60, 0x56, 0, 0, 5, 0, 0x80, 0x80, 0x2A, 2, 1, 1], 0x11);
        assert_eq!(mtk_answer(&told, 0x80, 0x2A), None);
    }

    /// Captured from Synapse: a Nari at 30 %, 3552 mV.
    #[test]
    fn nari() {
        let mut r = rep(&[0xFF, 0x0F, 5, 0xFE, 0x12, 4, 0x1F, 8, 5, 3, 5, 2, 0x0D, 0xE0, 0x1E], 0);
        assert_eq!(avnera_answer(&r), Some(Some(Some((30, false, true)))));
        r[11] = 9;
        assert_eq!(avnera_answer(&r), Some(Some(Some((30, true, true)))));
        (r[12], r[13]) = (0, 0);
        assert_eq!(avnera_answer(&r), Some(OFF));
        r[1] = 1;
        assert_eq!(avnera_answer(&r), None);
    }

    /// The commands passed on, and answers read on each receiver: a BlackShark V2 Pro 2023 at 75 %,
    /// a Barracuda X at 38 % in two pieces.
    #[test]
    fn remotes() {
        assert_eq!(pass(2, false, &[0x50, 0x41, 0x0E, 0, 2, 0xE1, 1])[..12], [2, 0x80, 7, 0, 0, 0x50, 0x41, 0x0E, 0, 2, 0xE1, 1]);
        assert_eq!(pass(1, false, &[0x50, 0x41, 8, 8, 3, 0x21, 0, 0])[..9], [1, 0x80, 8, 0x50, 0x41, 8, 8, 3, 0x21]);
        let mut q = pass(2, true, &[0x50, 0x41, 8, 1, 3, 0x21, 0, 0]);
        let crc = [q[3], q[4]];
        (q[3], q[4]) = (0, 0);
        assert_eq!(xmodem(&q).to_le_bytes(), crc);
        let shark = rep(&[2, 0x0E, 0x50, 0x49, 8, 0xCE, 0x2D, 0x83, 3, 0, 4, 0, 0x21, 1, 1, 0x4B], 0);
        assert_eq!((value(passed(&shark, 2), 0x21), value(passed(&shark, 2), 0x2A)), (Some(75), None));
        let (a, b) = (rep(&[1, 0x80, 6, 0x50, 0x49, 8, 0xFA, 0xB8, 0xCE], 0), rep(&[1, 0x80, 8, 0x17, 1, 4, 0, 0x21, 1, 1, 0x26], 0));
        assert_eq!(value(passed(&a, 1), 0x21), None);
        assert_eq!(value(&[passed(&a, 1), passed(&b, 1)].concat(), 0x21), Some(38));
        assert!(passed(&rep(&[4, 0x80], 0), 2).is_empty());
    }

    /// No model in two families: each has one transaction id.
    #[test]
    fn once_each() {
        let mut pids: Vec<u16> = FAMS.iter().chain(SWITCH).flat_map(|f| f.pids).copied().collect();
        let n = pids.len();
        pids.sort_unstable();
        pids.dedup();
        assert_eq!(pids.len(), n);
    }
}
