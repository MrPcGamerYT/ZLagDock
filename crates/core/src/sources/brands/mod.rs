//! The battery of the USB peripherals that Windows knows none of, a file per maker, or per radio
//! chip where many brands share it. Each has its families ([`Fam`]: how a device is recognised and
//! asked) in a `FAMS`, listed in [`FAMS`]. Logitech's HID++ (`hidpp`) and Royal Kludge (`rk`) are
//! asked by sources::receiver itself, which also reads the standard HID battery.
//!
//! To add a device: its ids and collection in its maker's file (or a new one, listed here), a
//! reader if none speaks its protocol, and a test with a real answer.
//!
//! What may be sent, and to whom:
//! - Only the request each maker's own software reads the battery with. Nothing is ever set on a
//!   device, but for those of [`SWITCH`] (Razer BlackShark V2 Pro 2023 and Barracuda, Logitech G435,
//!   Turtle Beach Stealth 700 Gen 3): their receiver only tells it in another mode, so they are
//!   listed without it until the widget's option (`modeSwitch`) is on.
//! - Only to that maker's USB ids, or (`ANY`) to a receiver whose collection has exactly the page,
//!   usage and report lengths of a chip several brands use, never to one of [`never`].
//! - One that never answers is asked less and less often ([`Asked`]).
//!
//! Bytes are counted from the report id where the collection has them, else from the first byte
//! after it.
mod airoha;
mod ajazz;
mod akko;
mod alienware;
mod areson;
mod asus;
mod atk;
mod attackshark;
mod bigbigwon;
mod by;
mod cherry;
mod compx;
mod coolermaster;
mod corsair;
mod dareu;
mod dareu_kb;
mod darmoshark;
mod delux;
mod drivercore;
mod eightbitdo;
mod endgame;
mod epos;
mod evision;
mod evmouse;
mod eweadn;
mod ffb5;
mod finalmouse;
mod flydigi;
mod fnatic;
mod gamesir;
mod gsky;
mod headsets;
pub(super) mod hidpp;
mod hori;
mod hyperx;
mod ichip;
mod ikbc;
mod jabra;
mod jbl;
mod keychron;
mod lenovo;
mod lofree;
mod logitech;
mod machenike;
mod mchose;
mod mchose_kb;
mod msi;
mod ninjutso;
mod nintendo;
mod nuphy;
mod nzxt;
mod pulsar;
mod rapoo;
mod razer;
mod realtek;
pub(super) mod rk;
mod roccat;
mod rongyuan;
mod scyrox;
mod semico;
mod sinowealth;
mod sonix;
mod sony;
mod steelseries;
mod telink;
mod turtlebeach;
mod valve;
mod vaxee;
mod vgn;
mod waizowl;
mod wobkey;
mod xiberia;
mod yjx;
mod zowie;

use super::hid::{Coll, Io};
use super::receiver::{Bat, Dev};
use crate::sources::bluetooth::BtKind::{self, Audio, Gamepad, Keyboard, Mouse, Other};
use std::collections::BTreeMap;
use std::sync::Mutex;
use std::thread::sleep;
use std::time::{Duration, Instant};

/// What a query got: None, no answer; Some(None), the receiver says its device is off (or asleep,
/// or gives no level now); else the battery.
type Got = Option<Option<Bat>>;
const OFF: Got = Some(None);

/// `p` %; over 100 it isn't an answer.
fn pct(p: u8, charging: bool) -> Got {
    (p <= 100).then_some(Some((p, charging, false)))
}

/// One of a gauge's few steps as a percentage.
fn steps(v: u8, charging: bool, lo: u8, hi: u8) -> Got {
    let p = (u32::from(v.clamp(lo, hi) - lo) * 100 / u32::from(hi - lo)) as u8;
    Some(Some((p, charging, false)))
}

fn ms(n: u64) {
    sleep(Duration::from_millis(n));
}

fn sum(b: &[u8]) -> u8 {
    b.iter().fold(0, |a, &x| a.wrapping_add(x))
}

fn xor(b: &[u8]) -> u8 {
    b.iter().fold(0, |a, &x| a ^ x)
}

