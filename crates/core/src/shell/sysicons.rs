//! Network and battery tray icons. Windows 11 draws those two itself (inside its own taskbar), so
//! with Z LAG Dock as the shell nothing registers them with `Shell_TrayWnd`: the dock makes them from
//! here, state + a small white glyph. So the volume one too when Explorer doesn't register its own
//! (it does on some PCs, not on others). So are Windows 11's Bluetooth state and its notifications
//! bell (next to its clock). Also Z LAG Dock's own status
//! icons, by default only while their state is on: the microphone (in use or muted), keep awake.
use crate::shell::tray::Rgba;
use std::sync::Arc;
use windows::Win32::NetworkManagement::IpHelper::{GAA_FLAG_INCLUDE_GATEWAYS, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_MULTICAST, GetAdaptersAddresses, IP_ADAPTER_ADDRESSES_LH};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Net {
    #[default]
    Off,
    Wifi,
    Wired,
}

/// The adapter the PC is online through (see [`link`]).
#[derive(Clone, PartialEq, Debug)]
pub struct Link {
    pub kind: Net,
    /// Windows' name for the adapter ("Wi-Fi", "Ethernet 2").
    pub name: String,
    /// Its first IPv4 address ("192.168.1.34").
    pub ipv4: Option<String>,
    /// Its interface LUID: its byte counters (`sources::network::octets`).
    pub luid: u64,
}

/// The connection the PC has: an adapter that is up and has a gateway (virtual switches and VPN
/// stubs have none), Wi-Fi before cable. The Wi-Fi's name and signal are `sources::network`'s
/// (they block; this doesn't).
pub fn net() -> Net {
    link().map_or(Net::Off, |l| l.kind)
}

/// [`net`]'s adapter, with its name, address and LUID; None when offline.
pub fn link() -> Option<Link> {
    let mut size = 16 * 1024u32;
    let mut buf = vec![0u8; size as usize];
    let flags = GAA_FLAG_INCLUDE_GATEWAYS | GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
    let mut r = unsafe { GetAdaptersAddresses(0, flags, None, Some(buf.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH), &mut size) };
    if r == 111 {
        // ERROR_BUFFER_OVERFLOW: `size` is what it needs.
        buf = vec![0u8; size as usize];
        r = unsafe { GetAdaptersAddresses(0, flags, None, Some(buf.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH), &mut size) };
    }
    if r != 0 {
        return None;
    }
    let (mut wifi, mut wired): (Option<Link>, Option<Link>) = (None, None);
    let mut p = buf.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
    while !p.is_null() {
        let a = unsafe { &*p };
        let kind = match a.IfType {
            71 => Net::Wifi,
            6 => Net::Wired,
            _ => Net::Off,
        };
        if kind != Net::Off && a.OperStatus.0 == 1 && !a.FirstGatewayAddress.is_null() {
            let slot = if kind == Net::Wifi { &mut wifi } else { &mut wired };
            if slot.is_none() {
                let name = unsafe { a.FriendlyName.to_string() }.unwrap_or_default();
                *slot = Some(Link { kind, name, ipv4: ipv4(a), luid: unsafe { a.Luid.Value } });
            }
        }
        p = a.Next;
    }
    wifi.or(wired)
}

/// The adapter's first IPv4 address. Read from the sockaddr's bytes: the family (2, AF_INET),
/// the port, then the four bytes of the address.
fn ipv4(a: &IP_ADAPTER_ADDRESSES_LH) -> Option<String> {
    let mut u = a.FirstUnicastAddress;
    while !u.is_null() {
        let ua = unsafe { &*u };
        let sa = ua.Address.lpSockaddr as *const u8;
        if !sa.is_null() && ua.Address.iSockaddrLength >= 8 && unsafe { (sa as *const u16).read_unaligned() } == 2 {
            let b = unsafe { std::slice::from_raw_parts(sa.add(4), 4) };
            return Some(format!("{}.{}.{}.{}", b[0], b[1], b[2], b[3]));
        }
        u = ua.Next;
    }
    None
}

/// The tray's battery icon and tooltip; None on a PC without a battery.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct BatteryNow {
    pub pct: u8,
    pub plugged: bool,
    /// Plugged in and charging (plugged in and full is not).
    pub charging: bool,
    /// Energy saver is on.
    pub saver: bool,
    /// Seconds left on battery, when Windows knows.
    pub left: Option<u32>,
}

