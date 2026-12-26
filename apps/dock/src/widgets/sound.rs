//! The sound type (options/sound.json): not a widget of its own but the tray's volume icon
//! (widgets/mod.rs `HOSTED`; its options are `traySystem.volume.opts`). The icon itself, in the tray
//! or taken out onto the bar, is Windows' own (tray.rs, with the volume beside it if asked; its
//! clicks and wheel are the tray's: [`look`]). This draws its hover panel: the output in use (a
//! dropdown to pick another, as Windows 10's flyout), the master slider, the mic and the per-app
//! mixer, every part of it switchable.
//! Volume / mutes arrive as `Event::Sound` (zlagdock_core::media::volume pushes them on Windows' notifications,
//! never polled). Devices and apps have no events: they are read (on the worker) when the pointer
//! comes onto the icon and again on every pushed change while the popover can be up.
//! Every COM call (reads, writes, output switch) runs on one worker thread per icon; its answers
//! come back through an `Inbox`, with the apps' icons (their exe's, `shell::apps::source_icon`)
//! resampled into one atlas there. The popover's geometry, hover and hit areas live only in
//! sound.slint (`SoundPop`), whose TouchAreas send `action(id, v)`s (`pop_action`: ids documented
//! there); `pop_input` tracks whether the pointer is on the popover and takes its wheel: over the
//! mixer, when it has more apps than it shows (option `appsRows`), the wheel scrolls it, one app a
//! notch; elsewhere it's the volume's (option `wheel`).
use super::cols::{self, MAX_H, Room, block, high, wide};
use std::cell::Cell;
use super::schema::Schema;
use super::{IconLook, IconText, Inbox, PopView, WIn, Widget, data, text_w};
use crate::lang::is_es;
use crate::platform::resample;
use crate::ui::WData;
use zlagdock_core::bus::Event;
use zlagdock_core::media::volume::{self, App, Device, Sound};
use zlagdock_core::settings::{Settings, WidgetInstance};
use zlagdock_core::shell::{apps, sysicons};
use serde_json::Value;
use slint::{Image, Rgba8Pixel, SharedPixelBuffer};
use std::collections::HashMap;
use std::sync::LazyLock;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

/// This type's options (Settings reads the same file).
static OPTS: LazyLock<Schema> = LazyLock::new(|| Schema::parse(include_str!("options/sound.json")));

/// This type's options.json (Settings' Tray page fills an icon's options in with it).
pub(crate) fn schema() -> &'static Schema {
    &OPTS
}

pub fn new(_inst: &WidgetInstance) -> Option<Box<dyn Widget>> {
    let (tx, rx) = channel();
    let w = SoundW::make(tx, false);
    let i = w.inbox.clone();
    std::thread::spawn(move || worker(rx, i));
    _ = w.tx.send(Cmd::Fetch(false)); // the first reading; it also starts the core's event thread
    Some(Box::new(w))
}

/// Settings' preview (widgets/mod.rs `Sample`): the panel on [`sample`] and the icon as the tray
/// draws it. No worker: nothing reads or sets the sound (what it sends goes nowhere).
pub fn demo(_inst: &WidgetInstance) -> Box<dyn Widget> {
    Box::new(SoundW::make(channel().0, true))
}

/// An invented state: 60 %, two outputs, two apps and the system sounds (none with an icon).
fn sample(es: bool) -> Sound {
    let dev = |id: &str, name: &str, active| Device { id: id.into(), name: name.into(), active };
    let app = |name: &str, label: &str, volume| App { name: name.into(), label: label.into(), path: String::new(), volume, muted: false };
    Sound {
        volume: 0.6,
        muted: false,
        mic_muted: Some(false),
        mic_apps: Vec::new(),
        devices: vec![dev("speakers", if es { "Altavoces" } else { crate::lang::en("Speakers") }, true), dev("headphones", if es { "Auriculares" } else { crate::lang::en("Headphones") }, false)],
        apps: vec![app("browser", if es { "Navegador" } else { crate::lang::en("Browser") }, 0.8), app("music", if es { "Música" } else { crate::lang::en("Music") }, 0.45), app("", "", 1.0)],
    }
}

enum Cmd {
    /// Read the state (true: with devices and apps).
    Fetch(bool),
    Set { mic: bool, app: Option<String>, volume: Option<f32>, muted: Option<bool> },
    Output(String),
}

/// A burst (slider drag, wheel) leaves several Sets for the same target: merge them, the later
/// value wins. Fetches merge too (details if any asked for them).
fn coalesce(cmds: Vec<Cmd>) -> Vec<Cmd> {
    let mut out: Vec<Cmd> = Vec::with_capacity(cmds.len());
    for c in cmds {
        match c {
            Cmd::Set { mic, app, volume, muted } => {
                let old = out.iter_mut().find_map(|o| match o {
                    Cmd::Set { mic: m, app: a, volume, muted } if *m == mic && *a == app => Some((volume, muted)),
                    _ => None,
                });
                match old {
                    Some((v, m)) => {
                        *v = volume.or(*v);
                        *m = muted.or(*m);
                    }
                    None => out.push(Cmd::Set { mic, app, volume, muted }),
                }
            }
            Cmd::Fetch(d) => match out.iter_mut().find_map(|o| if let Cmd::Fetch(x) = o { Some(x) } else { None }) {
                Some(x) => *x |= d,
                None => out.push(Cmd::Fetch(d)),
            },
            o => out.push(o),
        }
    }
    out
}