/// CRC-16/XMODEM.
fn xmodem(b: &[u8]) -> u16 {
    b.iter().fold(0, |c, &x| (0..8).fold(c ^ (u16::from(x) << 8), |c, _| if c & 0x8000 == 0 { c << 1 } else { (c << 1) ^ 0x1021 }))
}

/// One device behind a USB one.
pub(super) struct Hit {
    pub slot: u8,
    pub name: Option<String>,
    pub kind: Option<BtKind>,
    pub bat: Option<Bat>,
}

/// A USB device's readings.
pub(super) struct Read {
    pub hits: Vec<Hit>,
    /// It's a receiver for several devices: the ones missing from `hits` are off or asleep.
    pub shared: bool,
}

/// How a family of devices is recognised and asked.
struct Fam {
    /// Its USB vendor, [`ANY`] for a chip many brands use.
    vid: u16,
    /// Its products; empty: all of the vendor's.
    pids: &'static [u16],
    coll: fn(&Coll) -> bool,
    /// What they are (Other: as their collections say).
    kind: BtKind,
    /// Seconds between queries at least: a headset that drops its link when asked too often, a
    /// keyboard a query keeps awake.
    every: u64,
    ask: fn(&Io, &Dev) -> Got,
}

const ANY: u16 = 0;

const fn fam(vid: u16, pids: &'static [u16], coll: fn(&Coll) -> bool, kind: BtKind, ask: fn(&Io, &Dev) -> Got) -> Fam {
    Fam { vid, pids, coll, kind, every: 0, ask }
}

/// Never asked by an `ANY` family: makers with their own protocol on the same layouts, and
/// receivers known to misbehave with a foreign query.
fn never(vid: u16, pid: u16) -> bool {
    matches!(vid, 0x046D | 0x054C | 0x045E | 0x057E | 0x1532 | 0x1038 | 0x0B05 | 0x1B1C | 0x258A | 0x03F0 | 0x0951 | 0x413C | 0x372E)
        || matches!((vid, pid), (0x0ECB, 0x20D9) | (0x1915, 0xAC0B) | (0x040B, 0x0897) | (0x10D6, 0x4801 | 0x4802) | (0x1A2C, 0x7FFF))
}

/// A collection's page, usage, and input and output report lengths.
fn lay(c: &Coll, page: u16, usage: u16, i: u16, o: u16) -> bool {
    c.is(page, usage) && (c.in_len, c.out_len) == (i, o)
}

/// A maker's own collection with room for `n`-byte queries.
fn vendor(c: &Coll, n: u16) -> bool {
    c.page >= 0xFF00 && c.out_len >= n && c.in_len > 0
}

/// `mv` on curve `c` (mV, % from 100 down; the voltage rising or falling with the charge),
/// linear between its points; past its ends, the nearer end's %.
fn curve(mv: u16, c: &[(u16, u8)]) -> u8 {
    let mv = i32::from(mv);
    for w in c.windows(2) {
        let [(hv, hp), (lv, lp)] = [w[0], w[1]].map(|(v, p)| (i32::from(v), i32::from(p)));
        if (hv.min(lv)..=hv.max(lv)).contains(&mv) {
            return (lp + (mv - lv) * (hp - lp) / (hv - lv)) as u8;
        }
    }
    let (a, z) = (c[0], c[c.len() - 1]);
    if mv.abs_diff(a.0.into()) < mv.abs_diff(z.0.into()) { a.1 } else { z.1 }
}

/// A lithium cell's charge from its voltage (mV), estimated (0x1001).
/// ponytail: one curve for every cell; a device's own curve (G HUB has them) if it reads off.
fn volt_pct(mv: u16) -> u8 {
    curve(mv, &[(4186, 100), (4067, 90), (3989, 80), (3922, 70), (3859, 60), (3811, 50), (3778, 40), (3751, 30), (3717, 20), (3671, 10), (3646, 5), (3579, 2), (3500, 0)])
}

