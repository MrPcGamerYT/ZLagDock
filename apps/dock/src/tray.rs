//! The notification area. `zlagdock_core::shell::tray` owns `Shell_TrayWnd` (apps register their icons
//! with us, we forward to Explorer so nothing is lost if we die); this module draws what the
//! user pinned on the bar (+ the chevron) and the hidden-icons panel, and turns clicks into
//! `tray_click`. Only in shell mode: with --dev-overlay `start()` would take Shell_TrayWnd from the
//! running Z LAG Dock, so there the row stays empty.
//!
//! - Bar row: inside the dock's `TrayRow` (ui/tray.slint), at the right end of the main row. The
//!   dock reserves [`Tray::width`] there and reports the pointer as `Action::Tray`.
//! - Panel: its own `Layered` window (`TrayPanel`), made on open and dropped on close, so nothing
//!   stays alive while it's shut. It closes on a click outside (a low-level mouse hook that only
//!   exists while it's open), or when the pointer has been away for a grace period (one-shot
//!   timer), unless an app's tray menu is still up. No polling.
//! - Pins / panel order / chevron slot: `DockState` (state.json), written on change.
//! - Drag: the chevron along the row; an icon from the panel onto the bar (pin), along the bar
//!   (reorder), off it (unpin), or inside the panel (reorder), with a small ghost window.
//! - Hover on a pinned icon: its tooltip after a moment (apps' own text, ours for network and
//!   battery), or for Windows' volume, network and battery icons a widget's popover (setting
//!   `traySystem.<icon>.hover`): the tray says which icon is hovered (`take_hover`) and app.rs
//!   hands it to the widget registry, which owns those popovers (widgets/mod.rs `HOSTED`).
//! - Status icons: Z LAG Dock's own, made here (`made`), always there or (`SysIcon::always` off) only
//!   while their state is on, as Windows does with its own: the microphone while an app uses it or it's muted (`Event::Sound`,
//!   through app.rs: the mute button Windows 11's taskbar shows during calls; a click mutes or
//!   unmutes it) and keep awake (awake.rs: a click turns it on or off; its tooltip says until when, and
//!   `frame` follows its changes from anywhere through `awake::version`). On the bar the first time they show.
//! - Bluetooth and the notifications bell: Windows 11 draws them inside its own taskbar, so they are
//!   made here too, from core's watchers (sources::bluetooth / sources::notifications `watch`: no
//!   polling, their threads wake on Windows' events and hand the state over through `BT_NOW` /
//!   `NOTE_NOW`). Bluetooth starts in the hidden icons, as Windows' does; the bell goes on the bar
//!   the first time it shows, at the end (Windows 11 puts it after the clock).
//! - The input language ("ESP", "ENG"): Windows 11's indicator, made here while the PC has several keyboard
//!   layouts (`sources::keyboard`; Windows tells the shell through HSHELL_LANGUAGE -> `Event::Tray`, and
//!   `foreground` re-reads it: each window keeps its own). Its text is GDI's (`sysicons::text_icon`):
//!   the user's own for the layout, or Windows' code with the keyboard under it when a language has
//!   several (widgets/keyboard.rs `label`). Its click is set like the others' (the next layout by
//!   default); its panel lists the layouts (widgets/keyboard.rs).
//! - A click that opens the icon's panel (`click`: "panel", or every panel's: `widgetPanelsOnClick`):
//!   hovering it then shows its tooltip; the click asks app.rs (`take_click_panel`), the panel stays
//!   until the next click anywhere or Esc.
//! - Text with an icon (its options, `widgets::icon_look`): the battery's percentage on it or
//!   beside it, or its time left; the volume beside it (`Event::Sound`); the connection's name.
//! - Taken out of the tray (volume, network, battery, Bluetooth, the bell, the language: core's `TRAY_ICONS`, a widget instance holds
//!   where it is): such an icon is made here like the others but kept apart (`out`): not in the
//!   row nor the panel. Its picture and text go to its card (`take_glyphs`, through app.rs to
//!   widgets/mod.rs), so it looks exactly as it would here; its tooltip, clicks and wheel are still
//!   these (`out_hover`, `out_click`, `out_wheel`).
//! Tray widgets (the clock embedded next to the tray, `Place::Tray`) are widgets.rs': they take their
//! room next to these slots when merged.
mod clicks;
mod draw; // the arrow, a dragged icon
mod input; // the row's and the panel's clicks and drags
mod look; // the row's and the panel's measures per style
mod panel; // the hidden icons' panel
mod system; // the icons Z LAG Dock draws itself: network, volume, battery... // a press outside the open panel

use crate::bar::dock::{Dock, TrayCtx, TrayIn, TrayWhat};
use crate::bar::layout::Seg;
use crate::platform::{self, Button, Layered, Msg};
use crate::popups::menu;
use crate::popups::pour::{self, Pour, Pours};
use crate::ui::{DockUi, PanelIcon, TrayGhost, TrayPanel, TraySlot, TrayTip, WData};
use crate::widgets::grow::{Origin, RIM};
use crate::widgets::keyboard as kbd;
use crate::widgets::notifications::BellLook;
use crate::widgets::{
    HOSTED, IconLook, IconText, beside_px, has_panel, icon_look, on_click, text_w,
};
use clicks::*;
use draw::*;
use look::*;
use slint::{
    ComponentHandle, Image, Model, Rgba8Pixel, SharedPixelBuffer, Timer, TimerMode, VecModel,
};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicIsize, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};
use system::*;
pub use system::{System, shape};
use windows::Win32::Foundation::{LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use zlagdock_core::media::volume;
use zlagdock_core::settings::{Position, Settings, SysIcon, load_state, update_state};
use zlagdock_core::shell::flyouts::{self, Flyout};
use zlagdock_core::shell::sysicons::{self, Tint};
use zlagdock_core::shell::tray as core;
use zlagdock_core::sources::{battery, bluetooth, keyboard, network, notifications, toggles};

use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetDoubleClickTime, KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP, VK_ESCAPE, keybd_event,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetCursorPos, HHOOK, MSLLHOOKSTRUCT, SetWindowsHookExW, UnhookWindowsHookEx,
    WH_MOUSE_LL, WM_LBUTTONDOWN, WM_MBUTTONDOWN, WM_RBUTTONDOWN,
};