/// The apps' icons: one `px`-square cell per app of `Sound::apps`, in its order, stacked
/// vertically (SoundPop clips each out of `d.img`), and which apps have one.
struct Icons {
    px: u32,
    has: Vec<bool>,
    atlas: Option<SharedPixelBuffer<Rgba8Pixel>>,
}

/// A worker's reading (`details`: with devices and apps, and then the apps' icons too).
struct Got {
    details: bool,
    s: Sound,
    icons: Option<Icons>,
}

/// Size of an app's icon in the popover, logical px.
const ICON: f32 = 16.0;

fn worker(rx: Receiver<Cmd>, inbox: Inbox<Got>) {
    // Drawn 1:1 (platform/resample.rs) at the system DPI, like the media widget's atlas.
    let k = (unsafe { windows::Win32::UI::HiDpi::GetDpiForSystem() } as f32 / 96.0).max(1.0);
    let px = (ICON * k).round() as u32;
    // Each exe's icon, resampled to `px` once (None: it has none).
    let mut cache: HashMap<String, Option<Vec<u8>>> = HashMap::new();
    let mut fetch = |details: bool| {
        if let Some(s) = volume::sound_state(details) {
            let icons = details.then(|| icons(&s.apps, px, &mut cache));
            inbox.put(Got { details, s, icons });
        }
    };
    // Ends when the widget (the Sender) is dropped.
    while let Ok(first) = rx.recv() {
        let mut batch = vec![first];
        batch.extend(rx.try_iter());
        for c in coalesce(batch) {
            match c {
                Cmd::Fetch(d) => fetch(d),
                Cmd::Set { mic, app, volume, muted } => volume::sound_set(if mic { volume::Target::Mic } else { volume::Target::Output }, app, volume, muted),
                Cmd::Output(id) => {
                    _ = volume::sound_output(id);
                    fetch(true);
                }
            }
        }
    }
}

/// The atlas of the icons of `list`'s apps. Exes not seen before are read on a thread of their
/// own: the shell wants an STA, this worker's COM is volume.rs's MTA.
fn icons(list: &[App], px: u32, cache: &mut HashMap<String, Option<Vec<u8>>>) -> Icons {
    let new: Vec<String> = list.iter().filter(|a| !a.path.is_empty() && !cache.contains_key(&a.path)).map(|a| a.path.clone()).collect();
    if !new.is_empty() {
        let got = std::thread::spawn(move || new.into_iter().map(|p| (apps::source_icon(&p), p)).collect::<Vec<_>>()).join().unwrap_or_default();
        for (icon, path) in got {
            let cell = icon.map(|i| {
                let (w, h, rgba) = &*i;
                resample::resize(rgba, *w, *h, px, px).as_bytes().to_vec()
            });
            cache.insert(path, cell);
        }
    }
    let has: Vec<bool> = list.iter().map(|a| matches!(cache.get(&a.path), Some(Some(_)))).collect();
    let atlas = has.contains(&true).then(|| {
        let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(px, px * list.len() as u32);
        let cell = (px * px * 4) as usize;
        let bytes = buf.make_mut_bytes();
        for (i, a) in list.iter().enumerate() {
            if let Some(Some(c)) = cache.get(&a.path) {
                bytes[i * cell..][..cell].copy_from_slice(c);
            }
        }
        buf
    });
    Icons { px, has, atlas }
}

/// The panel's options (options/sound.json, `hover`; the icon's own, at the top
/// level, are [`look`]'s). A missing key or a wrong type keeps its default.
#[derive(Clone, Debug, PartialEq)]
struct Opts {
    hover: Hover,
}

#[derive(Clone, Debug, PartialEq)]
struct Hover {
    /// The header: the output in use.
    head: bool,
    /// The master block: the speaker mutes on click, the slider, the number; the block is there
    /// if any is on.
    mute: bool,
    slider: bool,
    value: bool,
    /// The list of outputs to pick from (with more than one).
    devices: bool,
    mic: bool,
    apps: bool,
    app_mute: bool,
    app_value: bool,
    /// 0 = all.
    apps_max: usize,
    /// Apps the mixer shows at once: more scroll.
    apps_rows: usize,
    wheel: bool,
    step: f32,
    /// The footer's link to Windows' volume settings.
    link: bool,
}

impl Hover {
    fn master(&self) -> bool {
        self.mute || self.slider || self.value
    }
}