/// Have window `hwnd` told (WM_POWERBROADCAST, PBT_POWERSETTINGCHANGE) when the battery's charge
/// moves a percent, the PC is plugged in or out and Energy saver turns on or off. The older
/// PBT_APMPOWERSTATUSCHANGE no longer comes for the charge: without this the tray's battery kept
/// the percentage it read first (100 % hours after unplugging). Once per process; kept until it exits.
pub fn watch_power(hwnd: windows::Win32::Foundation::HWND) {
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::Power::RegisterPowerSettingNotification;
    use windows::core::GUID;
    const SETTINGS: [GUID; 3] = [
        GUID::from_u128(0xa7ad8041_b45a_4cae_87a3_eecbb468a9e1), // GUID_BATTERY_PERCENTAGE_REMAINING
        GUID::from_u128(0x5d3e9a59_e9d5_4b00_a6bd_ff34ff516548), // GUID_ACDC_POWER_SOURCE
        GUID::from_u128(0xe00958c0_c213_4ace_ac77_fecced2eeea5), // GUID_POWER_SAVING_STATUS
    ];
    for g in &SETTINGS {
        // Flags 0: DEVICE_NOTIFY_WINDOW_HANDLE.
        unsafe { _ = RegisterPowerSettingNotification(HANDLE(hwnd.0), g, Default::default()) };
    }
}

pub fn battery() -> Option<BatteryNow> {
    let mut b = SYSTEM_POWER_STATUS::default();
    let ok = unsafe { GetSystemPowerStatus(&mut b) }.is_ok() && b.BatteryFlag != 128 && b.BatteryFlag != 255 && b.BatteryLifePercent <= 100;
    let plugged = b.ACLineStatus == 1;
    ok.then_some(BatteryNow {
        pct: b.BatteryLifePercent,
        plugged,
        charging: plugged && b.BatteryFlag & 8 != 0,
        saver: b.SystemStatusFlag == 1,
        left: (!plugged && b.BatteryLifeTime != u32::MAX).then_some(b.BatteryLifeTime),
    })
}

const N: usize = 32;
const SS: usize = 4;

/// A `w` x 32 glyph: `shape(x, y)` gives the colour (r, g, b, alpha 0..1) of that point.
fn paint(w: usize, shape: impl Fn(f32, f32) -> Option<([u8; 3], f32)>) -> Rgba {
    let mut px = vec![0u8; w * N * 4];
    for y in 0..N {
        for x in 0..w {
            let (mut a, mut c) = (0.0f32, [0.0f32; 3]);
            for sy in 0..SS {
                for sx in 0..SS {
                    let (fx, fy) = (x as f32 + (sx as f32 + 0.5) / SS as f32, y as f32 + (sy as f32 + 0.5) / SS as f32);
                    if let Some((col, al)) = shape(fx, fy) {
                        a += al;
                        for k in 0..3 {
                            c[k] += col[k] as f32 * al;
                        }
                    }
                }
            }
            let i = (y * w + x) * 4;
            if a > 0.0 {
                for k in 0..3 {
                    px[i + k] = (c[k] / a).round() as u8;
                }
                px[i + 3] = (a / (SS * SS) as f32 * 255.0).round() as u8;
            }
        }
    }
    Rgba { w: w as u32, h: N as u32, px: Arc::new(px) }
}

const WHITE: [u8; 3] = [255, 255, 255];

/// Inside a rounded rectangle.
fn rrect(x: f32, y: f32, (l, t, r, b): (f32, f32, f32, f32), rad: f32) -> bool {
    let (cx, cy) = (x.clamp(l + rad, r - rad), y.clamp(t + rad, b - rad));
    x >= l && x <= r && y >= t && y <= b && (x - cx).hypot(y - cy) <= rad
}

/// How the battery's level is coloured: the battery icon's options `colors`, `warn`, `crit`
/// (apps/dock/src/widgets/options/battery.json; their defaults here).
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Tint {
    /// 0 status: green on AC, red at `crit` % or less, amber with energy saver on (as Windows' own
    /// glyph turns), else white. 1 by level: green, amber at `warn` % or less, red at `crit` % or
    /// less (green on AC). 2 always white.
    pub mode: u8,
    pub warn: u8,
    pub crit: u8,
}