/// The panel's open / close animation (tray.slint).
const PANEL_ANIM: Duration = Duration::from_millis(150);
const CHEV_ICON: f32 = 14.0;
/// Space between the panel and the bar.
const PANEL_GAP: f32 = 6.0;
const DRAG_PX: f32 = 6.0;
const GHOST: f32 = 30.0;
/// Between an icon and its text beside it (the battery's percentage, the volume, the network's name).
const LABEL_GAP: f32 = 6.0;
/// Icon `r` with its text (`label_of`) as the row and the panel draw it for `look` at scale `k`;
/// its pictures are `old`'s when it has them (the same pixels).
fn item(
    r: core::RawItem,
    (label, inside, text_box): Label,
    look: &Look,
    k: f32,
    old: Option<&Item>,
) -> Item {
    let (cpx, cw, ch) = centred(&r.icon);
    let aspect = (cw as f32 / ch.max(1) as f32).clamp(1.0, 3.0);
    let own = System::of(&r.id).is_some();
    // Windows 8.1 draws its white system icons with a dark halo (`halo`).
    let halo_on = look.win8 && own;
    // On the bar only: the panel is dark on any glass. Not under the battery's own dark text.
    let dark = look.light && !halo_on && !(inside && text_box.1 > 0.0);
    let (img, pin) = old
        .map(|i| (i.img.clone(), i.pin.clone()))
        .unwrap_or_else(|| {
            // Drawn 1:1 at the sizes they are shown at (resample.rs), for `k`.
            let at = |size: f32, dark: bool| {
                let px = (size * k).round() as u32;
                let mut buf = crate::platform::resample::resize(
                    &cpx,
                    cw,
                    ch,
                    (px as f32 * aspect).round() as u32,
                    px,
                );
                if halo_on {
                    halo(&mut buf, (k.round() as usize).max(1));
                }
                if dark {
                    ink(&mut buf, own);
                }
                Image::from_rgba8(buf)
            };
            (at(look.panel_icon, false), at(look.pin_icon, dark))
        });
    // Measured as tray.slint draws it (`TrayGlyph`).
    let label_w = if label.is_empty() || inside {
        0.0
    } else {
        LABEL_GAP + text_w(&label, beside_px(look.pin_icon), 600)
    };
    Item {
        key: r.key,
        id: r.id,
        tip: r.tip,
        img,
        pin,
        px: r.icon.px,
        aspect,
        label,
        inside,
        label_w,
        text_box,
    }
}

/// The battery's text as its option `text` asks (`label_of`): its percentage on it or beside it,
/// or its time left (its percentage while plugged in).
pub(crate) fn power_label(text: IconText, b: &sysicons::BatteryNow) -> Label {
    let pct = || format!("{}%", b.pct);
    match text {
        IconText::Inside => {
            let t = sysicons::inside_text(b.plugged);
            (b.pct.to_string(), true, (t.0, t.2))
        }
        IconText::Beside => (pct(), false, (0.0, 0.0)),
        IconText::Time => (
            b.left.filter(|_| !b.plugged).map_or_else(pct, hours),
            false,
            (0.0, 0.0),
        ),
        IconText::None => (String::new(), false, (0.0, 0.0)),
    }
}

/// Windows' icon `name` (`traySystem`) taken out onto the bar as its card draws it (widgets/mod.rs
/// `glyph`, hover `shape` 0): picture `icon` with its text, made as `on_changed` and `take_glyphs`
/// make the real one for settings `s`, at the system's scale. Settings' previews draw these on
/// sample states (the types of widgets/mod.rs `HOSTED`, their `demo`).
pub(crate) fn sample_card(s: &Settings, name: &str, icon: core::Rgba, label: Label) -> WData {
    let look = Look::from(s);
    let k = (unsafe { windows::Win32::UI::HiDpi::GetDpiForSystem() } as f32 / 96.0).max(1.0);
    let id = SYS_IDS
        .iter()
        .find(|&&(_, n)| n == name)
        .map_or(name, |&(g, _)| g);
    let it = item(
        core::RawItem {
            key: id.into(),
            id: id.into(),
            tip: String::new(),
            icon,
        },
        label,
        &look,
        k,
        None,
    );
    let g = look.slot(&it, look.slot_w(&it));
    let mut d = crate::widgets::data(
        g.w,
        &[g.label.as_str()],
        &[
            g.size,
            g.aspect,
            g.inside as u8 as f32,
            g.label_w,
            g.text_l,
            g.text_w,
            0.0,
        ],
    );
    d.img = g.img;
    d
}

const DEFAULT_TIP: &str = "Arrastra un icono a la barra para fijarlo";
/// How long the pointer rests on a pinned icon before its tooltip shows (Windows waits about as long).
const TIP_MS: u64 = 450;

struct Item {
    key: String,
    id: String,
    tip: String,
    /// In the panel (and the drag ghost).
    img: Image,
    /// Pinned on the bar.
    pin: Image,
    /// What `img` was made from: same Arc = same pixels.
    px: Arc<Vec<u8>>,
    /// Width over height of the icon: 1, more for a wide one (the battery).
    aspect: f32,
    /// Text drawn with the icon (`label_of`), and whether on it or after it.
    label: String,
    inside: bool,
    /// After it: the room it takes, gap included (0: none, or on it).
    label_w: f32,
    /// On it: the body's left and width as fractions of the icon (`sysicons::inside_text`).
    text_box: (f32, f32),
}

/// An icon's text, whether it goes on it, and its box there (`Item`).
pub(crate) type Label = (String, bool, (f32, f32));

/// A slot of the bar row at its layout position. `m`: its row in the Slint model (pins in pin
/// order, then the chevron), which stays put when the chevron moves so the slots glide.
struct Slot {
    m: usize,
    /// Where it starts along the row, how long it is along it (`w`, or a vertical bar's row
    /// height), and how wide it is drawn (its button and text).
    x: f32,
    a: f32,
    w: f32,
}

#[derive(Clone, Copy, PartialEq)]
enum Src {
    Bar,
    Panel,
}

/// A left button held on a slot, which may turn into a drag.
struct Press {
    /// The icon's id (empty: the chevron).
    id: String,
    src: Src,
    ctx: TrayCtx,
    start: POINT,
    moved: bool,
}

struct Tip {
    _ui: TrayTip,
    layer: Layered,
    /// Over a pinned icon on the bar (else over a panel cell).
    bar: bool,
    /// The monitor this tooltip belongs to.
    mon: windows::Win32::Foundation::RECT,
}

struct Ghost {
    _ui: TrayGhost,
    layer: Layered,
}

struct Panel {
    ui: TrayPanel,
    layer: Layered,
    model: Rc<VecModel<PanelIcon>>,
    /// Ids, in panel order.
    list: Vec<String>,
    ctx: TrayCtx,
    /// Screen x (physical) of the chevron's right edge.
    right: i32,
    /// What's in it: its cells start `Look::pad` from its corner.
    rect: RECT,
    hot: Option<usize>,
    /// Not drawn yet: render it closed first, then animate open.
    fresh: bool,
    /// The island it pours out of (Islands), and that.
    from: Option<(Seg, Origin)>,
    pour: Option<Pour>,
}

impl Panel {
    /// Screen point `p` is on it.
    fn has(&self, p: POINT) -> bool {
        let rim = if self.pour.is_some() {
            (RIM * self.ctx.scale).round() as i32
        } else {
            0
        };
        let r = self.rect;
        inside(
            &RECT {
                left: r.left - rim,
                top: r.top - rim,
                right: r.right + rim,
                bottom: r.bottom + rim,
            },
            p,
        )
    }

    /// The poured one as it is now, `h` tall (logical px).
    fn pour_on(&mut self, h: f32) {
        if let Some(p) = &mut self.pour {
            self.layer.cast = Some(p.cast(h, p.dt, self.ctx.scale));
        }
    }
}

#[derive(Default)]
struct Flags {
    /// The network / battery state may have changed.
    virt: Cell<bool>,
    close: Cell<bool>,
    click: Cell<bool>,
    tip: Cell<bool>,
}

impl Pours for Tray {
    fn each(&mut self, f: &mut dyn FnMut(Seg, &mut Pour, POINT, f32)) {
        for p in self
            .panel
            .iter_mut()
            .filter(|p| !p.fresh)
            .chain(self.closing.as_mut().map(|c| &mut c.0))
        {
            if let (Some((seg, _)), Some(q)) = (p.from, &mut p.pour) {
                f(seg, q, p.layer.pos, p.ctx.scale);
            }
        }
    }
}