/// Every family, a file per maker or chip. The order counts only among those of one vendor id.
const FAMS: &[&[Fam]] = &[
    sony::FAMS,
    logitech::FAMS,
    razer::FAMS,
    steelseries::FAMS,
    corsair::FAMS,
    hyperx::FAMS,
    jabra::FAMS,
    airoha::FAMS,
    roccat::FAMS,
    xiberia::FAMS,
    epos::FAMS,
    headsets::FAMS,
    jbl::FAMS,
    turtlebeach::FAMS,
    atk::FAMS,
    compx::FAMS,
    pulsar::FAMS,
    vaxee::FAMS,
    vgn::FAMS,
    scyrox::FAMS,
    waizowl::FAMS,
    darmoshark::FAMS,
    drivercore::FAMS,
    areson::FAMS,
    dareu::FAMS,
    endgame::FAMS,
    finalmouse::FAMS,
    attackshark::FAMS,
    rapoo::FAMS,
    mchose::FAMS,
    delux::FAMS,
    telink::FAMS,
    evmouse::FAMS,
    eweadn::FAMS,
    coolermaster::FAMS,
    fnatic::FAMS,
    lenovo::FAMS,
    machenike::FAMS,
    msi::FAMS,
    zowie::FAMS,
    nzxt::FAMS,
    ninjutso::FAMS,
    sinowealth::FAMS,
    yjx::FAMS,
    realtek::FAMS,
    ajazz::FAMS,
    ffb5::FAMS,
    keychron::FAMS,
    alienware::FAMS,
    cherry::FAMS,
    by::FAMS,
    rk::FAMS,
    sonix::FAMS,
    semico::FAMS,
    nuphy::FAMS,
    akko::FAMS,
    dareu_kb::FAMS,
    gsky::FAMS,
    ichip::FAMS,
    ikbc::FAMS,
    lofree::FAMS,
    mchose_kb::FAMS,
    wobkey::FAMS,
    evision::FAMS,
    eightbitdo::FAMS,
    gamesir::FAMS,
    flydigi::FAMS,
    bigbigwon::FAMS,
    hori::FAMS,
    nintendo::FAMS,
    valve::FAMS,
];

/// The families whose receiver only tells the battery in another mode, which each read puts it in:
/// asked only when the widget's option says so, and never often.
const SWITCH: &[&[Fam]] = &[razer::SWITCH, logitech::SWITCH, turtlebeach::SWITCH];

/// `switch`: [`SWITCH`]'s too.
fn all(switch: bool) -> impl Iterator<Item = &'static Fam> {
    FAMS.iter().chain(SWITCH.iter().filter(move |_| switch)).copied().flatten()
}

/// A product of vendor `f.vid` the family doesn't speak for: another of its maker's protocols.
fn other(f: &Fam, d: &Dev) -> bool {
    match f.vid {
        ANY => never(d.vid, d.pid) || matches!(d.vid, 0x36F9 | 0x046A | 0x38EE | 0x10F5) || (d.vid, d.pid) == (0x320F, 0x22A0),
        // Keyboards.
        0x3710 => matches!(d.pid >> 8, 0x24 | 0x25 | 0x86 | 0xF0),
        0x3554 => f.pids.is_empty() && matches!(d.pid, 0xFA08 | 0xFA09 | 0xFA0A | 0xFB40),
        0x0B0E => matches!(d.pid, 0x1000..=0x115F | 0xA700..=0xA7FF | 0xAE00..=0xAEFF),
        _ => false,
    }
}

/// The families `d` belongs to, with its collections to ask.
fn fams(d: &Dev, switch: bool) -> impl Iterator<Item = (&'static Fam, &Coll)> {
    let boot = ["boot", "dfu", "firmware", "upgrade", " isp", " ota"].iter().any(|w| d.name.to_lowercase().contains(w));
    // A maker's own families go first: one of them, and no shared chip's is tried.
    let own = all(switch).any(|f| f.vid == d.vid && (f.pids.is_empty() || f.pids.contains(&d.pid)) && !other(f, d) && d.colls.iter().any(|c| (f.coll)(c)));
    let vid = if own { d.vid } else { ANY };
    all(switch)
        .filter(move |f| !boot && f.vid == vid && (f.pids.is_empty() || f.pids.contains(&d.pid)) && !other(f, d))
        // The last interface first: where two have the same collection, the first one refuses.
        .flat_map(move |f| d.colls.iter().rev().filter(move |c| (f.coll)(c)).map(move |c| (f, c)))
}