/// The volume icon's look and wheel (tray.rs, in the tray and taken out): option `text` (none,
/// value: the volume beside it), `wheel` and its `wheelStep` (%).
pub(super) fn look(opts: &Value) -> IconLook {
    let o = OPTS.read(opts);
    let text = if o.str("text") == "value" { IconText::Beside } else { IconText::None };
    IconLook { text, wheel: o.flag("wheel").then(|| o.num("wheelStep") / 100.0), ..IconLook::default() }
}

fn parse(opts: &Value) -> Opts {
    let o = OPTS.read(opts);
    let h = o.obj("hover");
    Opts {
        hover: Hover {
            head: h.flag("head"),
            mute: h.flag("mute"),
            slider: h.flag("slider"),
            value: h.flag("value"),
            devices: h.flag("devices"),
            mic: h.flag("mic"),
            apps: h.flag("apps"),
            app_mute: h.flag("appMute"),
            app_value: h.flag("appValue"),
            apps_max: h.num("appsMax") as usize,
            apps_rows: h.num("appsRows") as usize,
            wheel: h.flag("wheel"),
            step: h.num("wheelStep") / 100.0,
            link: h.flag("link"),
        },
    }
}

// Popover layout (px, content box), Windows' volume flyout: one column of sections split by a rule
// (`SEC_GAP` under the section above, the next one `SEC_GAP` under it):
//   the output and the master volume: the output in use, as a dropdown (`COMBO`, WinUI's ComboBox:
//     32 px, its text 12 px in, the chevron 14 px from the right) with several outputs, else a
//     20 px header naming it; opened, the outputs' list floats under it, over the rest (`DEV` a
//     row, inside a box with 2 px around them, the one in use picked): nothing moves or resizes
//     when it opens, so the combo stays under the pointer (click, click: open, closed). It gets the
//     panel's height below the combo (more outputs scroll in it), at least `LIST_MIN` rows' worth;
//     then a `ROW`: a 32 px button (the speaker: mutes),
//     the slider, the number at the right; and the mic's `ROW` (a switch);
//   the mixer: a `CAPTION` ("Mezclador de volumen") over a viewport of `apps_rows` apps (fewer when
//     the panel would pass MAX_H), `APP_H` each: its name, then a row like the master's (the app's
//     icon is the button). More apps scroll (Rust keeps the offset, the wheel moves it): the
//     scrollbar gets a `LANE` of its own at the right, so it never covers the numbers;
//   the footer (widgets::FOOT_H), "Más opciones de configuración del volumen".
const POP_W: f32 = 260.0;
const HEAD: f32 = 20.0;
const COMBO: f32 = 32.0;
const DEV: f32 = 30.0;
/// The open list's rows the panel always has room for under the combo (a shorter panel grows).
const LIST_MIN: usize = 3;
const ROW: f32 = 32.0;
const CAPTION: f32 = 22.0;
const APP_NAME: f32 = 16.0;
const APP_H: f32 = APP_NAME + ROW;
/// Between two parts of a section / around the rule between sections.
const IN_GAP: f32 = 4.0;
const SEC_GAP: f32 = 6.0;
/// The footer's distance from what's above it (its band's rule is the section's).
const FOOT_GAP: f32 = 6.0;
/// The scrollbar's lane, when the mixer scrolls.
const LANE: f32 = 10.0;

/// Windows' volume settings (the footer).
const SETTINGS: &str = "ms-settings:apps-volume";

/// What names the output in use at the top.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Head {
    None,
    /// A line naming it (one output, or the dropdown off).
    Name,
    /// A dropdown to pick another; `true`: open, the list under it.
    Pick(bool),
}

/// The panel's places (`y` −1: not shown).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Geo {
    head: f32,
    /// The open dropdown's list (it floats over the rest: nothing else moves for it), its rows in
    /// view and how far it scrolls.
    list: f32,
    list_rows: usize,
    list_max: f32,
    master: f32,
    mic: f32,
    /// The mixer's caption (its viewport `CAPTION` under it).
    mix: f32,
    foot: f32,
    /// The rule between the sections (−1: none).
    rule: f32,
    /// Apps the viewport shows, and how far it can scroll (0: it doesn't).
    rows: usize,
    max_scroll: f32,
    h: f32,
}

impl Geo {
    /// The mixer's viewport: y and height.
    fn view(&self) -> (f32, f32) {
        (self.mix + CAPTION, self.rows as f32 * APP_H)
    }

    /// Whether content y `y` is on the open list.
    fn on_list(&self, y: f32) -> bool {
        self.list >= 0.0 && y >= self.list && y < self.list + list_h(self.list_rows)
    }
}

/// Stacks the sections (`group`: which section a part is in; a new one starts after a rule).
struct Stack {
    y: f32,
    last: Option<u8>,
    rules: Vec<f32>,
}

