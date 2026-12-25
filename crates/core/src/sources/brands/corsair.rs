//! Corsair: its older headsets (Void, HS70), its mice on Compx's chip (Sabre v2 Pro), and "Bragi",
//! which its other current mice, keyboards and headsets speak in one of three framings.
//! Not asked: SCUF's controllers (a session and a checksum of their own on the same collection) and
//! the Dark Core RGB and K63 Wireless (feature reports whose steps no two sources agree on).
use super::*;
use std::cell::Cell;

pub(super) const FAMS: &[Fam] = &[
    // The wireless ones only: a wired Void answers that no headset is linked.
    fam(
        0x1B1C,
        &[0x0A0C, 0x0A14, 0x0A16, 0x0A1A, 0x0A2B, 0x0A38, 0x0A4F, 0x0A51, 0x0A55, 0x0A75, 0x1B23, 0x1B25, 0x1B27],
        |c| c.is(0xFFC5, 1) && c.out_len > 0,
        Audio,
        |io, _| io.ask(&[0xC9, 0x64], 1000, void)?,
    ),
    // Sabre v2 Pro: its receivers, then its cables.
    fam(0x1B1C, &[0x2B2A, 0x2B34, 0x2B35, 0x2B25, 0x2B28, 0x2B29], compx::compx_c, Mouse, compx::compx),
];

/// A Void's answer: 0x64, buttons, level (bit 7: the microphone is up), link, battery state. None:
/// another report.
fn void(r: &[u8]) -> Option<Got> {
    match (r[0], r[3], r[4]) {
        // The link is lost, or there is none; or no battery to tell of.
        (0x64, 49 | 51 | 52, _) | (0x64, _, 0) => Some(OFF),
        // Normal, low, critical, full, charging (it reads high then, past 100 too).
        (0x64, _, s @ 1..=5) => Some(pct((r[2] & 0x7F).min(100), s >= 4)),
        _ => None,
    }
}

/// How a Bragi device frames a request, its report id first, and its answer.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Frame {
    /// Headsets: 64-byte reports, out on report 2, in on report 1.
    Numbered,
    /// Mice, keyboards and their receivers: no report ids.
    Plain,
    /// The Slipstream v2 generation: a longer header, with a session (its value here), which a read
    /// needs no login for.
    V2(u8),
}

/// The framing of a product by its output report's length. None: not asked. The v2 ones must never
/// get the older frames: a Sabre v3 Pro was reported to drop its input at them.
fn frame(pid: u16, out_len: u16) -> Option<Frame> {
    match (pid, out_len) {
        (0x2B0F, _) => Some(Frame::V2(0)),
        (0x2B1B | 0x2B1C | 0x2B21 | 0x2B40 | 0x2B42 | 0x2B43, _) => Some(Frame::V2(1)),
        // K100 Air, K70 Pro Mini and MAKR 75: longer reports on their cable.
        (0x1BAB | 0x1BB6 | 0x1BD3 | 0x2B04, _) => Some(Frame::Plain),
        (0x2B00 | 0x2B02 | 0x2B07 | 0x2B08 | 0x2B10 | 0x2B11 | 0x2B22 | 0x2B23 | 0x2B2E | 0x2B32, 65) => Some(Frame::Plain),
        // Hubs and coolers; a newer product whose framing isn't known; SCUF.
        (0x0C00..=0x0CFF | 0x2B00..=0x2BFF | 0x3A00..=0x3AFF, _) => None,
        (_, 64) => Some(Frame::Numbered),
        (_, 65) => Some(Frame::Plain),
        _ => None,
    }
}

/// GET `prop` of the USB device itself (slot 0) or of one on its receiver (1 to 7).
fn request(f: Frame, slot: u8, prop: u8) -> [u8; 6] {
    match f {
        Frame::Numbered => [2, 8 | slot, 2, prop, 0, 0],
        Frame::Plain => [0, 8 | slot, 2, prop, 0, 0],
        Frame::V2(session) => [0, slot, 1, session, 2, prop],
    }
}