impl Default for Tint {
    fn default() -> Self {
        Tint { mode: 0, warn: 50, crit: 20 }
    }
}

/// The level's colour as a look: 0 white, 1 green, 2 amber, 3 red (the battery panel's, battery.slint).
pub fn level(pct: u8, plugged: bool, saver: bool, t: Tint) -> u8 {
    match t.mode {
        2 => 0,
        1 if plugged || pct > t.warn => 1,
        1 if pct > t.crit => 2,
        _ if plugged => 1,
        _ if pct <= t.crit => 3,
        _ if saver => 2,
        _ => 0,
    }
}

fn level_color(pct: u8, plugged: bool, saver: bool, t: Tint) -> [u8; 3] {
    const GREEN: [u8; 3] = [111, 224, 127];
    const AMBER: [u8; 3] = [255, 196, 64];
    const RED: [u8; 3] = [255, 90, 90];
    [WHITE, GREEN, AMBER, RED][level(pct, plugged, saver, t) as usize]
}

/// The battery. `inside`: a solid body (the level bright, the rest dim) for the dock to write the
/// percentage on in dark text (tray.slint), [`inside_text`] gives where; else an outline with the
/// level in it. The percentage itself is text the dock draws, not pixels: legible at any size.
/// `plugged`: a lightning bolt after it, as Windows draws it whenever it's on AC (charging or
/// full). `saver` and `tint` as [`level`].
pub fn battery_icon(pct: u8, plugged: bool, saver: bool, inside: bool, tint: Tint) -> Rgba {
    let fill = level_color(pct, plugged, saver, tint);
    if inside {
        // 30 wide (39 with the bolt): no transparent column for the dock to trim, so
        // `inside_text` stays true.
        let lvl = 0.5 + 26.0 * pct.max(6) as f32 / 100.0;
        return crop(
            paint(if plugged { 39 } else { 30 }, move |x, y| {
                if rrect(x, y, (0.5, 7.0, 26.5, 25.0), 4.0) {
                    return Some(if x <= lvl { (fill, 1.0) } else { (WHITE, 0.4) });
                }
                if plugged && bolt(x - 31.0, y - 9.0) {
                    return Some((fill, 1.0));
                }
                (x >= 27.5 && x <= 29.5 && y >= 12.5 && y <= 19.5).then_some((WHITE, if pct >= 99 { 0.95 } else { 0.4 }))
            }),
            5,
            27,
        );
    }
    let bw = 18.0 * pct.max(4) as f32 / 100.0;
    crop(
        paint(if plugged { N + 8 } else { N }, move |x, y| {
            if plugged && bolt(x - 31.0, y - 9.0) {
                return Some((fill, 1.0));
            }
            battery_shape(x, y, bw, fill)
        }),
        5,
        27,
    )
}