impl Stack {
    fn put(&mut self, on: bool, group: u8, h: f32) -> f32 {
        if !on {
            return -1.0;
        }
        match self.last {
            None => {}
            Some(g) if g == group => self.y += IN_GAP,
            Some(_) => {
                self.y += SEC_GAP;
                self.rules.push(self.y);
                self.y += 1.0 + SEC_GAP;
            }
        }
        let at = self.y;
        self.y += h;
        self.last = Some(group);
        at
    }
}

/// The open list's height for `ndev` outputs (2 px around the rows).
fn list_h(ndev: usize) -> f32 {
    ndev as f32 * DEV + 4.0
}

fn geo(o: &Hover, head: Head, has_mic: bool, ndev: usize, napps: usize) -> Geo {
    let mut st = Stack { y: 0.0, last: None, rules: Vec::new() };
    let pick = matches!(head, Head::Pick(_));
    let head_y = st.put(head != Head::None, 0, if pick { COMBO } else { HEAD });
    let master = st.put(o.master(), 0, ROW);
    let mic = st.put(has_mic, 0, ROW);
    // The viewport as tall as `apps_rows` apps, fewer if the panel would pass MAX_H (at least one).
    let rest = st.y + if st.last.is_some() { 2.0 * SEC_GAP + 1.0 } else { 0.0 } + CAPTION + if o.link { FOOT_GAP + super::FOOT_H } else { 0.0 };
    // (In a block, as many as it has room for.)
    let fit = ((block().map_or(MAX_H, |b| b.1) - rest) / APP_H).floor().max(1.0) as usize;
    let rows = napps.min(if block().is_some() { fit } else { o.apps_rows.max(1).min(fit) });
    let mix = st.put(napps > 0, 1, CAPTION + rows as f32 * APP_H);
    let mut h = st.y;
    let mut foot = if o.link {
        let at = cols::foot(if st.last.is_some() { h + FOOT_GAP } else { 0.0 });
        h = at + super::FOOT_H;
        at
    } else {
        -1.0
    };
    // The dropdown's list, 2 px under the combo, over whatever is below it down to the panel's
    // bottom; the panel the same height open or closed (room for `LIST_MIN` rows either way).
    let (mut list, mut list_rows, mut list_max) = (-1.0, 0, 0.0);
    if pick {
        let y = head_y + COMBO + 2.0;
        let need = y + list_h(ndev.min(LIST_MIN));
        if h < need {
            if foot >= 0.0 {
                foot += need - h;
            }
            h = need;
        }
        list_rows = ndev.min(((h - y - 4.0) / DEV).floor().max(1.0) as usize);
        list_max = ndev.saturating_sub(list_rows) as f32 * DEV;
        if head == Head::Pick(true) {
            list = y;
        }
    }
    let rule = st.rules.first().copied().unwrap_or(-1.0);
    let max_scroll = napps.saturating_sub(rows) as f32 * APP_H;
    Geo { head: head_y, list, list_rows, list_max, master, mic, mix, foot, rule, rows, max_scroll, h }
}

struct SoundW {
    o: Opts,
    es: bool,
    system: &'static str,
    tx: Sender<Cmd>,
    inbox: Inbox<Got>,
    s: Option<Sound>,
    /// Just changed something here: older pushes must not move the sliders back.
    busy: Instant,
    /// The pointer is on the icon.
    hovered: bool,
    /// The pointer is on the popover.
    over: bool,
    /// The popover's app icons (`Icons::atlas` as an image), their cell size, which apps have one.
    icons: Image,
    icon_px: u32,
    has_icon: Vec<bool>,
    /// The mixer's scroll (px from its top) and the last layout (`pop`'s; for the wheel and the
    /// scrollbar, which come through `&mut self`).
    scroll: Cell<f32>,
    geo: Cell<Option<Geo>>,
    /// The outputs' dropdown is open, and its list's scroll (px).
    list_open: bool,
    dev_scroll: Cell<f32>,
    /// Settings' preview ([`demo`]): on [`sample`], its card the tray's icon.
    demo: bool,
    card: WData,
}

impl SoundW {
    fn make(tx: Sender<Cmd>, demo: bool) -> SoundW {
        SoundW {
            o: parse(&Value::Null),
            es: false,
            system: "System sounds",
            tx,
            inbox: Inbox::new(),
            s: None,
            busy: Instant::now(),
            hovered: false,
            over: false,
            icons: Image::default(),
            icon_px: 0,
            has_icon: Vec::new(),
            scroll: Cell::new(0.0),
            geo: Cell::new(None),
            list_open: false,
            dev_scroll: Cell::new(0.0),
            demo,
            card: data(0.0, &[], &[]),
        }
    }
}