/// `slot`'s answer to a GET: its value, Some(None) where it refuses (no such property, no such
/// device). None: another report. It doesn't say which property it is of.
fn answer(f: Frame, slot: u8, r: &[u8]) -> Option<Option<u16>> {
    let (mine, at) = match f {
        Frame::Numbered => (r[..3] == [1, slot, 2], 3),
        Frame::Plain => (r[..2] == [slot, 2], 2),
        Frame::V2(session) => (r[..4] == [slot, 0, session, 2], 4),
    };
    mine.then(|| (r[at] == 0).then(|| u16::from_le_bytes([r[at + 1], r[at + 2]])))
}

/// Receivers. One that answers with nothing linked isn't listed: its device is off.
const RECEIVERS: &[u16] = &[
    // For mice and keyboards.
    0x1B62, 0x1B65, 0x1B66, 0x1B7F, 0x1B81, 0x1B94, 0x1BA6, 0x1BDC, 0x2B00, 0x2B07, 0x2B1B, 0x2B42,
    // Headsets': Virtuoso (SE, XT, MAX), HS80, HS55, HS80 MAX, Void v2.
    0x0A3E, 0x0A40, 0x0A42, 0x0A44, 0x0A64, 0x0A6B, 0x0A73, 0x0A8F, 0x0A97, 0x2A02, 0x2A03, 0x2A05, 0x2A08, 0x2A0C, 0x2A0F, 0x2A12, 0x2A1A,
];

/// Its wireless models, by the product id they have on their cable, which is what one says it is
/// behind a receiver; and the receivers of a single model.
const MODELS: &[(&[u16], BtKind, &str)] = &[
    (&[0x1B4C], Mouse, "Ironclaw RGB Wireless"),
    (&[0x1B5E], Mouse, "Harpoon RGB Wireless"),
    (&[0x1B7E], Mouse, "Dark Core RGB Pro SE"),
    (&[0x1B80], Mouse, "Dark Core RGB Pro"),
    (&[0x1B94], Mouse, "Katar Pro Wireless"),
    (&[0x1B98], Mouse, "Sabre RGB Pro Wireless"),
    (&[0x1BB2], Mouse, "Darkstar Wireless"),
    (&[0x1BB5, 0x1BD6], Mouse, "M65 RGB Ultra Wireless"),
    (&[0x1BB8], Mouse, "Nightsabre Wireless"),
    (&[0x1BBA], Mouse, "Katar Elite Wireless"),
    (&[0x1BDB], Mouse, "Scimitar RGB Elite Wireless"),
    (&[0x1BF1, 0x2B08], Mouse, "M75 Wireless"),
    (&[0x1BF2], Mouse, "M75 Air Wireless"),
    (&[0x1BFB], Mouse, "M55 Wireless"),
    (&[0x2B1C], Mouse, "Nightsword v2 Wireless"),
    (&[0x2B22], Mouse, "Scimitar Elite Wireless SE"),
    (&[0x2B2E], Mouse, "Harpoon v2 Wireless"),
    (&[0x2B32], Mouse, "Ironclaw Wireless SE"),
    (&[0x2B40, 0x2B42, 0x2B43], Mouse, "Sabre v3 Pro"),
    (&[0x1B62, 0x1B6E], Keyboard, "K57 RGB Wireless"),
    (&[0x1BAB], Keyboard, "K100 Air Wireless"),
    (&[0x1BB6, 0x1BD3], Keyboard, "K70 Pro Mini Wireless"),
    (&[0x2B02], Keyboard, "K70 Core TKL Wireless"),
    (&[0x2B04], Keyboard, "MAKR 75"),
    (&[0x2B07, 0x2B10, 0x2B11, 0x2B23], Keyboard, "K65 Plus Wireless"),
    (&[0x2B0F], Keyboard, "Vanguard 96 Wireless"),
    (&[0x2B21], Keyboard, "Vanguard 99 Air"),
    (&[0x0A3D, 0x0A3F], Audio, "Virtuoso SE"),
    (&[0x0A41, 0x0A43], Audio, "Virtuoso"),
    (&[0x0A62], Audio, "Virtuoso XT"),
    (&[0x0A69, 0x0A71], Audio, "HS80 RGB Wireless"),
    (&[0x0A8E], Audio, "HS55 Wireless"),
    (&[0x0A91], Audio, "HS65 Wireless"),
    (&[0x0A96, 0x2A0B, 0x2A0E], Audio, "HS80 MAX"),
    (&[0x2A1B], Audio, "HS80 MAX v2"),
    (&[0x2A00, 0x2A01], Audio, "Virtuoso MAX"),
    (&[0x2A07, 0x2A09, 0x2A10], Audio, "Void Wireless v2"),
];