pub struct Tray {
    live: bool,
    items: Vec<Item>,
    pins: Vec<String>,
    order: Vec<String>,
    chevron_at: i32,
    /// Item index of each pinned slot (model rows 0..np; row np is the chevron).
    pinned: Vec<usize>,
    row: Vec<Slot>,
    slots: Rc<VecModel<TraySlot>>,
    /// Which icon each row of `slots` is (its id; "" the chevron), to change only what changed.
    slot_keys: RefCell<Vec<String>>,
    /// The row's length along the bar, and what the docks were last told.
    width: f32,
    sent: f32,
    /// A bar at the left or right edge: the row is a column, a slot per row this wide across the
    /// bar (widgets::column, as the cards).
    col: Option<f32>,
    /// Largest monitor scale: icons and the chevron are drawn for it (`set_scale`).
    /// ponytail: a mixed-DPI setup draws them scaled on the other monitors.
    scale: f32,
    chev: [Image; 2],
    look: Look,
    /// Windows 7's footer link, in the settings' language.
    link: &'static str,
    panel: Option<Panel>,
    /// A closed panel still fading out, and since when.
    closing: Option<(Panel, Instant)>,
    /// The flat look (ui.rs `flat`): nothing pours out of an island.
    flat: bool,
    /// The island the arrow was clicked on.
    from: Option<(Seg, Origin)>,
    press: Option<Press>,
    drag: Option<(String, Ghost)>,
    last_click: Option<(String, Instant)>,
    /// A right click went out at this time: an app's menu may be up.
    menu: Option<Instant>,
    flags: Rc<Flags>,
    close_t: Timer,
    click_t: Timer,
    virt_t: Timer,
    /// The hovered icon's tooltip (a panel cell's, or a pinned icon's).
    tip: Option<Tip>,
    /// A pinned icon's tooltip waiting for `tip_t`: text, the icon's box, its dock.
    /// Kept while it shows: an app can change it then.
    tip_next: Option<(String, RECT, TrayCtx)>,
    tip_t: Timer,
    /// The app last told the pointer is on its icon, and when; the one showing something of its own there.
    told: Option<(String, Instant)>,
    popped: Option<String>,
    /// One in the panel waiting for `tip_t` to do so, and its box.
    rest_next: Option<(String, RECT)>,
    /// The pinned icon under the pointer.
    bar_hot: Option<String>,
    /// Which of Windows' icons with a popover is hovered (its `traySystem` name), and what
    /// app.rs hasn't been told yet (`take_hover`).
    panel_hover: Option<&'static str>,
    hover_out: Option<Option<(&'static str, RECT)>>,
    /// An icon whose click opens its panel was clicked: its name and box on screen, for app.rs
    /// (`take_click_panel`).
    click_panel: Option<(&'static str, RECT)>,
    /// The icons whose click opens their panel (widgets/mod.rs `on_click`).
    on_click: Vec<&'static str>,
    /// Windows' own icons: shown or not, and their clicks (setting `traySystem`).
    sys: BTreeMap<String, SysIcon>,
    /// Icons can be dragged and the arrow slid (setting `trayMovable`).
    movable: bool,
    /// Hover shape (setting `trayHover`).
    shape: String,
    es: bool,
    /// When the network's details (name, signal, Internet) were last asked for (`read_net`).
    net_read: Option<Instant>,
    /// The network and battery icons made here, and the state each was drawn for (the battery:
    /// percent, plugged, energy saver, the percentage on it, its colours; and its last reading, for
    /// the tooltip and its text). (The network: its kind and Wi-Fi signal bars.)
    net: Option<((sysicons::Net, Option<u8>), core::Rgba)>,
    bat: Option<(
        (u8, bool, bool, bool, Tint),
        core::Rgba,
        sysicons::BatteryNow,
    )>,
    /// The volume, network and battery icons' look: what goes with them, the battery's colours,
    /// the volume's wheel (their options, `widgets::icon_look`).
    vol_look: IconLook,
    net_look: IconLook,
    bat_look: IconLook,
    /// The default output's volume (%) and mute, from `Event::Sound`: the text beside the volume
    /// icon, and the volume icon made here.
    vol: Option<u8>,
    vol_muted: bool,
    /// The volume icon made here (Explorer gave none that shows), and the waves and mute it was
    /// drawn for.
    vol_icon: Option<((u8, bool), core::Rgba)>,
    /// Those of them taken out onto the bar (their `traySystem` names), and their items: made like
    /// the others, in neither the row nor the panel.
    outs: Vec<&'static str>,
    /// The Privacy widget on the bar already shows the microphone in use: its status icon steps
    /// aside, unless it's set to show always.
    by_privacy: bool,
    out: Vec<Item>,
    /// `out` changed since app.rs took their pictures (`take_glyphs`).
    glyphs_new: bool,
    /// The icon taken out under the pointer (`out_hover`).
    out_hot: Option<&'static str>,
    /// The bell opens Z LAG Dock's notifications panel (`notifyPanel`).
    own_panel: bool,
    /// The bar's colour (glass tint) at the hidden-icons panel's opacity: Windows 8.1's panel is
    /// made of it.
    tint: slint::Color,
    /// The microphone in use is muted, and the apps using one (`Event::Sound`): its status icon
    /// shows while either is so (a call: the button Windows 11's taskbar has during calls).
    mic_muted: bool,
    mic_apps: Vec<String>,
    /// The Bluetooth icon and the bell made here, and the state each was drawn for.
    bt: Option<(sysicons::Bt, core::Rgba)>,
    bell: Option<(sysicons::Bell, core::Rgba)>,
    /// The language indicator made here, and the text it was drawn for ("ESP", "ESP\nINTL").
    kbd: Option<(String, core::Rgba)>,
    /// The bell's look (its options: the number on it, shown with nothing to tell).
    bell_look: BellLook,
    /// Keep awake's `version` the cup was drawn for (`frame`: a change from anywhere redraws it).
    awake_gen: u32,
}

impl Tray {
    pub fn new(shell: bool, scale: f32) -> Self {
        if shell {
            core::start();
            // Chromium / Electron apps (Discord, Steam, Edge...) miss the TaskbarCreated that start()
            // broadcasts right away (seen live: their icons stayed with Explorer until a second one).
            // One more, once, a moment later; apps already here just re-add (= modify).
            // ponytail: fixed 3 s; if some app is still slower, broadcast on its first NIM_* instead.
            std::thread::spawn(|| {
                std::thread::sleep(Duration::from_secs(3));
                core::rebroadcast();
            });
        }
        let st = load_state();
        let mut t = Tray {
            live: shell,
            items: Vec::new(),
            pins: st.tray_pins,
            order: st.tray_order,
            chevron_at: st.chevron_at,
            pinned: Vec::new(),
            row: Vec::new(),
            slots: Rc::new(VecModel::default()),
            slot_keys: RefCell::default(),
            width: 0.0,
            sent: 0.0,
            col: None,
            scale,
            chev: [chevron(false, scale), chevron(true, scale)],
            look: Look::MODERN,
            link: "Customize…",
            panel: None,
            closing: None,
            from: None,
            flat: false,
            press: None,
            drag: None,
            last_click: None,
            menu: None,
            flags: Rc::default(),
            close_t: Timer::default(),
            click_t: Timer::default(),
            virt_t: Timer::default(),
            tip: None,
            tip_next: None,
            tip_t: Timer::default(),
            told: None,
            popped: None,
            rest_next: None,
            bar_hot: None,
            panel_hover: None,
            hover_out: None,
            click_panel: None,
            on_click: Vec::new(),
            sys: BTreeMap::new(),
            movable: true,
            shape: String::new(),
            es: false,
            net: None,
            net_read: None,
            bat: None,
            vol_look: IconLook::default(),
            net_look: IconLook::default(),
            bat_look: IconLook::default(),
            vol: None,
            vol_muted: false,
            vol_icon: None,
            outs: Vec::new(),
            by_privacy: false,
            out: Vec::new(),
            glyphs_new: false,
            out_hot: None,
            own_panel: false,
            tint: slint::Color::from_argb_u8(0xf2, 0x3b, 0x5f, 0x8f),
            mic_muted: false,
            mic_apps: Vec::new(),
            bt: None,
            bell: None,
            kbd: None,
            bell_look: BellLook::default(),
            awake_gen: crate::awake::version(),
        };
        // Network and battery are made here (nothing registers them): look again every so often.
        let f = t.flags.clone();
        t.virt_t
            .start(TimerMode::Repeated, Duration::from_secs(15), move || {
                f.virt.set(true)
            });
        t.build_row();
        t
    }

    /// Width of the bar row (logical px; 0 when there is no tray): what the main row must make
    /// room for, or the tray bubble's content width with `splitTray` (its length down a vertical bar).
    pub fn width(&self) -> f32 {
        self.width
    }

    /// The new width, once, if it changed since the last call: tell the docks (`set_tray_width`).
    pub fn take_width(&mut self) -> Option<f32> {
        (self.width != self.sent).then(|| {
            self.sent = self.width;
            self.width
        })
    }

    /// Setting `trayStyle`: Z LAG Dock's look, Windows 7's, 10's or 8.1's (sizes here, the drawing in
    /// tray.slint).
    pub fn set_style(&mut self, s: &Settings) {
        self.es = crate::lang::is_es(&s.lang);
        self.link = crate::lang::tr(self.es)("Customize…", "Personalizar…");
        self.movable = s.tray_movable;
        self.flat = crate::ui::flat(s);
        let clicks: Vec<&'static str> = HOSTED
            .iter()
            .map(|&(n, _)| n)
            .filter(|n| on_click(n, s))
            .collect();
        let own_changed = clicks != std::mem::replace(&mut self.on_click, clicks.clone());
        // Windows 7's style is its clock flyout only: the bell opens Windows' center.
        // Windows 7's and 8.1's flyouts are the calendar alone: the bell opens Windows' center.
        self.own_panel =
            s.notify_panel == "Z LAG Dock" && !matches!(s.notify_style.as_str(), "win7" | "win8");
        self.shape = s.tray_hover.clone();
        let hidden = |m: &BTreeMap<String, SysIcon>| {
            m.iter()
                .filter(|(_, c)| !c.show)
                .map(|(k, _)| k.clone())
                .collect::<Vec<_>>()
        };
        let hide_changed = hidden(&self.sys) != hidden(&s.tray_system);
        // The language indicator's texts or click (its tooltip says what a click does), when the
        // status icons show, and what goes beside keep awake's.
        let own_changed = own_changed
            || ["keyboard", "mic", "awake"]
                .iter()
                .any(|n| self.sys.get(*n) != s.tray_system.get(*n));
        self.sys = s.tray_system.clone();
        let look = |n: &str| {
            icon_look(
                n,
                &s.tray_system
                    .get(n)
                    .map(|c| c.opts.clone())
                    .unwrap_or_default(),
            )
        };
        let looks = (look("volume"), look("network"), look("power"));
        let outs: Vec<&'static str> = HOSTED
            .iter()
            .map(|&(n, _)| n)
            .filter(|n| s.taken_out(n).is_some())
            .collect();
        let bell_look = crate::widgets::notifications::look(
            &s.tray_system
                .get("notifications")
                .map(|c| c.opts.clone())
                .unwrap_or_default(),
        );
        let by_privacy = s.widgets.iter().any(|w| {
            w.kind == "privacy" && w.opts.get("mic").and_then(|v| v.as_bool()) != Some(false)
        });
        let hide_changed = hide_changed
            || looks != (self.vol_look, self.net_look, self.bat_look)
            || outs != self.outs
            || bell_look != self.bell_look
            || by_privacy != self.by_privacy;
        self.by_privacy = by_privacy;
        (self.vol_look, self.net_look, self.bat_look) = looks;
        self.bell_look = bell_look;
        self.outs = outs;
        // Bluetooth's state and the notifications follow Windows' events on core's threads, started
        // the first time their icon is shown (the bell's stops reading while it's hidden).
        if self.live && self.sys_shown("bluetooth") {
            bluetooth::watch(bt_changed);
        }
        if self.live {
            let bell = self.sys_shown("notifications");
            notifications::set_wanted(bell);
            if bell {
                notifications::watch(note_changed);
            }
        }
        // The microphone's icon, the volume icon made here and the volume beside it follow
        // Windows' sound notifications (`Event::Sound`, no polling).
        if self.live && (self.shown(MIC) || self.sys_shown("volume")) {
            volume::watch();
        }
        let c = crate::apps::hex(&s.glass.tint).unwrap_or_else(|| crate::widgets::util::accent(s));
        self.tint = slint::Color::from_argb_u8(0xf2, c.red(), c.green(), c.blue());
        let look = Look::from(s);
        let col = crate::widgets::column(s);
        if col != self.col {
            self.col = col;
            self.build_row();
        }
        if look == self.look && !hide_changed {
            if own_changed {
                self.on_changed(); // redrawn with its new text, come or gone
            }
            return;
        }
        self.look = look;
        self.chev = chevs(&self.look, self.scale);
        self.close();
        self.items.clear(); // icons are resampled at the new sizes
        self.out.clear();
        self.on_changed();
        self.build_row();
    }

    /// The docks were rebuilt: `k` is the largest monitor scale now. A new one redraws everything.
    pub fn set_scale(&mut self, k: f32) {
        if k == self.scale {
            return;
        }
        self.scale = k;
        self.chev = chevs(&self.look, k);
        self.close();
        self.items.clear(); // icons are resampled for the new scale
        self.out.clear();
        self.on_changed();
        self.build_row();
    }

    /// Give a dock the row's model.
    pub fn apply(&self, ui: &DockUi) {
        ui.set_tray_slots(self.slots.clone().into());
    }

    /// `Event::Tray`: icons were added, changed or removed.
    pub fn on_changed(&mut self) {
        if !self.live {
            return;
        }
        let was = self.hot_tip();
        self.take_icons();
        if self.hot_tip() != was {
            self.retip();
        }
    }

    fn take_icons(&mut self) {
        let mut raw = core::tray_raw();
        // Explorer's own Bluetooth icon (Windows' "Show the Bluetooth icon in the notification
        // area"): Z LAG Dock draws Bluetooth itself (`made`), so it would show twice.
        raw.retain(|r| !r.id.eq_ignore_ascii_case(WIN_BLUETOOTH));
        // Explorer's volume icon doesn't follow the mute (its picture stays the one it was given):
        // once the sound watcher has spoken (`Event::Sound`), Z LAG Dock draws it from that state.
        if self.vol.is_some() {
            raw.retain(|r| !r.id.eq_ignore_ascii_case(VOLUME));
        }
        // Explorer's battery and network icons: its SysTray registers them with the shell's tray on
        // some PCs (Z LAG Dock's, then), and their pictures stay the first ones it drew (seen: 67 % with
        // the PC at 98 % and charging, hours later); with them there `made` wouldn't read the state
        // and the text beside them froze too. Z LAG Dock draws both from what Windows says now.
        let bat = sysicons::battery().is_some();
        raw.retain(|r| {
            !r.id.eq_ignore_ascii_case(NETWORK) && !(bat && r.id.eq_ignore_ascii_case(POWER))
        });
        let made = self.made(&raw);
        raw.extend(made);
        raw.retain(|r| self.shown(&r.id));
        // Those taken out onto the bar last (a stable sort): they become `out`.
        raw.sort_by_key(|r| self.is_out(&r.id));
        let n_out = raw.iter().filter(|r| self.is_out(&r.id)).count();
        let labels: Vec<Label> = raw.iter().map(|r| self.label_of(&r.id)).collect();
        let same = n_out == self.out.len()
            && raw.len() == self.items.len() + self.out.len()
            && raw
                .iter()
                .zip(&labels)
                .zip(self.items.iter().chain(&self.out))
                .all(|((r, l), i)| {
                    r.key == i.key
                        && r.id == i.id
                        && Arc::ptr_eq(&r.icon.px, &i.px)
                        && l.0 == i.label
                        && l.1 == i.inside
                });
        if same {
            for (r, i) in raw
                .into_iter()
                .zip(self.items.iter_mut().chain(self.out.iter_mut()))
            {
                i.tip = r.tip; // a tooltip changed: nothing to redraw
            }
            return;
        }
        let mut items: Vec<Item> = raw
            .into_iter()
            .zip(labels)
            .map(|(r, l)| {
                let old = self
                    .items
                    .iter()
                    .chain(&self.out)
                    .find(|i| i.key == r.key && Arc::ptr_eq(&i.px, &r.icon.px));
                item(r, l, &self.look, self.scale, old)
            })
            .collect();
        self.out = items.split_off(items.len() - n_out);
        self.items = items;
        self.glyphs_new = true;
        self.pin_status();
        self.build_row();
        self.refresh_panel();
    }

    /// Z LAG Dock's status icons go on the bar the first time they show, where Windows keeps its own
    /// status icons; moved to the hidden icons they stay there (`order` has them then: `drop_icon`).
    /// The notifications bell likewise, at the end (where Windows 11 has it, after the clock).
    fn pin_status(&mut self) {
        let fresh = |end: bool| -> Vec<String> {
            self.items
                .iter()
                .filter(|i| {
                    System::of(&i.id).and_then(System::auto_pin) == Some(end)
                        && !self.pins.contains(&i.id)
                        && !self.order.contains(&i.id)
                })
                .map(|i| i.id.clone())
                .collect()
        };
        let (front, back) = (fresh(false), fresh(true));
        if !front.is_empty() || !back.is_empty() {
            self.pins = front
                .into_iter()
                .chain(std::mem::take(&mut self.pins))
                .chain(back)
                .collect();
            self.save();
        }
    }

    /// Whether the user shows this one of Windows' icons (in the tray, or taken out).
    fn shown(&self, id: &str) -> bool {
        sys_name(id).is_none_or(|n| self.sys_shown(n))
    }

    /// The same by its `traySystem` name.
    fn sys_shown(&self, name: &str) -> bool {
        self.sys.get(name).is_none_or(|c| c.show)
    }

    /// Status icon `name` shows with its state off too: it's set to, or it's out on the bar (a
    /// card there doesn't come and go).
    fn always(&self, name: &str) -> bool {
        self.outs.contains(&name) || self.sys.get(name).is_some_and(|c| c.always)
    }

    /// Icon `name`'s options (none saved: its type's defaults).
    fn opts(&self, name: &str) -> &serde_json::Value {
        self.sys
            .get(name)
            .map_or(&serde_json::Value::Null, |c| &c.opts)
    }

    /// One of Windows' icons taken out onto the bar: its card shows it, not the tray.
    fn is_out(&self, id: &str) -> bool {
        sys_name(id).is_some_and(|n| self.outs.contains(&n))
    }

    /// The text with icon `id`, as its options say: the battery's percentage on it or beside it, or
    /// its time left (its percentage while plugged in); the volume beside it; the connection's name
    /// ("Wi-Fi" / "Ethernet" until its details are read).
    fn label_of(&self, id: &str) -> Label {
        let none = (String::new(), false, (0.0, 0.0));
        match System::of(id) {
            Some(System::Power) => {
                let Some((_, _, b)) = &self.bat else {
                    return none;
                };
                power_label(self.bat_look.text, b)
            }
            // Muted: its crossed speaker says it; the level would still read what it was before.
            Some(System::Volume) if self.vol_look.text != IconText::None && !self.vol_muted => self
                .vol
                .map_or(none, |v| (format!("{v}%"), false, (0.0, 0.0))),
            // The number of notifications in a badge over the bell's corner ("on it" with no box:
            // tray.slint `TrayGlyph`); not with Do not disturb, its own bell.
            Some(System::Notifications) if self.bell_look.count => {
                let n = NOTE_NOW
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .unwrap_or_default();
                match n.count.filter(|&c| c > 0 && !n.dnd) {
                    Some(c) => (
                        if c > 9 {
                            "9+".to_string()
                        } else {
                            c.to_string()
                        },
                        true,
                        (0.0, 0.0),
                    ),
                    None => none,
                }
            }
            // Keep awake: the time left or its end, while it ends by itself.
            Some(System::Awake) => (
                crate::widgets::awake::beside(self.opts("awake"), self.es),
                false,
                (0.0, 0.0),
            ),
            Some(System::Network) if self.net_look.text != IconText::None => {
                use sysicons::Net;
                let name = match self.net.as_ref().map_or(Net::Off, |((k, _), _)| *k) {
                    Net::Off => (if self.es {
                        "Sin conexión"
                    } else {
                        crate::lang::en("Not connected")
                    })
                    .to_string(),
                    k => NET_NOW
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .as_ref()
                        .filter(|d| d.kind == k && !d.name.is_empty())
                        .map_or_else(
                            || (if k == Net::Wifi { "Wi-Fi" } else { "Ethernet" }).to_string(),
                            |d| d.name.clone(),
                        ),
                };
                (name, false, (0.0, 0.0))
            }
            _ => none,
        }
    }

    /// The pictures of the icons taken out onto the bar, once, if they changed since the last call:
    /// app.rs hands them to their cards (widgets/mod.rs `set_glyphs`). Each is its slot as the row
    /// would draw it: the same picture, size and text, as wide.
    pub fn take_glyphs(&mut self) -> Option<Vec<(&'static str, TraySlot)>> {
        if !std::mem::take(&mut self.glyphs_new) {
            return None;
        }
        Some(
            self.out
                .iter()
                .filter_map(|it| {
                    Some((sys_name(&it.id)?, self.look.slot(it, self.look.slot_w(it))))
                })
                .collect(),
        )
    }

    /// The pointer came onto an icon taken out onto the bar (its name, its card's box on screen,
    /// its dock), or left it (None): its tooltip after a moment, as on the row, if it's set to
    /// show one (its panel is the card's, widgets/mod.rs).
    pub fn out_hover(&mut self, on: Option<(&'static str, RECT, TrayCtx)>) {
        if on.map(|o| o.0) == self.out_hot {
            return;
        }
        self.out_hot = on.map(|o| o.0);
        self.forget_tip();
        let Some((n, r, ctx)) = on else { return };
        let tip = self
            .out
            .iter()
            .find(|i| sys_name(&i.id) == Some(n))
            .map(|i| i.tip.clone())
            .filter(|t| !t.trim().is_empty());
        // Its tooltip: set to it, or "panel" on one without a panel (the bell) or whose click opens it.
        let wants = self.sys.get(n).map_or("panel", |c| c.hover.as_str());
        if let (true, Some(text)) = (
            wants == "tip" || (wants == "panel" && (!has_panel(n) || self.opens_on_click(n))),
            tip,
        ) {
            self.tip_next = Some((text, r, ctx));
            let f = self.flags.clone();
            self.tip_t.start(
                TimerMode::SingleShot,
                Duration::from_millis(TIP_MS),
                move || f.tip.set(true),
            );
        }
    }

    /// A press on an icon taken out: as on the row (its tooltip and an app's menu go).
    pub fn out_press(&mut self) {
        self.forget_tip();
        self.dismiss_menu();
    }

    /// Shows a short tooltip for a bar control (for example the Start button).
    pub fn show_bar_tip(&mut self, text: String, at: RECT, ctx: TrayCtx) {
        if text.trim().is_empty() {
            self.hide_bar_tip();
            return;
        }
        self.tip_next = None;
        self.tip_t.stop();
        self.show_tip(text, at, ctx.edge, ctx.mon, ctx.scale, 8.0, true);
    }

    /// Hides a bar tooltip (for example when the dock hides).
    pub fn hide_bar_tip(&mut self) {
        if self.tip.as_ref().is_some_and(|t| t.bar) {
            self.tip = None;
        }
        if self.bar_hot.is_none() {
            self.tip_next = None;
            self.tip_t.stop();
        }
    }

    /// Hides any tooltip whose monitor is currently hidden (the dock tucked away).
    pub fn clear_tip_if_hidden(&mut self, hidden: &[windows::Win32::Foundation::RECT]) {
        let hide = self
            .tip
            .as_ref()
            .is_some_and(|tip| hidden.iter().any(|r| *r == tip.mon))
            || self
                .tip_next
                .as_ref()
                .is_some_and(|(_, _, ctx)| hidden.iter().any(|r| *r == ctx.mon));
        if hide {
            self.unpop();
            self.tip_t.stop();
            self.tip_next = None;
            self.tip = None;
            self.bar_hot = None;
        }
    }

    /// A left click on an icon taken out: what the user set for it, as on the row.
    pub fn out_click(&mut self, name: &str) {
        if let Some(s) = System::named(name).filter(|_| !self.opens_on_click(name)) {
            self.system_click(s);
        }
    }

    /// The wheel over an icon taken out, as on the row.
    pub fn out_wheel(&self, name: &str, d: i32) {
        if let Some(s) = System::named(name) {
            self.wheel_sys(s, d);
        }
    }

    /// The foreground changed: an app's menu may have closed.
    pub fn foreground(&mut self) {
        // Each window keeps its own layout: the indicator follows the one in front.
        if self.live && self.sys_shown("keyboard") {
            let now = keyboard::now().map(|l| {
                let (top, bottom) = self.kbd_text(&l);
                format!("{top}\n{bottom}")
            });
            if now != self.kbd.as_ref().map(|(k, _)| k.clone()) {
                self.on_changed();
            }
        }
        if self
            .menu
            .is_some_and(|t| t.elapsed() > Duration::from_millis(300))
            && !core::menu_open()
        {
            self.menu = None;
            self.maybe_close();
        }
    }

    /// The panel is animating open or closed: the loop must keep drawing frames.
    pub fn animating(&self) -> bool {
        self.closing.is_some()
            || self.panel.as_ref().is_some_and(|p| {
                p.fresh
                    || p.layer.win.has_active_animations()
                    || p.pour
                        .as_ref()
                        .is_some_and(|q| q.moving(self.look.panel(p.list.len()).1))
            })
    }

    /// After Slint's timers ran: what they and the mouse hook flagged, then draw the popups.
    pub fn frame(&mut self) {
        if CLICKED.swap(false, Ordering::Acquire) {
            let p = POINT {
                x: CLICK_X.load(Ordering::Relaxed),
                y: CLICK_Y.load(Ordering::Relaxed),
            };
            if self
                .panel
                .as_ref()
                .is_some_and(|pn| !pn.has(p) && !inside(&pn.ctx.bar, p))
            {
                self.close();
            }
        }
        // `|`, not `||`: every flag is taken.
        let new = NET_NEW.swap(false, Ordering::Acquire)
            | BT_NEW.swap(false, Ordering::Acquire)
            | NOTE_NEW.swap(false, Ordering::Acquire);
        // Keep awake: a timed one whose time came ends, and a change from anywhere (the bar's menu,
        // the widget, its timer) brings the cup, takes it away or changes its tooltip.
        crate::awake::check();
        let g = crate::awake::version();
        let awake = g != std::mem::replace(&mut self.awake_gen, g);
        if self.flags.virt.take() || new || awake {
            self.on_changed();
        }
        if self.flags.close.take() {
            self.maybe_close();
        }
        if self.flags.click.take() {
            self.close();
        }
        let rested = self.flags.tip.take();
        if rested && let Some((key, r)) = self.rest_next.take() {
            self.rest_on(&key, r);
        }
        if rested && let Some((text, r, ctx)) = self.tip_next.clone() {
            // An app's icon: what it says now (some only write it with the pointer there), or its own.
            let app = self
                .bar_hot
                .as_deref()
                .filter(|i| System::of(i).is_none())
                .and_then(|i| self.items.iter().find(|it| it.id == i));
            let app = app.map(|i| (i.key.clone(), i.tip.clone()));
            let text = match app {
                Some((key, _)) if self.rest_on(&key, r) => String::new(),
                Some((_, tip)) => tip,
                None => text,
            };
            // Over the icon, beside the bar (above a bottom one).
            let at = if ctx.edge.vertical() {
                RECT {
                    top: r.top,
                    bottom: r.bottom,
                    ..ctx.bar
                }
            } else {
                RECT {
                    left: r.left,
                    right: r.right,
                    ..ctx.bar
                }
            };
            if text.trim().is_empty() {
                self.tip = None;
            } else {
                self.show_tip(text, at, ctx.edge, ctx.mon, ctx.scale, 8.0, true);
            }
        }
        let lk = self.look;
        for p in self
            .panel
            .iter_mut()
            .chain(self.closing.as_mut().map(|c| &mut c.0))
        {
            p.pour_on(lk.panel(p.list.len()).1);
        }
        if let Some(p) = &mut self.panel {
            p.layer.render();
            if std::mem::take(&mut p.fresh) {
                p.ui.set_open(true); // animates in
            }
        }
        if self.closing.as_ref().is_some_and(|(p, t)| {
            p.pour
                .as_ref()
                .map_or(t.elapsed() >= PANEL_ANIM, |q| q.g.gone())
        }) {
            self.closing = None;
        }
        if let Some((p, _)) = &mut self.closing {
            p.layer.render();
        }
        if let Some((_, g)) = &mut self.drag {
            g.layer.render();
        }
        if let Some(t) = &mut self.tip {
            t.layer.render();
        }
    }

    /// A tooltip over the hovered panel cell `i`, centred on it, as big as its text needs (None: gone).
    fn set_tip(&mut self, tip: Option<(String, usize)>) {
        self.tip = None;
        let (Some((text, i)), Some(p)) = (tip.filter(|t| !t.0.trim().is_empty()), &self.panel)
        else {
            return;
        };
        let (k, lk, mon) = (p.ctx.scale, self.look, p.ctx.mon);
        let step = lk.cell + lk.cell_gap;
        let (c, r) = ((i % lk.cols) as f32, (i / lk.cols) as f32);
        let cell_x = p.rect.left as f32 + (lk.pad + c * step + lk.cell / 2.0) * k;
        let cell_y = p.rect.top as f32 + (lk.pad + r * step) * k;
        let at = RECT {
            left: cell_x.round() as i32,
            top: cell_y.round() as i32,
            right: cell_x.round() as i32,
            bottom: cell_y.round() as i32,
        };
        self.show_tip(text, at, Position::Bottom, mon, k, 4.0, false);
    }

    /// A tooltip next to `at` (screen px), centred on it, `gap` logical px off it on the side away
    /// from a bar at `edge` (above it for `Bottom`), inside monitor `mon`, as big as its text needs.
    #[allow(clippy::too_many_arguments)]
    fn show_tip(
        &mut self,
        text: String,
        at: RECT,
        edge: Position,
        mon: RECT,
        k: f32,
        gap: f32,
        bar: bool,
    ) {
        let (ui, win) = platform::create(|| TrayTip::new().unwrap());
        crate::ui::panel(&ui);
        ui.set_text(text.into());
        ui.show().unwrap();
        let (w, h) = (ui.get_need_w().max(40.0), ui.get_need_h());
        let size = SIZE {
            cx: (w * k).round() as i32,
            cy: (h * k).round() as i32,
        };
        let pos = crate::bar::beside(at, size, edge, (gap * k).round() as i32, mon, 0);
        let mut layer = Layered::new(win);
        layer.place(pos, size, k);
        layer.show(true);
        self.tip = Some(Tip {
            _ui: ui,
            layer,
            bar,
            mon,
        });
    }

    /// The pointer came onto pinned icon `id` (None: onto none of them, or off the row): its
    /// tooltip after a moment, or its popover (through app.rs, `take_hover`).
    fn hover_icon(&mut self, id: Option<String>, ctx: &TrayCtx) {
        self.tell_hover(id.as_deref());
        if id == self.bar_hot {
            return;
        }
        self.tip_t.stop();
        self.tip_next = None;
        if self.tip.as_ref().is_some_and(|t| t.bar) {
            self.tip = None;
        }
        let panel = id.as_deref().and_then(|i| self.panel_of(i));
        let rect = id.as_deref().and_then(|i| self.rect_of(i, ctx));
        if self.panel_hover.is_some() || panel.is_some() {
            self.hover_out = Some(panel.zip(rect));
        }
        self.panel_hover = panel;
        if panel.is_none()
            && let (Some(i), Some(r)) = (id.as_deref(), rect)
            && self.wants_tip(i)
            && let Some(text) = self
                .items
                .iter()
                .find(|it| it.id == i)
                .map(|it| it.tip.clone())
                .filter(|t| !t.trim().is_empty() || System::of(i).is_none())
        {
            self.tip_next = Some((text, r, *ctx));
            let f = self.flags.clone();
            self.tip_t.start(
                TimerMode::SingleShot,
                Duration::from_millis(TIP_MS),
                move || f.tip.set(true),
            );
        }
        self.bar_hot = id;
    }

    /// The pointer is on icon `id`, on the bar or in the panel (None: on none): its app hears of it,
    /// as from Windows, and the one it left closes what it showed.
    fn tell_hover(&mut self, id: Option<&str>) {
        let key = id
            .filter(|i| System::of(i).is_none())
            .and_then(|i| self.items.iter().find(|it| it.id == i))
            .map(|it| it.key.clone());
        if self.popped != key
            && (self.popped.is_some() || self.rest_next.as_ref().map(|r| &r.0) != key.as_ref())
        {
            self.unpop();
        }
        let Some(key) = key else {
            self.told = None;
            return;
        };
        // (Not at the mouse's own rate.)
        if self
            .told
            .as_ref()
            .is_none_or(|(k, t)| *k != key || t.elapsed() > Duration::from_millis(50))
        {
            core::tray_hover(&key, core::Hover::Over, None);
            self.told = Some((key, Instant::now()));
        }
    }

    /// The pointer rested on app icon `key`, at `at`. True: the app shows something there itself.
    fn rest_on(&mut self, key: &str, at: RECT) -> bool {
        let own = core::tray_hover(key, core::Hover::Rest, Some(at));
        if own {
            self.popped = Some(key.into());
        }
        own
    }

    /// The icon under the pointer, in the panel or on the bar, and its tooltip.
    fn hot_tip(&self) -> Option<(String, String)> {
        let id = self
            .panel
            .as_ref()
            .and_then(|p| p.list.get(p.hot?))
            .or(self.bar_hot.as_ref())?;
        self.items
            .iter()
            .find(|i| i.id == *id)
            .map(|i| (i.id.clone(), i.tip.clone()))
    }

    /// The hovered icon's tooltip changed (some apps write it once the pointer is there): the new one,
    /// if it's up or its moment has passed.
    fn retip(&mut self) {
        let own = self
            .hot_tip()
            .and_then(|(id, _)| self.items.iter().find(|i| i.id == id))
            .is_some_and(|i| core::own_tip(&i.key));
        if own || self.press.is_some() {
            return;
        }
        if let Some(j) = self.panel.as_ref().and_then(|p| p.hot) {
            if let Some((_, text)) = self.hot_tip().filter(|_| self.rest_next.is_none()) {
                self.set_tip(Some((text, j)));
            }
        } else if self.tip_next.is_some() && !self.tip_t.running() {
            self.flags.tip.set(true);
        }
    }

    fn unpop(&mut self) {
        self.rest_next = None;
        if let Some(k) = self.popped.take() {
            core::tray_hover(&k, core::Hover::Leave, None);
        }
    }

    /// Which of Windows' icons shows a popover on hover: volume, network, battery, Bluetooth,
    /// the language and keep awake, unless set otherwise (or their click opens it instead).
    fn panel_of(&self, id: &str) -> Option<&'static str> {
        let n = System::of(id)?.name();
        let on = self.sys.get(n).is_none_or(|c| c.hover == "panel");
        (on && has_panel(n) && !self.opens_on_click(n)).then_some(n)
    }

    /// Icon `name`'s click opens its panel, hovering doesn't.
    pub fn opens_on_click(&self, name: &str) -> bool {
        self.on_click.contains(&name)
    }

    /// An icon whose click opens its panel was clicked since the last call: its name and box on
    /// screen. app.rs opens its panel there, or closes it (widgets/mod.rs `toggle`).
    pub fn take_click_panel(&mut self) -> Option<(&'static str, RECT)> {
        self.click_panel.take()
    }

    /// Shows its tooltip: apps' icons always (as Windows does), Windows' own unless set to nothing
    /// ("panel" on an icon whose panel is missing is its tooltip).
    fn wants_tip(&self, id: &str) -> bool {
        System::of(id).is_none_or(|s| self.sys.get(s.name()).is_none_or(|c| c.hover != "none"))
    }

    /// The hovered icon with a popover changed since the last call: Some((its name, its box on
    /// screen)), or None when the pointer left it. app.rs hands it to the widget registry.
    pub fn take_hover(&mut self) -> Option<Option<(&'static str, RECT)>> {
        self.hover_out.take()
    }

    /// The icon with a popover under the pointer now (a press there closes the popover).
    pub fn hovered_panel(&self) -> Option<&'static str> {
        self.panel_hover
    }

    /// Windows says the power status changed (plugged in or out, the charge): redraw the battery now.
    pub fn power_changed(&mut self) {
        self.on_changed();
    }

    /* ---------------- the bar row ---------------- */

    fn pinned_items(&self) -> Vec<usize> {
        self.pins
            .iter()
            .filter_map(|id| self.items.iter().position(|i| i.id == *id))
            .collect()
    }

    /// Layout from the pins and the chevron's slot, then the model.
    fn build_row(&mut self) {
        self.pinned = self.pinned_items();
        let np = self.pinned.len();
        let at = if self.chevron_at < 0 {
            np
        } else {
            (self.chevron_at as usize).min(np)
        };
        self.row.clear();
        let mut x = 0.0;
        for k in 0..=np {
            let m = if k < at {
                k
            } else if k == at {
                np
            } else {
                k - 1
            };
            let w = if m == np {
                self.look.chev_w
            } else {
                self.look.slot_w(&self.items[self.pinned[m]])
            };
            // Down a vertical bar each slot is a row across the bar (Windows 10's vertical taskbar
            // stacks them so), as tall as an icon's button is wide, its text under the icon
            // (tray.slint `TrayGlyph.below`).
            let (a, w) = match self.col {
                None => (w, w),
                Some(col) if m == np => (self.look.chev_w, col),
                Some(col) => {
                    let it = &self.items[self.pinned[m]];
                    let below = if it.inside || it.label.is_empty() {
                        0.0
                    } else {
                        beside_px(self.look.pin_icon) + 3.0
                    };
                    (self.look.pin_w + below, col)
                }
            };
            self.row.push(Slot { m, x, a, w });
            x += a + self.look.slot_gap;
        }
        self.width = if self.live {
            x - self.look.slot_gap
        } else {
            0.0
        };
        self.sync_slots();
    }

    fn sync_slots(&self) {
        if !self.live {
            return;
        }
        let np = self.pinned.len();
        let dragged = self.drag.as_ref().map(|d| d.0.as_str());
        let rows: Vec<TraySlot> = (0..=np)
            .filter_map(|m| {
                // A slot the row doesn't have (count changed mid-drag) is skipped, not fatal:
                // a panic here killed the very drag it was only drawing.
                let s = self.row.iter().find(|s| s.m == m)?;
                match self.pinned.get(m).and_then(|&i| self.items.get(i)) {
                    Some(it) => Some(TraySlot {
                        x: s.x,
                        a: s.a,
                        ghost: dragged == Some(it.id.as_str()),
                        ..self.look.slot(it, s.w)
                    }),
                    None => Some(TraySlot {
                        img: self.chev[0].clone(),
                        alt: self.chev[1].clone(),
                        x: s.x,
                        w: s.w,
                        a: s.a,
                        size: CHEV_ICON,
                        aspect: 1.0,
                        mono: true,
                        ghost: false,
                        active: self.panel.is_some(),
                        label: Default::default(),
                        inside: false,
                        label_w: 0.0,
                        text_l: 0.0,
                        text_w: 0.0,
                        flat: self.look.win8,
                    }),
                }
            })
            .collect();
        let keys: Vec<String> = (0..=np)
            .map(|m| {
                self.pinned
                    .get(m)
                    .and_then(|&i| self.items.get(i))
                    .map_or_else(String::new, |it| it.id.clone())
            })
            .collect();
        let mut old = self.slot_keys.borrow_mut();
        match patch(&old, &keys) {
            // The icons that stay keep their elements (their x glides); only one that comes is
            // made (tray.slint fades it in) and only one that goes is dropped. Replacing the whole
            // model instead made every icon again: the whole tray flashed for one new icon.
            Some(ops) => {
                for op in ops {
                    match op {
                        Patch::Remove(i) => _ = self.slots.remove(i),
                        Patch::Insert(i) => self.slots.insert(i, rows[i].clone()),
                    }
                }
                for (i, r) in rows.into_iter().enumerate() {
                    if self.slots.row_data(i).as_ref() != Some(&r) {
                        self.slots.set_row_data(i, r);
                    }
                }
            }
            None => self.slots.set_vec(rows),
        }
        *old = keys;
    }
}

/// Windows 11's Quick Settings (ShellHost's `ControlCenterWindow`, any of its pages: Wi-Fi,
/// Bluetooth, sound outputs) has the focus, as it does while open. Only the foreground counts:
/// the Escape that closes it goes to the focused window, so if that's anything else (a dialog in
/// the user's app) it must not be sent.
fn quick_settings_open() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{GetClassNameW, GetForegroundWindow};
    unsafe {
        let mut buf = [0u16; 64];
        let n = GetClassNameW(GetForegroundWindow(), &mut buf) as usize;
        String::from_utf16_lossy(&buf[..n.min(buf.len())]) == "ControlCenterWindow"
    }
}