impl Widget for SoundW {
    fn configure(&mut self, inst: &WidgetInstance, s: &Settings) {
        self.o = parse(&inst.opts);
        self.es = is_es(&s.lang);
        self.system = if self.es { "Sonidos del sistema" } else { crate::lang::en("System sounds") };
        if self.demo {
            let n = sample(self.es);
            // As the tray's (`sound_changed`, `label_of`): the waves and the volume beside it.
            let pct = (n.volume * 100.0).round().clamp(0.0, 100.0) as u8;
            let text = if look(&inst.opts).text != IconText::None && !n.muted { format!("{pct}%") } else { String::new() };
            self.card = crate::tray::sample_card(s, "volume", sysicons::volume_icon(sysicons::volume_waves(Some(pct)), n.muted), (text, false, (0.0, 0.0)));
            self.s = Some(n);
        } else if inst.place != zlagdock_core::settings::Place::Tray && self.card.w == 0.0 {
            // Taken out on the bar: the icon holds its bubble's place before the first reading
            // (and with no output device at all), as the tray's icon does in the tray.
            self.card = crate::tray::sample_card(s, "volume", sysicons::volume_icon(sysicons::volume_waves(None), false), (String::new(), false, (0.0, 0.0)));
        }
    }

    /// No card of its own: the tray draws the icon (Settings' preview: its picture, [`demo`]).
    fn view(&self) -> WData {
        self.card.clone()
    }

    fn on_event(&mut self, ev: &Event) -> bool {
        let Event::Sound(n) = ev else { return false };
        if Instant::now() < self.busy {
            // ponytail: a push inside our own 400 ms window is dropped, so an outside change that
            // lands exactly then is missed until the next one.
            return false;
        }
        let changed = match &mut self.s {
            Some(s) => {
                let c = (s.volume, s.muted, s.mic_muted) != (n.volume, n.muted, n.mic_muted);
                (s.volume, s.muted, s.mic_muted) = (n.volume, n.muted, n.mic_muted);
                c
            }
            None => {
                self.s = Some(n.clone());
                true
            }
        };
        if self.hovered || self.over {
            // ponytail: devices / apps have no events in core: re-read on each pushed change while
            // the popover can be up (a change of only the per-app volumes elsewhere shows up on the next hover).
            _ = self.tx.send(Cmd::Fetch(true));
        }
        changed
    }

    fn next_wake(&self) -> Option<Instant> {
        self.inbox.due()
    }

    fn on_wake(&mut self) -> bool {
        let Some(Got { details, s: n, icons }) = self.inbox.take() else { return false };
        if let Some(i) = icons {
            // In the order of the apps that come with them.
            self.icons = i.atlas.map(Image::from_rgba8).unwrap_or_default();
            (self.icon_px, self.has_icon) = (i.px, i.has);
        }
        let busy = Instant::now() < self.busy;
        match &mut self.s {
            Some(s) if !details => {
                if !busy {
                    (s.volume, s.muted, s.mic_muted) = (n.volume, n.muted, n.mic_muted);
                }
            }
            Some(s) => {
                let keep = busy.then_some((s.volume, s.muted));
                *s = n;
                if let Some((v, m)) = keep {
                    (s.volume, s.muted) = (v, m);
                }
            }
            None => self.s = Some(n),
        }
        true
    }

    /// The pointer on the icon: read the devices and apps for the panel. Its clicks and wheel are
    /// the tray icon's (tray.rs).
    fn input(&mut self, ev: WIn) -> bool {
        match ev {
            WIn::Move(..) if !self.hovered => {
                self.hovered = true;
                if !self.over {
                    // A panel opening again starts at the mixer's top, its dropdown closed.
                    self.scroll.set(0.0);
                    self.list_open = false;
                }
                _ = self.tx.send(Cmd::Fetch(true));
                false
            }
            WIn::Leave => {
                self.hovered = false;
                false
            }
            _ => false,
        }
    }

    fn pop(&self, _room: &Room) -> Option<PopView> {
        let s = self.s.as_ref()?;
        let o = &self.o.hover;
        let cur = s.devices.iter().position(|d| d.active);
        // With several outputs, a dropdown picks one; else a line names the output in use.
        let head = if cur.is_none() {
            Head::None
        } else if o.devices && s.devices.len() > 1 {
            Head::Pick(self.list_open)
        } else if o.head {
            Head::Name
        } else {
            Head::None
        };
        let has_mic = o.mic && s.mic_muted.is_some();
        let napps = self.napps();
        let g = geo(o, head, has_mic, s.devices.len(), napps);
        if g.h <= 0.0 {
            return None;
        }
        self.geo.set(Some(g));
        let scroll = self.scroll.get().clamp(0.0, g.max_scroll);
        self.scroll.set(scroll);
        let dev_scroll = self.dev_scroll.get().clamp(0.0, g.list_max);
        self.dev_scroll.set(dev_scroll);
        let names: Vec<&str> = s.apps.iter().take(napps).map(|a| if a.name.is_empty() { self.system } else { a.label.as_str() }).collect();
        let es = self.es;
        let mut st: Vec<&str> = vec![cur.map_or("", |i| &s.devices[i].name)];
        st.extend(s.devices.iter().map(|d| d.name.as_str()));
        st.extend(names);
        st.push(if es { "Micrófono" } else { crate::lang::en("Microphone") });
        st.push(if es { "Mezclador de volumen" } else { crate::lang::en("Volume mixer") });
        st.push(if es { "Dispositivo de salida" } else { crate::lang::en("Output device") });
        st.push(if es { "Más opciones de configuración del volumen" } else { crate::lang::en("More volume settings") });
        let b = |v: bool| v as u8 as f32;
        let mut n = vec![
            s.volume,
            b(s.muted),
            s.devices.len() as f32,
            napps as f32,
            cur.unwrap_or(0) as f32,
            g.head,
            g.master,
            g.list,
            g.mic,
            g.mix,
            g.foot,
            g.rule,
            b(matches!(head, Head::Pick(_))),
            b(o.mute),
            b(o.slider),
            b(o.value),
            b(s.mic_muted == Some(true)),
            b(o.app_mute),
            b(o.app_value),
            self.icon_px as f32,
            text_w("100", 12.5, 600).ceil(),
            g.rows as f32,
            scroll,
            g.max_scroll,
            LANE,
            g.list_rows as f32,
            dev_scroll,
        ];
        for (i, a) in s.apps.iter().take(napps).enumerate() {
            n.extend([a.volume, b(a.muted), b(self.has_icon.get(i).copied().unwrap_or(false))]);
        }
        let mut d = data(0.0, &st, &n);
        d.img = self.icons.clone();
        Some(PopView { d, w: wide(POP_W), h: high(g.h) })
    }