fn model(pid: u16) -> Option<(BtKind, &'static str)> {
    MODELS.iter().find(|m| m.0.contains(&pid)).map(|m| (m.1, m.2))
}

/// The collection Bragi is spoken on (usage 2 only tells of events).
pub(super) fn bragi_c(c: &Coll) -> bool {
    c.is(0xFF42, 1) && c.in_len >= 64 && c.out_len >= 64
}

/// Corsair's current devices ("Bragi"): GET of a property (0x0F battery in
/// tenths, 0x10 charging, 0x12 product id, 0x36 which slots are linked) of the USB device itself or
/// of those on its receiver. Reads need no change of mode. None: nothing wireless answers.
pub(super) fn bragi(d: &Dev) -> Option<Vec<Hit>> {
    d.colls.iter().filter(|c| bragi_c(c)).find_map(|c| {
        let f = frame(d.pid, c.out_len)?;
        let io = Io::open(c)?;
        let answered = Cell::new(false);
        // An answer doesn't name its property, and iCUE's come here too: a value counts when two
        // reads in a row agree.
        let val = |slot: u8, prop: u8, ok: fn(u16) -> bool| -> Option<u16> {
            let mut before: Option<u16> = None;
            for _ in 0..4 {
                let v = io.ask(&request(f, slot, prop), 400, |r| answer(f, slot, r))?;
                answered.set(true);
                let v = v?;
                if ok(v) && before == Some(v) {
                    return before;
                }
                before = Some(v);
            }
            None
        };
        // 0: it doesn't know yet.
        let level = |slot: u8| val(slot, 0x0F, |v| (1..=1000).contains(&v));
        let receiver = RECEIVERS.contains(&d.pid);
        let own = if receiver { None } else { level(0) };
        let slots: Vec<u8> = match f {
            _ if own.is_some() => vec![0],
            // ponytail: only the first device of a v2 receiver; no capture shows how a second is asked.
            Frame::V2(_) => if receiver { vec![1] } else { vec![] },
            _ => match val(0, 0x36, |_| true) {
                Some(linked) if linked & 0xFE != 0 => (1..8u8).filter(|s| linked >> s & 1 != 0).collect(),
                // Some headsets answer without being told of, a Virtuoso SE on its cable as slot 1.
                _ if receiver || f == Frame::Numbered => vec![1],
                _ => vec![],
            },
        };
        let mut hits: Vec<Hit> = Vec::new();
        for slot in slots {
            let Some(level) = own.or_else(|| level(slot)) else { continue };
            let state = val(slot, 0x10, |s| s <= 3);
            // Neither a level nor a vendor id.
            let pid = val(slot, 0x12, |p| p >= 0x0A00 && p != 0x1B1C).unwrap_or(d.pid);
            let known = model(pid).or_else(|| model(d.pid));
            let kind = known.map(|k| k.0).or_else(|| matches!(pid >> 8, 0x0A | 0x2A).then_some(Audio));
            // A receiver for any device has no name to give one.
            let name = known.map(|k| format!("Corsair {}", k.1)).or_else(|| d.name.to_uppercase().contains("SLIPSTREAM").then(|| "Corsair".into()));
            // On its cable an Ironclaw says 100 % whatever its charge, until it is full (3).
            let real = !(slot == 0 && pid == 0x1B4C && level == 1000 && state != Some(3));
            let bat = real.then(|| (((level + 5) / 10) as u8, matches!(state, Some(1 | 3)), false));
            hits.push(Hit { slot, name, kind, bat });
        }
        (!hits.is_empty() || (receiver && answered.get())).then_some(hits)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rep(b: &[u8]) -> Vec<u8> {
        let mut v = b.to_vec();
        v.resize(64, 0);
        v
    }

    /// Answers captured on Windows.
    #[test]
    fn answers() {
        let a = |f, slot, b: &[u8]| answer(f, slot, &rep(b));
        // HS80 MAX receiver: its own id, the headset's level (45 %); a volume and a button event.
        assert_eq!(a(Frame::Numbered, 0, &[1, 0, 2, 0, 0x97, 0x0A]), Some(Some(0x0A97)));
        assert_eq!(a(Frame::Numbered, 1, &[1, 1, 2, 0, 0xC2, 1]), Some(Some(450)));
        assert_eq!(a(Frame::Numbered, 1, &[3, 1, 1, 0x0F, 0, 0xAC, 3]), None);
        assert_eq!(a(Frame::Numbered, 1, &[3, 1, 2, 0]), None);
        // Slipstream receiver: which mouse, another slot's; a mouse on its cable (88 %); no such property.
        assert_eq!(a(Frame::Plain, 1, &[1, 2, 0, 0x22, 0x2B]), Some(Some(0x2B22)));
        assert_eq!(a(Frame::Plain, 1, &[2, 2, 0, 0x5E, 0x1B]), None);
        assert_eq!(a(Frame::Plain, 0, &[0, 2, 0, 0x6E, 3]), Some(Some(878)));
        assert_eq!(a(Frame::Plain, 0, &[0, 2, 5]), Some(None));
        // Sabre v3 Pro's receiver: 66 %, nothing linked, a frame of its own; Vanguard 96's cable: 100 %.
        assert_eq!(a(Frame::V2(1), 1, &[1, 0, 1, 2, 0, 0x94, 2]), Some(Some(660)));
        assert_eq!(a(Frame::V2(1), 1, &[1, 0, 1, 2, 6]), Some(None));
        assert_eq!(a(Frame::V2(1), 1, &[0, 0, 4, 0x0D]), None);
        assert_eq!(a(Frame::V2(0), 0, &[0, 0, 0, 2, 0, 0xE8, 3]), Some(Some(1000)));
    }

    /// Who is asked in which framing, and who isn't.
    #[test]
    fn framings() {
        assert_eq!(frame(0x0A97, 64).map(|f| request(f, 1, 0x0F)), Some([2, 9, 2, 0x0F, 0, 0]));
        assert_eq!(frame(0x2B00, 65).map(|f| request(f, 2, 0x0F)), Some([0, 10, 2, 0x0F, 0, 0]));
        assert_eq!(frame(0x2B42, 65).map(|f| request(f, 1, 0x0F)), Some([0, 1, 1, 1, 2, 0x0F]));
        assert_eq!(frame(0x2B0F, 1025).map(|f| request(f, 0, 0x0F)), Some([0, 0, 1, 0, 2, 0x0F]));
        assert_eq!(frame(0x1BAB, 1025), Some(Frame::Plain));
        // iCUE LINK hub, a wired Galleon, a product yet to come, SCUF Nemesis Pro.
        assert!([(0x0C3F, 513), (0x2B0C, 129), (0x2BFF, 65), (0x3A41, 65)].iter().all(|&(p, n)| frame(p, n).is_none()));
    }

    #[test]
    fn models() {
        assert_eq!(model(0x2B22), Some((Mouse, "Scimitar Elite Wireless SE")));
        let mut all: Vec<u16> = MODELS.iter().flat_map(|m| m.0.iter().copied()).collect();
        let n = all.len();
        all.sort_unstable();
        all.dedup();
        assert_eq!(all.len(), n);
    }

    #[test]
    fn void_answers() {
        // Void Elite: 22 %, in use. Then with its microphone up, charging, off, and another report.
        assert_eq!(void(&rep(&[0x64, 0, 0x16, 0xB1, 1])), Some(Some(Some((22, false, false)))));
        assert_eq!(void(&rep(&[0x64, 0, 0x96, 0xB1, 1])), Some(Some(Some((22, false, false)))));
        assert_eq!(void(&rep(&[0x64, 0, 0x7A, 0xB1, 5])), Some(Some(Some((100, true, false)))));
        assert_eq!(void(&rep(&[0x64, 0, 0, 51, 0])), Some(OFF));
        assert_eq!(void(&rep(&[0x65, 0, 0x16, 0xB1, 1])), None);
    }
}