/// What `d` is, when its family says it better than its collections (a mouse receiver that starts
/// with a keyboard).
pub(super) fn kind(d: &Dev) -> Option<BtKind> {
    if d.vid == 0x0B05 {
        return asus::kind(d.pid);
    }
    fams(d, true).map(|(f, _)| f.kind).find(|&k| k != Other)
}

/// Whether its battery can only be read in another mode of its receiver ([`SWITCH`]).
pub(super) fn switched(d: &Dev) -> bool {
    fams(d, false).next().is_none() && fams(d, true).next().is_some()
}

/// When a USB device was last asked, how many times in a row it didn't answer, whether it ever has,
/// and whether it told a battery then (else it's off).
struct Asked {
    at: Instant,
    silent: u32,
    ever: bool,
    on: bool,
}
static ASKED: Mutex<BTreeMap<String, Asked>> = Mutex::new(BTreeMap::new());

/// Whether it's too soon to ask again: `every` seconds (a minute at most while it's off, unless
/// it's one to `switch`), and one that has never answered (a wired mouse, a model with another
/// protocol, one asleep since Z LAG Dock started) after as many minutes as times it was silent, 5 at
/// most: one that wakes up soon shows its battery.
fn wait(a: &Asked, every: u64, switch: bool, now: Instant) -> bool {
    let every = if a.on || switch { every } else { every.min(60) };
    let back = if a.ever { 0 } else { u64::from(a.silent.min(5)) * 60 };
    now.saturating_duration_since(a.at) < Duration::from_secs(every.max(back))
}

/// Forgets the devices unplugged: plugged in again, they are asked at once.
pub(super) fn keep(present: &[String]) {
    ASKED.lock().unwrap_or_else(|e| e.into_inner()).retain(|k, _| present.contains(k));
}

/// The battery of `d`, or of the devices behind it. None: nothing of its (no family of these, no
/// answer, or not asked now). `switch`: also those of [`SWITCH`].
pub(super) fn read(d: &Dev, switch: bool) -> Option<Read> {
    let shared: Option<fn(&Dev) -> Option<Vec<Hit>>> = match (d.vid, d.pid) {
        (0x0B05, _) => Some(asus::rog),
        (0x1532, 0x00CF) => Some(razer::flux),
        (0x1B1C, _) if d.colls.iter().any(corsair::bragi_c) => Some(corsair::bragi),
        (v, p) if rongyuan::RONGYUAN.contains(&(u32::from(v) << 16 | u32::from(p))) => Some(rongyuan::rongyuan),
        _ => None,
    };
    let every = fams(d, switch).map(|(f, _)| f.every).max();
    if shared.is_none() && every.is_none() {
        return None;
    }
    let now = Instant::now();
    let one = |bat| Read { hits: vec![Hit { slot: 0, name: None, kind: None, bat }], shared: false };
    if let Some(a) = ASKED.lock().unwrap_or_else(|e| e.into_inner()).get(&d.usb)
        && wait(a, every.unwrap_or(0), switch && switched(d), now)
    {
        // Off when it was asked: still off.
        return (shared.is_none() && a.ever && a.silent == 0 && !a.on).then(|| one(None));
    }
    let r = match shared {
        Some(f) => f(d).map(|hits| Read { hits, shared: true }),
        None => fams(d, switch).find_map(|(f, c)| (f.ask)(&Io::open(c)?, d)).map(one),
    };
    let mut asked = ASKED.lock().unwrap_or_else(|e| e.into_inner());
    let a = asked.entry(d.usb.clone()).or_insert(Asked { at: now, silent: 0, ever: false, on: false });
    a.at = now;
    a.on = r.as_ref().is_some_and(|r| r.hits.iter().any(|h| h.bat.is_some()));
    match r {
        Some(_) => (a.silent, a.ever) = (0, true),
        None => a.silent += 1,
    }
    r
}