/// Close Windows' Quick Settings if it's on screen (Escape: it has the focus while open). For
/// Z LAG Dock's own panels opening over it (notify.rs).
pub fn close_quick_settings() {
    // Not twice: the press of this click already did (flyouts::press), and it may still be fading.
    if flyouts::pressed() != Some(Flyout::QuickSettings) && quick_settings_open() {
        unsafe {
            keybd_event(
                VK_ESCAPE.0 as u8,
                0,
                KEYBD_EVENT_FLAGS(0),
                zlagdock_core::shell::apps::SENT,
            );
            keybd_event(
                VK_ESCAPE.0 as u8,
                0,
                KEYEVENTF_KEYUP,
                zlagdock_core::shell::apps::SENT,
            );
        }
    }
}

fn inside(r: &RECT, p: POINT) -> bool {
    p.x >= r.left && p.x < r.right && p.y >= r.top && p.y < r.bottom
}

/// Forward a click to the app, off the UI thread (it borrows the foreground, which can wait on
/// a busy app).
fn send(key: String, button: core::Click, at: Option<RECT>) {
    std::thread::spawn(move || core::tray_click(&key, button, at));
}

/* ---------------- outside clicks ---------------- */

/// A step turning a row of icons into another ([`patch`]).
#[derive(Clone, Copy, PartialEq, Debug)]
enum Patch {
    Remove(usize),
    Insert(usize),
}

/// The removals then insertions (indices as they are when each is applied) that turn the row
/// `old` into `new`, keeping the icons in both. Icons that stay in the same order but are
/// reordered among themselves (a drag) need none: their rows are only rewritten. None: neither
/// works (the row must be made again).
fn patch(old: &[String], new: &[String]) -> Option<Vec<Patch>> {
    let mut ops = Vec::new();
    let mut now: Vec<&String> = Vec::with_capacity(old.len());
    for (i, k) in old.iter().enumerate().rev() {
        if !new.contains(k) {
            ops.push(Patch::Remove(i));
        }
    }
    for k in old {
        if new.contains(k) {
            now.push(k);
        }
    }
    if now.len() == new.len() {
        return Some(ops); // the same icons (maybe in another order): rewritten in place
    }
    // Insert where they go, if the icons that stay kept their order.
    if !new
        .iter()
        .filter(|k| now.contains(k))
        .eq(now.iter().copied())
    {
        return None;
    }
    for (i, k) in new.iter().enumerate() {
        if now.get(i) != Some(&k) {
            ops.push(Patch::Insert(i));
            now.insert(i, k);
        }
    }
    Some(ops)
}

#[cfg(test)]
mod tests;