    /// Where the pointer is and the wheel; clicks and drags come as `pop_action`s (a slider drag
    /// ends in Slint: on release or when the pointer leaves the popover).
    fn pop_input(&mut self, ev: WIn) -> bool {
        match ev {
            WIn::Move(..) | WIn::Down(..) => {
                self.over = true;
                false
            }
            WIn::Leave => {
                self.over = false;
                false
            }
            // While the dropdown is open the wheel is its list's (and nothing else's).
            WIn::Wheel(d, _, y) if self.list_open => d != 0 && self.geo.get().is_some_and(|g| g.on_list(y)) && self.dev_scroll_by(-(d as f32) / 120.0 * DEV),
            // With the wheel on, over an app it's that app's volume; the list scrolls from its
            // title and its scrollbar.
            WIn::Wheel(d, x, y) if d != 0 => match self.app_at(x, y).filter(|_| self.o.hover.wheel) {
                Some(i) => {
                    let v = self.s.as_ref().and_then(|s| s.apps.get(i)).map_or(0.0, |a| a.volume);
                    self.app_volume(i, v + self.o.hover.step * d.signum() as f32)
                }
                None if self.in_mixer(y) => self.scroll_by(-(d as f32) / 120.0 * APP_H),
                None if self.o.hover.wheel => self.step(self.o.hover.step, d),
                None => false,
            },
            _ => false,
        }
    }

    /// SoundPop's TouchAreas (ids and values: sound.slint's header).
    fn pop_action(&mut self, id: &str, v: f32) -> bool {
        let (id, arg) = id.split_once(':').unwrap_or((id, ""));
        let i = v as usize; // an index for "dev" / "app-mute"
        match id {
            "mute" => self.mute(),
            "mic" => self.mic(),
            "dev" => {
                self.list_open = false;
                self.pick(i);
                true
            }
            // The dropdown: open / close its list (opening, the output in use in view).
            "devs" => {
                self.list_open = !self.list_open;
                if self.list_open {
                    let at = self.s.as_ref().and_then(|s| s.devices.iter().position(|d| d.active)).unwrap_or(0);
                    let rows = self.geo.get().map_or(1, |g| g.list_rows.max(1));
                    self.dev_scroll.set(((at + 1) as f32 * DEV - rows as f32 * DEV).max(0.0));
                }
                true
            }
            "app-mute" => self.app_mute(i),
            "master" => self.volume(v),
            // The scrollbar's lane: `v` the pointer's place on it, 0..1.
            "scroll" => {
                let max = self.geo.get().map_or(0.0, |g| g.max_scroll);
                self.scroll_by(v.clamp(0.0, 1.0) * max - self.scroll.get())
            }
            "settings" => {
                apps::launch(SETTINGS.into());
                false
            }
            // Slint may write the index as "2" or "2.0".
            "app-vol" => arg.parse::<f32>().is_ok_and(|n| self.app_volume(n as usize, v)),
            _ => false,
        }
    }
}

impl SoundW {
    /// The mixer's app at content (`x`, `y`), not on the scrollbar's lane.
    fn app_at(&self, x: f32, y: f32) -> Option<usize> {
        let g = self.geo.get()?;
        let (top, h) = g.view();
        let lane = if g.max_scroll > 0.0 { LANE } else { 0.0 };
        if g.mix < 0.0 || y < top || y >= top + h || x >= wide(POP_W) - lane {
            return None;
        }
        Some(((y - top + self.scroll.get()) / APP_H) as usize).filter(|&i| i < self.napps())
    }