/// Makers whose devices' USB names don't say it ("2.4G Wireless Receiver").
const MAKERS: &[(u16, &str)] = &[
    (0x03F0, "HyperX"),
    (0x04A5, "ZOWIE"),
    (0x057E, "Nintendo"),
    (0x0951, "HyperX"),
    (0x0B05, "ASUS ROG"),
    (0x0B0E, "Jabra"),
    (0x0DB0, "MSI"),
    (0x0ECB, "JBL"),
    (0x0F0D, "HORI"),
    (0x1038, "SteelSeries"),
    (0x10F5, "Turtle Beach"),
    (0x1395, "EPOS"),
    (0x1532, "Razer"),
    (0x19F5, "NuPhy"),
    (0x1B1C, "Corsair"),
    (0x1D57, "Attack Shark"),
    (0x1E71, "NZXT"),
    (0x1E7D, "ROCCAT"),
    (0x249A, "Ajazz"),
    (0x24AE, "Rapoo"),
    (0x2516, "Cooler Master"),
    (0x25A7, "Redragon"),
    (0x260D, "DAREU"),
    (0x28DE, "Steam Controller"),
    (0x291D, "MCHOSE"),
    (0x2D99, "Edifier"),
    (0x2DC8, "8BitDo"),
    (0x2E3C, "Royal Kludge"),
    (0x2F0E, "FNATIC"),
    (0x3057, "VAXEE"),
    (0x3142, "FIFINE"),
    (0x3329, "Audeze"),
    (0x3367, "Endgame Gear"),
    (0x33E4, "G-Wolves"),
    (0x3434, "Keychron"),
    (0x34F0, "Skullcandy"),
    (0x3537, "GameSir"),
    (0x35BB, "HECATE"),
    (0x35D8, "MOONDROP"),
    (0x361D, "Finalmouse"),
    (0x362D, "Lemokey"),
    (0x363C, "Ajazz"),
    (0x36A7, "WLMouse"),
    (0x36BC, "Fractal"),
    (0x36F9, "XIBERIA"),
    (0x3710, "Pulsar"),
    (0x3738, "ENDORFY"),
    (0x373B, "ATK"),
    (0x373E, "LAMZU"),
    (0x3770, "Hitscan"),
    (0x37B0, "LAMZU"),
    (0x37D7, "Flydigi"),
    (0x3837, "MCHOSE"),
    (0x388D, "Lofree"),
    (0x38A6, "AULA"),
    (0x38B1, "iKF"),
    (0x38EE, "Akko"),
    (0x391D, "VGN"),
    (0x395A, "Scyrox"),
    (0x413D, "BIGBIG WON"),
    (0x41E4, "MCHOSE"),
    (0x5253, "MCHOSE"),
    (0x9886, "ASTRO"),
    (0xE2B7, "MOJHON"),
];

