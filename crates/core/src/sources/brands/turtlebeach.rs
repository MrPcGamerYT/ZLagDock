//! Turtle Beach headsets with Airoha's chip: its state is a JSON document, asked for with CoAP
//! inside RACE (0x9902), as Swarm II does.
use super::airoha::piece;
use super::*;
use std::sync::atomic::{AtomicU8, Ordering};

pub(super) const FAMS: &[Fam] = &[
    // Stealth 600 Gen 3, on its receivers and its cable (2235).
    Fam { every: 60, ..fam(0x10F5, &[0x2232, 0x2235, 0x2238, 0x223C, 0x2242, 0x224C, 0x224E], tb_c, Audio, stealth600) },
    // Stealth Pro II, on its docks, its transmitters and its cable (229E), and Atlas Air.
    Fam { every: 120, ..fam(0x10F5, &[0x229B, 0x229E, 0x2283, 0x2285, 0x2287, 0x225E], tb_c, Audio, pro2) },
];

/// Stealth 700 Gen 3, on its transmitters and its cable (2253): the chip answers only once 0x9942 has
/// turned that on in it, as Swarm II does each time.
pub(super) const SWITCH: &[Fam] = &[Fam { every: 300, ..fam(0x10F5, &[0x2250, 0x2251, 0x2253, 0x2262, 0x2267, 0x226B], tb_c, Audio, stealth700) }];

fn tb_c(c: &Coll) -> bool {
    lay(c, 0xFF13, 1, 62, 62)
}

fn stealth600(io: &Io, _: &Dev) -> Got {
    get_gsi(io, |id| vec![6, 0x16, 0, 5, 0x5A, 0x12, 0, 2, 0x99, 0x48, 1, 0x42, id, 0, 0, 0, 0, 0, 0, 0, id, 0xB3, b'G', b'S', b'I'])
}

fn stealth700(io: &Io, _: &Dev) -> Got {
    io.write(&[6, 6, 0, 5, 0x5A, 2, 0, 0x42, 0x99])?;
    ms(100);
    get_gsi(io, |id| vec![6, 0x0E, 0, 5, 0x5A, 0x0A, 0, 2, 0x99, 0x40, 1, 0, id, 0xB3, b'G', b'S', b'I'])
}

/// GET /GSI, message `q(id)`. Swarm II can take pieces of the answer, so it's asked up to three times.
fn get_gsi(io: &Io, q: impl Fn(u8) -> Vec<u8>) -> Got {
    // A repeated message id is taken for the same message.
    static ID: AtomicU8 = AtomicU8::new(0);
    for _ in 0..3 {
        for _ in 0..3 {
            io.input(7);
        }
        let id = ID.fetch_add(1, Ordering::Relaxed);
        if let Some((p, charging)) = coap(io, &q(id), 24, &mut vec![])? {
            return pct(p, charging);
        }
    }
    None
}

/// Swarm II's own three questions: /Inf, then /GSI of the open session and of a new one.
fn pro2(io: &Io, _: &Dev) -> Got {
    for _ in 0..5 {
        io.input(7);
    }
    let mut got = vec![];
    for (id, token, path, reads) in [([0xC0, 0x4A], 1, b"Inf", 10), ([0x44, 0x14], 4, b"GSI", 16), ([0x44, 0x11], 1, b"GSI", 16)] {
        let mut q = [0u8; 27];
        q[..14].copy_from_slice(&[6, 0x18, 0, 5, 0x5A, 0x14, 0, 2, 0x99, 0x48, 1, id[0], id[1], token]);
        (q[21], q[23]) = (0x61, 0x53);
        q[24..].copy_from_slice(path);
        if let Some((p, charging)) = coap(io, &q, reads, &mut got)? {
            return pct(p, charging);
        }
    }
    None
}

/// Sends `q`, then up to `reads` pieces of the answer, after `got`. None: not sent.
fn coap(io: &Io, q: &[u8], reads: u32, got: &mut Vec<u8>) -> Option<Option<(u8, bool)>> {
    io.write(q)?;
    let mut last = vec![];
    for _ in 0..reads {
        ms(50);
        let Some(r) = io.input(7) else { continue };
        // The same piece can be handed over twice.
        if r[0] == 7 && r != last {
            got.extend_from_slice(piece(&r));
        }
        last = r;
        if let Some(b) = gsi(&String::from_utf8_lossy(got)) {
            return Some(Some(b));
        }
    }
    Some(None)
}

/// The level ("240") and whether it's charging ("250") in the last "GSI" document of `s`; its
/// start can be missing, with "230" (the link) before them.
fn gsi(s: &str) -> Option<(u8, bool)> {
    let (_, s) = s.rsplit_once(r#""OR":"GSI""#).or_else(|| s.rsplit_once(r#""230":""#))?;
    let field = |key: &str| Some(s.split_once(key)?.1.split_once('"')?.0);
    let p: u8 = field(r#""240":""#)?.parse().ok()?;
    let charging = field(r#""250":""#)? == "1";
    (p <= 100).then_some((p, charging))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers() {
        // A Stealth Pro II's dock, the start of its answer taken by Swarm II.
        assert_eq!(gsi(r#"":"0","220":"My Headset","230":"2","240":"51","250":"1","26"#), Some((51, true)));
        assert_eq!(gsi(r#"":"0","220":"My Headset","230":"2","240":"100","250":"0","2"#), Some((100, false)));
        assert_eq!(gsi(r#"{"OR":"GSI","KVP":{"230":"2","240":"57","250":"1"}}"#), Some((57, true)));
        // Not whole yet, and another document.
        assert_eq!(gsi(r#"{"OR":"GSI","KVP":{"230":"2","240":"57","250":"1"#), None);
        assert_eq!(gsi(r#"{"OR":"BT","KVP":{"240":"57","250":"1"}}"#), None);
    }
}