    /// Whether content y `y` is on the mixer (its title too) while it scrolls.
    fn in_mixer(&self, y: f32) -> bool {
        self.geo.get().is_some_and(|g| {
            let (top, h) = g.view();
            g.max_scroll > 0.0 && g.mix >= 0.0 && y >= g.mix && y < top + h
        })
    }

    /// Scroll the open list by `dy` px (within its range). True: it moved.
    fn dev_scroll_by(&self, dy: f32) -> bool {
        let max = self.geo.get().map_or(0.0, |g| g.list_max);
        let old = self.dev_scroll.get();
        let new = (old + dy).clamp(0.0, max);
        self.dev_scroll.set(new);
        new != old
    }

    /// Scroll the mixer by `dy` px (within its range). True: it moved.
    fn scroll_by(&mut self, dy: f32) -> bool {
        let max = self.geo.get().map_or(0.0, |g| g.max_scroll);
        let old = self.scroll.get();
        let new = (old + dy).clamp(0.0, max);
        self.scroll.set(new);
        new != old
    }

    /// Apps shown in the popover.
    fn napps(&self) -> usize {
        let o = &self.o.hover;
        let n = self.s.as_ref().map_or(0, |s| s.apps.len());
        if !o.apps {
            0
        } else if o.apps_max > 0 {
            n.min(o.apps_max)
        } else {
            n
        }
    }

    fn settle(&mut self) {
        self.busy = Instant::now() + Duration::from_millis(400);
    }

    /// A wheel notch (`d`: positive = up) moves the volume by `step`.
    fn step(&mut self, step: f32, d: i32) -> bool {
        match self.s.as_ref() {
            Some(s) => {
                let v = s.volume + step * d.signum() as f32;
                self.volume(v)
            }
            None => false,
        }
    }

    fn mute(&mut self) -> bool {
        let Some(s) = &mut self.s else { return false };
        s.muted = !s.muted;
        _ = self.tx.send(Cmd::Set { mic: false, app: None, volume: None, muted: Some(s.muted) });
        self.settle();
        true
    }

    fn mic(&mut self) -> bool {
        let Some(m) = self.s.as_mut().and_then(|s| s.mic_muted.as_mut()) else { return false };
        *m = !*m;
        _ = self.tx.send(Cmd::Set { mic: true, app: None, volume: None, muted: Some(*m) });
        self.settle();
        true
    }

    /// Moving the volume of a muted output unmutes it, like the volume keys do.
    fn volume(&mut self, v: f32) -> bool {
        let Some(s) = &mut self.s else { return false };
        s.volume = v.clamp(0.0, 1.0);
        s.muted = false;
        _ = self.tx.send(Cmd::Set { mic: false, app: None, volume: Some(s.volume), muted: Some(false) });
        self.settle();
        true
    }

    fn app_mute(&mut self, i: usize) -> bool {
        let Some(a) = self.s.as_mut().and_then(|s| s.apps.get_mut(i)) else { return false };
        a.muted = !a.muted;
        _ = self.tx.send(Cmd::Set { mic: false, app: Some(a.name.clone()), volume: None, muted: Some(a.muted) });
        self.settle();
        true
    }

    fn pick(&mut self, i: usize) -> bool {
        let Some(s) = &mut self.s else { return false };
        let Some(id) = s.devices.get(i).map(|d| d.id.clone()) else { return false };
        for (j, d) in s.devices.iter_mut().enumerate() {
            d.active = j == i;
        }
        _ = self.tx.send(Cmd::Output(id));
        true
    }