/// A lightning bolt in an 8 x 14 box (local px from its top left).
fn bolt(x: f32, y: f32) -> bool {
    const P: [(f32, f32); 7] = [(4.8, 0.0), (0.5, 8.0), (3.8, 8.0), (3.0, 14.0), (7.5, 5.6), (4.3, 5.6), (5.6, 0.0)];
    let mut inside = false;
    let mut j = P.len() - 1;
    for i in 0..P.len() {
        let ((xi, yi), (xj, yj)) = (P[i], P[j]);
        if (yi > y) != (yj > y) && x < (xj - xi) * (y - yi) / (yj - yi) + xi {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// Where the inside battery's body is, as fractions of its icon (left, top, width, height): the
/// box the dock centres the percentage in. Wider with the bolt (`plugged`).
pub fn inside_text(plugged: bool) -> (f32, f32, f32, f32) {
    let w = if plugged { 39.0 } else { 30.0 };
    (0.5 / w, 2.0 / 22.0, 26.0 / w, 18.0 / 22.0)
}

/// Rows `t..b` of `i`: the battery is 14 rows in a 32 tall canvas, so it shows tiny at the tray's icon height.
fn crop(i: Rgba, t: usize, b: usize) -> Rgba {
    let w = i.w as usize;
    Rgba { w: i.w, h: (b - t) as u32, px: Arc::new(i.px[t * w * 4..b * w * 4].to_vec()) }
}

fn battery_shape(x: f32, y: f32, bw: f32, fill: [u8; 3]) -> Option<([u8; 3], f32)> {
    let body = rrect(x, y, (2.5, 9.0, 27.0, 23.0), 3.0);
    let hole = rrect(x, y, (4.5, 11.0, 25.0, 21.0), 1.5);
    if (body && !hole) || (x >= 27.5 && x <= 29.5 && y >= 13.5 && y <= 18.5) {
        return Some((WHITE, 0.95));
    }
    (x >= 5.0 && x <= 5.0 + bw && y >= 12.0 && y <= 20.0).then_some((fill, 1.0))
}

/// The network glyph: a screen for a cable, else the Wi-Fi arcs (crossed out when offline).
/// `bars`: the Wi-Fi's signal, 0 to 4 (None: unknown, drawn full); the arcs past it are dim, as
/// Windows draws them.
pub fn net_icon(n: Net, bars: Option<u8>) -> Rgba {
    match n {
        Net::Wired => paint(N, |x, y| {
            // Windows' Ethernet glyph (Segoe Fluent E839): a monitor with its stand, and a cable
            // plug on the right whose cable runs down to the stand's base.
            let screen = rrect(x, y, (3.0, 4.5, 22.0, 22.5), 2.0) && !rrect(x, y, (4.8, 6.3, 20.2, 20.7), 0.6);
            let plug = rrect(x, y, (21.0, 3.0, 29.0, 13.0), 2.6) && !rrect(x, y, (22.7, 4.7, 27.3, 11.3), 1.0);
            let lines = seg(x, y, (25.0, 13.0), (25.0, 28.0)) <= 0.9 // cable
                || seg(x, y, (12.5, 22.5), (12.5, 27.5)) <= 0.9 // neck
                || seg(x, y, (8.0, 28.0), (25.0, 28.0)) <= 0.9; // base
            (screen || plug || lines).then_some((WHITE, 0.95))
        }),
        _ => {
            let off = n == Net::Off;
            // Arcs lit, inner first: 1 or no bar the dot alone, 4 bars all three.
            let lit = if off { 0 } else { bars.map_or(3, |b| b.saturating_sub(1).min(3)) as usize };
            paint(N, move |x, y| {
                // Arcs round (16, 26): three bands 6 apart, a quarter turn up; the dot at the centre.
                let (dx, dy) = (x - 16.0, 26.0 - y);
                let r = dx.hypot(dy);
                let up = dy > 0.0 && dx.abs() <= dy * 1.05;
                if off && (x - y - 3.0).abs() < 1.3 && x > 5.0 && x < 27.0 {
                    return Some((WHITE, 0.95)); // the slash
                }
                if r <= 2.4 {
                    return Some((WHITE, if off { 0.4 } else { 0.95 })); // the dot
                }
                let band = [8.0, 14.0, 20.0].iter().position(|c| (r - c).abs() <= 1.5)?;
                up.then_some((WHITE, if band < lit { 0.95 } else { 0.4 }))
            })
        }
    }
}

/// Distance from (x, y) to the segment a-b: strokes with round caps.
fn seg(x: f32, y: f32, (ax, ay): (f32, f32), (bx, by): (f32, f32)) -> f32 {
    let (dx, dy) = (bx - ax, by - ay);
    let t = (((x - ax) * dx + (y - ay) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
    (x - ax - t * dx).hypot(y - ay - t * dy)
}

/// The muted microphone: the white mic (capsule, cradle, stand) crossed by a red slash with a gap
/// cut around it, as Windows marks its muted states (the red is the battery's when low).
pub fn mic_muted_icon() -> Rgba {
    mic_icon(true)
}

/// The microphone: white while an app uses it (Windows' in-use mic), crossed out in red when muted.
pub fn mic_icon(muted: bool) -> Rgba {
    const RED: [u8; 3] = [255, 90, 90];
    paint(N, move |x, y| {
        let d = if muted { seg(x, y, (6.0, 5.0), (26.0, 27.0)) } else { f32::MAX };
        if d <= 1.4 {
            return Some((RED, 1.0));
        }
        if d <= 3.0 {
            return None; // the gap
        }
        // Radii a hair under half the width: `rrect` clamps between them, which must not cross.
        let capsule = rrect(x, y, (11.0, 3.5, 21.0, 19.5), 4.9) && !rrect(x, y, (13.2, 5.7, 18.8, 17.3), 2.7);
        let cradle = y >= 13.0 && ((x - 16.0).hypot(y - 13.0) - 9.0).abs() <= 1.1;
        let stand = seg(x, y, (16.0, 22.0), (16.0, 27.0)) <= 1.1 || seg(x, y, (11.5, 27.5), (20.5, 27.5)) <= 1.1;
        (capsule || cradle || stand).then_some((WHITE, 0.95))
    })
}

/// How many sound waves Windows draws by the volume (%): none at 0, one up to 33, two up to 66,
/// three beyond. Unknown (no reading yet): three.
pub fn volume_waves(pct: Option<u8>) -> u8 {
    match pct {
        None => 3,
        Some(0) => 0,
        Some(p) if p <= 33 => 1,
        Some(p) if p <= 66 => 2,
        Some(_) => 3,
    }
}

/// The volume glyph: a speaker with `waves` (0 to 3, `volume_waves`) to its right, or an x
/// there when muted. Made when Explorer doesn't register its own volume icon (some Windows 11
/// builds, or its picture can't be read).
pub fn volume_icon(waves: u8, muted: bool) -> Rgba {
    paint(N, move |x, y| {
        let body = (3.5..=9.0).contains(&x) && (12.0..=20.0).contains(&y);
        let cone = (9.0..=15.5).contains(&x) && (y - 16.0).abs() <= 4.0 + (x - 9.0);
        if body || cone {
            return Some((WHITE, 0.95));
        }
        if muted {
            let cross = seg(x, y, (20.0, 11.5), (28.0, 20.5)) <= 1.3 || seg(x, y, (28.0, 11.5), (20.0, 20.5)) <= 1.3;
            return cross.then_some((WHITE, 0.95));
        }
        // Arcs round the cone's mouth (15.5, 16), facing right.
        let (dx, dy) = (x - 15.5, y - 16.0);
        let band = [5.0, 9.0, 13.0].iter().position(|c| (dx.hypot(dy) - c).abs() <= 1.25)?;
        (dx > 0.0 && dy.abs() <= dx * 1.3 && band < waves as usize).then_some((WHITE, 0.95))
    })
}

/// The input language indicator: `top` ("ESP") in Segoe UI semibold, white, as Windows 11's
/// taskbar writes it; with a `bottom` ("US", "INTL": the keyboard, when the language has several),
/// both on two smaller lines, as Windows writes them then. As wide as the wider line, each centred;
/// drawn by GDI (grayscale smoothing: the coverage is the alpha), so it's the system's own lettering.
pub fn text_icon(top: &str, bottom: &str) -> Rgba {
    use windows::Win32::Graphics::Gdi::*;
    use windows::core::w;
    // px of the 32 px canvas: one line shown at 18 px reads as Windows' 12 px; two, as its 8.
    let two = !bottom.is_empty();
    let em: i32 = if two { 14 } else { 21 };
    let lines: Vec<Vec<u16>> = [top, bottom].iter().filter(|t| !t.is_empty()).map(|t| t.encode_utf16().collect()).collect();
    unsafe {
        let dc = CreateCompatibleDC(None);
        let font = CreateFontW(-em, 0, 0, 0, 600, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, ANTIALIASED_QUALITY, 0, w!("Segoe UI"));
        let old_font = SelectObject(dc, HGDIOBJ(font.0));
        let widths: Vec<i32> = lines
            .iter()
            .map(|l| {
                let mut size = windows::Win32::Foundation::SIZE::default();
                _ = GetTextExtentPoint32W(dc, l, &mut size);
                size.cx
            })
            .collect();
        let width = (widths.iter().copied().max().unwrap_or(0) + 4).max(1) as usize;
        let mut info = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: width as i32, biHeight: -(N as i32), biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
        let mut bits = std::ptr::null_mut();
        let mut px = vec![0u8; width * N * 4];
        if let Ok(dib) = CreateDIBSection(Some(dc), &mut info, DIB_RGB_COLORS, &mut bits, None, 0) {
            let old_bmp = SelectObject(dc, HGDIOBJ(dib.0));
            SetBkMode(dc, TRANSPARENT);
            SetTextColor(dc, windows::Win32::Foundation::COLORREF(0x00ff_ffff));
            // Capitals centred on the canvas: a cap height is 0.7 em; two lines 4 px apart.
            let mut tm = TEXTMETRICW::default();
            _ = GetTextMetricsW(dc, &mut tm);
            let cap = (em as f32 * 0.7).round() as i32;
            let gap = 4;
            let block = cap * lines.len() as i32 + gap * (lines.len() as i32 - 1).max(0);
            let mut cap_top = (N as i32 - block) / 2;
            for (l, w) in lines.iter().zip(&widths) {
                _ = TextOutW(dc, (width as i32 - w) / 2, cap_top + cap - tm.tmAscent, l);
                cap_top += cap + gap;
            }
            _ = GdiFlush();
            let src = std::slice::from_raw_parts(bits as *const u8, width * N * 4);
            for (o, s) in px.chunks_exact_mut(4).zip(src.chunks_exact(4)) {
                o.copy_from_slice(&[255, 255, 255, s[0]]); // white on black: any channel is the coverage
            }
            SelectObject(dc, old_bmp);
            _ = DeleteObject(HGDIOBJ(dib.0));
        }
        SelectObject(dc, old_font);
        _ = DeleteObject(HGDIOBJ(font.0));
        _ = DeleteDC(dc);
        Rgba { w: width as u32, h: N as u32, px: Arc::new(px) }
    }
}

/// Keep awake: a steaming cup on its saucer, as PowerToys Awake shows it; off, the empty cup's
/// outline without its steam.
pub fn awake_icon(on: bool) -> Rgba {
    paint(N, move |x, y| {
        // The body: square at the rim, round at the bottom.
        let (l, t, r, b, rad) = (5.5, 12.0, 21.5, 26.0, 5.0);
        let cup = |k: f32| x >= l + k && x <= r - k && y >= t + k && y <= b - k && (y <= b - rad || (x - x.clamp(l + rad, r - rad)).hypot(y - (b - rad)) <= rad - k);
        let body = cup(0.0) && (on || !cup(2.0));
        let handle = x >= r - 0.5 && ((x - 21.5).hypot(y - 17.0) - 3.6).abs() <= 1.1;
        let saucer = seg(x, y, (3.5, 28.5), (24.5, 28.5)) <= 1.0;
        let steam = on && (3.0..=9.5).contains(&y) && [10.5, 16.0].iter().any(|c| (x - (c + 1.2 * (y - 3.0).sin())).abs() <= 1.0);
        (body || handle || saucer || steam).then_some((WHITE, 0.95))
    })
}

/// The Bluetooth icon's state.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Bt {
    /// The radio is off: the rune dim and crossed out (as the network's when offline).
    Off,
    On,
    /// Some device is connected: a dot at each side of the rune.
    Connected,
}

/// Windows' Bluetooth rune (the B of two runes: the stem, an arrow up and one down, the arms
/// crossing it), white, in the state `b`.
pub fn bluetooth_icon(b: Bt) -> Rgba {
    const RUNE: [((f32, f32), (f32, f32)); 5] =
        [((9.5, 10.5), (22.5, 22.0)), ((22.5, 22.0), (16.0, 28.0)), ((16.0, 28.0), (16.0, 4.0)), ((16.0, 4.0), (22.5, 10.0)), ((22.5, 10.0), (9.5, 21.5))];
    paint(N, move |x, y| {
        if b == Bt::Off && (x - y).abs() < 1.3 && x > 5.0 && x < 27.0 {
            return Some((WHITE, 0.95)); // the slash
        }
        if RUNE.iter().any(|&(a, c)| seg(x, y, a, c) <= 1.25) {
            return Some((WHITE, if b == Bt::Off { 0.4 } else { 0.95 }));
        }
        (b == Bt::Connected && [5.5, 26.5].iter().any(|&cx| (x - cx).hypot(y - 16.0) <= 1.9)).then_some((WHITE, 0.95))
    })
}

/// The notifications bell's state.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Bell {
    /// Nothing waits in the notification center: the outline.
    Empty,
    /// Notifications wait and their number isn't shown: the bell filled. (With their number, the
    /// outline: the dock puts the number in a badge over its corner, tray.slint `TrayGlyph`.)
    Full,
    /// Do not disturb: a smaller outline with a "z" over it, as Windows 11 draws it.
    Dnd,
}

/// Inside the bell's body (dome, then flaring down to its rim), `k` px in from its edge.
fn bell_body(x: f32, y: f32, k: f32) -> bool {
    if y < 5.0 + k || y > 22.0 {
        return false;
    }
    let hw = if y <= 12.5 { (56.25 - (y - 12.5).powi(2)).max(0.0).sqrt() } else { 7.5 + (y - 12.5) / 3.0 };
    (x - 16.0).abs() <= hw - k
}

/// The bell on the 32 px grid: its body (outlined, or filled), rim, knob and clapper.
fn bell_shape(x: f32, y: f32, filled: bool) -> bool {
    let body = bell_body(x, y, 0.0) && (filled || !bell_body(x, y, 2.0));
    let rim = rrect(x, y, (4.5, 21.0, 27.5, 23.5), 1.2);
    let knob = (x - 16.0).hypot(y - 4.2) <= 1.6;
    let clapper = y >= 24.5 && (x - 16.0).hypot(y - 24.5) <= 3.0;
    body || rim || knob || clapper
}

/// Windows 11's notifications bell (white) in the state `b`.
pub fn bell_icon(b: Bell) -> Rgba {
    paint(N, move |x, y| {
        let on = match b {
            Bell::Empty => bell_shape(x, y, false),
            Bell::Full => bell_shape(x, y, true),
            Bell::Dnd => {
                // The bell at 92 % (as big as the others' glyphs), a little down and left; the "z"
                // in the corner it leaves.
                let z = [((23.0, 3.0), (29.0, 3.0)), ((29.0, 3.0), (23.0, 9.0)), ((23.0, 9.0), (29.0, 9.0))].iter().any(|&(a, c)| seg(x, y, a, c) <= 1.0);
                z || bell_shape(16.0 + (x - 14.5) / 0.92, 15.0 + (y - 16.6) / 0.92, false)
            }
        };
        on.then_some((WHITE, 0.95))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_text_is_drawn() {
        let i = text_icon("ESP", "");
        let lit = i.px.chunks_exact(4).filter(|p| p[3] > 200).count();
        assert!(i.w > 20 && i.h == 32 && lit > 40, "{}x{} lit {lit}", i.w, i.h);
        // Capitals only: rows above and below the canvas' middle band stay clear.
        assert!((0..i.w as usize).all(|x| i.px[x * 4 + 3] == 0 && i.px[(31 * i.w as usize + x) * 4 + 3] == 0));
        // Two lines: smaller, with a clear row between them (the canvas' middle).
        let t = text_icon("ESP", "INTL");
        let row = |y: usize| (0..t.w as usize).filter(|&x| t.px[(y * t.w as usize + x) * 4 + 3] > 100).count();
        assert!(t.w < i.w + 8 && row(9) > 0 && row(16) == 0 && row(23) > 0, "{} {} {} {}", t.w, row(9), row(16), row(23));
    }

    #[test]
    fn wired_icon_is_monitor_with_plug() {
        let i = net_icon(Net::Wired, None);
        let at = |x: usize, y: usize| i.px[(y * 32 + x) * 4 + 3];
        assert!(at(3, 12) > 200 && at(12, 12) == 0); // screen frame, hollow inside
        assert!(at(24, 20) > 100); // the cable
        assert!(at(25, 3) > 100); // the plug
    }

    #[test]
    fn bluetooth_and_bell() {
        let at = |i: &Rgba, x: usize, y: usize| i.px[(y * 32 + x) * 4 + 3];
        let (on, off, conn) = (bluetooth_icon(Bt::On), bluetooth_icon(Bt::Off), bluetooth_icon(Bt::Connected));
        assert!(at(&on, 16, 6) > 200 && at(&off, 16, 6) < 120); // the stem: dim when off
        assert!(at(&conn, 5, 16) > 200 && at(&on, 5, 16) == 0); // the dots
        let (e, f, d) = (bell_icon(Bell::Empty), bell_icon(Bell::Full), bell_icon(Bell::Dnd));
        assert!(at(&e, 16, 15) == 0 && at(&f, 16, 15) > 200); // the body: hollow / filled
        assert!(at(&e, 16, 22) > 200 && at(&e, 16, 26) > 200); // rim, clapper
        assert!(at(&d, 24, 3) > 200 && at(&e, 24, 3) == 0); // the "z"
    }

    #[test]
    fn battery_sizes() {
        let t = Tint::default();
        let (o, i) = (battery_icon(80, false, false, false, t), battery_icon(80, false, false, true, t));
        assert_eq!((o.w, o.h), (32, 22));
        assert_eq!((i.w, i.h), (30, 22));
        // The inside body has no transparent column at either side (the dock trims those).
        let lit = |x: usize| (0..22).any(|y| i.px[(y * 30 + x) * 4 + 3] > 12);
        assert!(lit(0) && lit(29));
        // Plugged in: the bolt after it, the body where it was.
        let (oc, ic) = (battery_icon(80, true, false, false, t), battery_icon(80, true, false, true, t));
        // Full and not charging still shows it.
        assert_eq!(battery_icon(100, true, false, false, Tint { mode: 2, ..t }).w, 40);
        assert_eq!((oc.w, ic.w), (40, 39));
        let lit_c = |x: usize| (0..22).any(|y| ic.px[(y * 39 + x) * 4 + 3] > 12);
        assert!(lit_c(0) && lit_c(34));
        assert!((inside_text(true).0 * 39.0 - inside_text(false).0 * 30.0).abs() < 1e-5);
    }

    #[test]
    fn bolt_shape() {
        assert!(bolt(4.0, 4.0) && bolt(4.2, 10.0));
        assert!(!bolt(0.5, 1.0) && !bolt(7.5, 13.0));
    }

    #[test]
    fn status_icons() {
        let (m, a) = (mic_muted_icon(), awake_icon(true));
        assert_eq!((m.w, m.h, a.w, a.h), (32, 32, 32, 32));
        let at = |i: &Rgba, x: usize, y: usize| -> [u8; 4] {
            let p = (y * 32 + x) * 4;
            [i.px[p], i.px[p + 1], i.px[p + 2], i.px[p + 3]]
        };
        let mid = at(&m, 16, 16);
        assert_eq!([mid[0], mid[1], mid[2]], [255, 90, 90]); // the slash crosses the middle
        assert_eq!(at(&mic_icon(false), 16, 16)[3], 0); // in use, not muted: no slash (the capsule's hollow)
        assert!(at(&a, 12, 20)[3] > 200 && at(&a, 1, 1)[3] == 0); // the cup's body, not the corner
        assert_eq!(at(&awake_icon(false), 12, 20)[3], 0); // off: empty
    }

    #[test]
    fn colors() {
        // The defaults: as the tray's battery always looked.
        let st = Tint::default();
        let lv = Tint { mode: 1, ..st };
        assert_eq!(level_color(80, false, false, st), WHITE);
        assert_eq!(level_color(15, false, false, st), [255, 90, 90]);
        assert_eq!(level_color(15, true, false, st), [111, 224, 127]);
        assert_eq!(level_color(80, false, true, st), [255, 196, 64]);
        assert_eq!(level_color(15, false, true, st), [255, 90, 90]);
        assert_eq!(level_color(80, true, true, st), [111, 224, 127]);
        assert_eq!(level_color(35, false, false, lv), [255, 196, 64]);
        assert_eq!(level_color(60, false, true, lv), [111, 224, 127]);
        assert_eq!(level_color(10, true, false, Tint { mode: 2, ..st }), WHITE);
        // The user's thresholds.
        let mine = Tint { mode: 1, warn: 30, crit: 10 };
        assert_eq!((level(35, false, false, mine), level(30, false, false, mine), level(10, false, false, mine)), (1, 2, 3));
        assert_eq!((level(12, false, false, Tint { crit: 10, ..st }), level(10, false, false, Tint { crit: 10, ..st })), (0, 3));
    }

    #[test]
    #[ignore]
    fn ascii() {
        for inside in [false, true] {
            let i = battery_icon(87, true, false, inside, Tint::default());
            for y in 0..i.h as usize {
                println!("{}", (0..i.w as usize).map(|x| if i.px[(y * i.w as usize + x) * 4 + 3] > 100 { '#' } else { '.' }).collect::<String>());
            }
        }
    }
}