/// A device's USB name as its user knows it: without what its receiver adds ("DeathAdder V2 Pro
/// Dongle"), and its maker's where it only says that it is a receiver.
pub(super) fn nice(name: &str, vid: u16) -> String {
    if (vid, name) == (0x054C, "Wireless Controller") {
        return "PlayStation Controller".into();
    }
    const RADIO: &[&str] = &["dongle", "receiver", "transmitter", "2.4g", "2.4ghz", "(wired)", "(wireless)"];
    const GENERIC: &[&str] = &[
        "usb", "wireless", "wired", "gaming", "mouse", "keyboard", "headset", "headphone", "device", "composite", "hid", "nano", "adapter", "audio", "1k", "2k", "4k", "8k", "2.4", "ghz", "rf",
    ];
    let is = |set: &[&str], w: &str| set.contains(&w.to_lowercase().as_str());
    let mut words: Vec<&str> = name.split_whitespace().collect();
    while words.len() > 1 && words.last().is_some_and(|w| is(RADIO, w)) {
        words.pop();
    }
    if name.starts_with("USB ") && name.contains(':') || words.iter().all(|w| is(RADIO, w) || is(GENERIC, w)) {
        return MAKERS.iter().find(|m| m.0 == vid).map_or(name, |m| m.1).into();
    }
    words.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dev(vid: u16, pid: u16, name: &str, colls: &[(u16, u16, u16, u16, u16)]) -> Dev {
        let colls = colls.iter().map(|&(page, usage, in_len, out_len, feat_len)| Coll { page, usage, in_len, out_len, feat_len, ..Default::default() }).collect();
        Dev { usb: String::new(), vid, pid, name: name.into(), colls }
    }

    /// Who is asked what: a maker's own protocol before a shared chip's, and nothing foreign.
    #[test]
    fn who_is_asked() {
        let kind_of = |vid, pid, name: &str, c: &[_]| kind(&dev(vid, pid, name, c));
        let (compx, airoha) = ((0xFF02, 2, 17, 17, 0), (0xFF13, 1, 62, 62, 0));
        // A mouse receiver that starts with a keyboard, of a brand Z LAG Dock doesn't know.
        assert_eq!(kind_of(0x1234, 1, "2.4G Receiver", &[(1, 6, 9, 0, 0), compx]), Some(Mouse));
        assert_eq!(kind_of(0x1234, 1, "Headset", &[airoha]), Some(Audio));
        // The same collections on makers with their own protocol, on a bootloader, on a near miss.
        assert_eq!(kind_of(0x03F0, 1, "Headset", &[airoha]), None);
        assert_eq!(kind_of(0x1234, 1, "Compx DFU", &[compx]), None);
        assert_eq!(kind_of(0x1234, 1, "Mouse", &[(0xFF02, 2, 18, 17, 0)]), None);
        // Royal Kludge's keyboards share Glorious's vendor id and feature length: never asked.
        assert_eq!(fams(&dev(0x258A, 0x0150, "Gaming KB", &[(0xFF00, 1, 0, 0, 65), (0xFFFF, 0, 0, 0, 65), compx]), false).count(), 0);
        assert_eq!(kind_of(0x258A, 0x2022, "Model O Wireless", &[(0xFF00, 1, 0, 0, 65)]), Some(Mouse));
        // A BY keyboard's receiver isn't a Compx mouse's.
        assert_eq!(kind_of(0x3554, 0xFA09, "2.4G Wireless Receiver", &[(0xFF02, 2, 20, 20, 0)]), Some(Keyboard));
        // XIBERIA's chip answers the same request as others with the level elsewhere: only its own.
        assert_eq!(fams(&dev(0x36F9, 1, "Headset", &[(0xFF90, 1, 64, 64, 0)]), false).count(), 1);
    }

    /// A BlackShark V2 Pro 2023 is known for a headset, and asked only when the option says so.
    #[test]
    fn asked_to_switch() {
        let d = dev(0x1532, 0x0555, "Razer BlackShark V2 Pro 2.4", &[(0x0C, 1, 2, 0, 0), (0xFF00, 1, 64, 64, 0)]);
        assert_eq!((kind(&d), switched(&d), fams(&d, false).count(), fams(&d, true).count()), (Some(Audio), true, 0, 1));
        // A BlackShark V3 needs no switch.
        assert!(!switched(&dev(0x1532, 0x0577, "Razer BlackShark V3 Pro", &[(0xFF14, 1, 64, 64, 0)])));
    }

    #[test]
    fn sums() {
        assert_eq!(xmodem(b"123456789"), 0x31C3);
    }

    #[test]
    fn names() {
        assert_eq!(nice("DeathAdder V2 Pro Dongle", 0x1532), "DeathAdder V2 Pro");
        assert_eq!(nice("2.4G Wireless Receiver", 0x1D57), "Attack Shark");
        assert_eq!(nice("2.4G Wireless Receiver", 0x1234), "2.4G Wireless Receiver");
        assert_eq!(nice("USB 3710:5406", 0x3710), "Pulsar");
        assert_eq!(nice("G733 Gaming Headset", 0x046D), "G733 Gaming Headset");
        assert_eq!(nice("Gaming KB", 0x258A), "Gaming KB");
        assert_eq!(nice("", 0x1532), "Razer");
    }

    #[test]
    fn levels() {
        assert_eq!(pct(101, false), None);
    }

    /// One that never answered is asked less and less often; one that has, always.
    #[test]
    fn backs_off() {
        let now = Instant::now() + Duration::from_secs(10_000);
        let a = |mins: u64, silent, ever| Asked { at: now - Duration::from_secs(mins * 60), silent, ever, on: true };
        assert!(!wait(&a(2, 1, false), 0, false, now) && wait(&a(2, 5, false), 0, false, now) && !wait(&a(15, 99, false), 0, false, now));
        assert!(!wait(&a(2, 99, true), 0, false, now) && wait(&a(2, 0, true), 600, false, now));
        // Off: not left for so long, unless it has to be switched.
        let off = Asked { on: false, ..a(2, 0, true) };
        assert!(!wait(&off, 600, false, now) && wait(&off, 600, true, now));
    }
}