    /// An app's slider (`v` 0..1, from Slint) moved: unmutes it, like the master's.
    fn app_volume(&mut self, i: usize, v: f32) -> bool {
        let v = v.clamp(0.0, 1.0);
        let Some(a) = self.s.as_mut().and_then(|s| s.apps.get_mut(i)) else { return false };
        (a.volume, a.muted) = (v, false);
        _ = self.tx.send(Cmd::Set { mic: false, app: Some(a.name.clone()), volume: Some(v), muted: Some(false) });
        self.settle();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn opts() {
        let d = parse(&Value::Null);
        assert!(!d.hover.head && d.hover.mute && d.hover.slider && d.hover.value && d.hover.devices && d.hover.apps && !d.hover.mic);
        assert_eq!(parse(&json!({ "hover": 3 })), d);
        // Wrong types fall back key by key.
        let o = parse(&json!({ "hover": { "mic": true, "appsMax": 2, "wheelStep": 5, "slider": 1, "devices": false } }));
        assert!(o.hover.mic && !o.hover.devices && o.hover.slider);
        assert_eq!((o.hover.apps_max, o.hover.step, o.hover.apps_rows), (2, 0.05, 4));
        // The icon: nothing beside it and the wheel on (2 % a notch, as Windows' own) unless asked.
        let l = look(&Value::Null);
        assert_eq!((l.text, l.wheel), (IconText::None, Some(0.02)));
        let l = look(&json!({ "text": "value", "wheel": false, "wheelStep": 5 }));
        assert_eq!((l.text, l.wheel), (IconText::Beside, None));
        assert_eq!(look(&json!({ "wheelStep": 5 })).wheel, Some(0.05));
    }

    #[test]
    fn schema_defaults() {
        let o = OPTS.read(&json!({}));
        assert!(o.flag("wheel") && o.str("text") == "none");
        assert_eq!(o.num("wheelStep"), 2.0);
        let h = o.obj("hover");
        assert!(h.flag("mute") && h.flag("slider") && h.flag("value") && h.flag("devices") && h.flag("apps") && h.flag("appMute") && h.flag("appValue"));
        // Off out of the box: the wheel over the panel (the icon's, above, stays on), and the
        // header naming the output in use.
        assert!(!h.flag("mic") && !h.flag("wheel") && !h.flag("head"));
        assert!(h.flag("link"));
        assert_eq!((h.num("appsMax"), h.num("wheelStep"), h.num("appsRows")), (0.0, 2.0, 4.0));
    }

    #[test]
    fn logic() {
        // A drag's Sets merge into one, the latest value wins; other targets stay apart.
        let set = |mic, app: Option<&str>, volume, muted| Cmd::Set { mic, app: app.map(Into::into), volume, muted };
        let out = coalesce(vec![
            set(false, None, Some(0.2), Some(false)),
            Cmd::Fetch(false),
            set(false, None, Some(0.5), None),
            set(true, None, None, Some(true)),
            Cmd::Fetch(true),
            set(false, Some("x"), Some(0.1), None),
        ]);
        assert_eq!(out.len(), 4);
        assert!(matches!(&out[0], Cmd::Set { volume: Some(v), muted: Some(false), .. } if *v == 0.5));
        assert!(matches!(&out[1], Cmd::Fetch(true)));
        // Panel height: the master row alone, then + header; with the dropdown, room under it for
        // its open list's 3 rows (the panel grows to that, open or not).
        let h = Hover { link: false, ..parse(&Value::Null).hover };
        assert_eq!(geo(&h, Head::None, false, 0, 0).h, 32.0);
        assert_eq!(geo(&h, Head::Name, false, 0, 0).h, 20.0 + 4.0 + 32.0);
        let closed = geo(&h, Head::Pick(false), false, 3, 0);
        assert_eq!((closed.h, closed.list, closed.list_rows), (34.0 + 94.0, -1.0, 3));
        // Opening it moves nothing: the list floats 2 px under the combo, over the rest.
        let g = geo(&h, Head::Pick(true), false, 3, 0);
        assert_eq!((g.list, g.master, g.h), (34.0, 36.0, closed.h));
        assert!(g.on_list(40.0) && !g.on_list(20.0));
        // More outputs than fit: the list scrolls.
        let g = geo(&h, Head::Pick(true), false, 5, 0);
        assert_eq!((g.list_rows, g.list_max), (3, 60.0));
        // The mixer: 4 apps shown of 6, the rest scroll; a rule over it, the footer 6 px under it.
        let g = geo(&Hover { link: true, ..h.clone() }, Head::None, false, 0, 6);
        assert_eq!((g.rule, g.mix, g.rows, g.max_scroll), (38.0, 45.0, 4, 96.0));
        assert_eq!((g.foot, g.h), (45.0 + 22.0 + 192.0 + 6.0, 45.0 + 22.0 + 192.0 + 6.0 + 30.0));
        assert_eq!(g.view(), (67.0, 192.0));
        // Fewer apps than rows: no scrolling.
        assert_eq!(geo(&h, Head::None, false, 0, 2).max_scroll, 0.0);
        // The mic row under the master, in its section.
        let g = geo(&Hover { mic: true, ..h.clone() }, Head::None, true, 0, 0);
        assert_eq!((g.mic, g.rule), (36.0, -1.0));
        // Nothing on: no panel; only the mixer: it starts at the top, no rule.
        let bare = Hover { mute: false, slider: false, value: false, ..h.clone() };
        assert_eq!(geo(&bare, Head::None, false, 0, 0).h, 0.0);
        let g = geo(&bare, Head::None, false, 0, 2);
        assert_eq!((g.mix, g.rule, g.h), (0.0, -1.0, 22.0 + 96.0));
        // Many rows asked: the viewport stops where the panel would pass MAX_H.
        let g = geo(&Hover { apps_rows: 12, ..h.clone() }, Head::Name, false, 0, 12);
        assert!(g.h <= MAX_H && g.rows < 12 && g.max_scroll > 0.0);
        // With its dropdown closed, 6 outputs leave the mixer its 4 rows.
        let g = geo(&Hover { link: true, ..h.clone() }, Head::Pick(false), false, 6, 6);
        assert_eq!(g.rows, 4);
        // ...and all 6 fit in the open list, over the mixer, with the panel the same height.
        let o = geo(&Hover { link: true, ..h.clone() }, Head::Pick(true), false, 6, 6);
        assert_eq!((o.list_rows, o.list_max, o.h, o.mix), (6, 0.0, g.h, g.mix));
    }
}
