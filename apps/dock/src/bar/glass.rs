//! The glass behind the bubbles: what's really there, seen through the bar's window ([`real`]). Where
//! that can't be (Windows 10's blur, a dock with no window) it's one image per dock window: the
//! wallpaper as Windows draws it on that monitor, cropped to the window, blurred, saturated and
//! tinted from `settings::Glass`. It is baked on a worker thread
//! once per wallpaper / glass / window-size change, never per frame; every bubble just shows the
//! part of it behind itself (a growing bubble reveals more), `glow` and `edge` are drawn by Slint.
use crate::platform::backdrop::Look;
use crate::ui::DockUi;
use zlagdock_core::settings::Glass;
use zlagdock_core::sources::wallpaper;
use slint::{Color, Image, Rgba8Pixel, SharedPixelBuffer, Weak};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use windows::Win32::Foundation::{ERROR_SUCCESS, GENERIC_READ, RECT};
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_SZ, RegGetValueW};
use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN};
use windows::core::{Interface, PCWSTR, w};

/// What shows through before the wallpaper is available.
const NO_WALLPAPER: [f32; 3] = [0.22, 0.25, 0.32];

/// (bubble fill until the glass image arrives, 1 px rim) for these glass settings.
pub fn colors(g: &Glass) -> (Color, Color) {
    let [r, gr, b] = shade(NO_WALLPAPER, g);
    let u = |v: f32| (v * 255.0).round() as u8;
    (Color::from_rgb_u8(u(r), u(gr), u(b)), Color::from_argb_u8(u(g.edge.clamp(0.0, 1.0)), 255, 255, 255))
}

/// The bubbles' fill over what's really behind: the tint alone, never wholly see-through (Windows
/// passes clicks through what is).
pub fn clear(g: &Glass) -> Color {
    let [r, gr, b] = tint(g).map(|v| (v * 255.0).round() as u8);
    Color::from_argb_u8(((g.tint_alpha.clamp(0.0, 1.0) * 255.0).round() as u8).max(1), r, gr, b)
}

/// What the graphics card does to what's behind the glass (platform/backdrop.rs). None: nothing to
/// do, it's plain see-through or covered.
pub fn real(g: &Glass) -> Option<Look> {
    // `blur` is a mip level: `render`'s two boxes of 0.7 * 2^blur px have this deviation.
    let blur = if g.blur > 0.0 { 2f32.powf(g.blur) * 0.7 / 6f32.sqrt() } else { 0.0 };
    let look = Look { blur, sat: g.sat, liquid: g.liquid, rim: g.edge };
    (g.tint_alpha < 1.0 && (blur > 0.0 || (g.sat - 1.0).abs() > 0.01 || g.liquid > 0.0)).then_some(look)
}

fn tint(g: &Glass) -> [f32; 3] {
    let h = g.tint.trim_start_matches('#');
    let c = |i: usize| h.get(i..i + 2).and_then(|s| u8::from_str_radix(s, 16).ok()).unwrap_or(255) as f32 / 255.0;
    [c(0), c(2), c(4)]
}

/// The neon's glow at strength `n` (0-1): how far it reaches (logical px) and its opacity. It fades
/// out before the screen's edge (`EDGE_GAP` from the bar), which would cut it in a straight line.
/// The dock and Settings' previews both draw it from here.
pub fn neon(n: f32) -> (f32, f32) {
    let n = n.clamp(0.0, 1.0);
    if n == 0.0 { (0.0, 0.0) } else { (3.0 + 6.0 * n, 0.2 + 0.4 * n) }
}

/// Dark text on a light, opaque-ish tint.
pub fn is_light(g: &Glass) -> bool {
    let [r, gr, b] = tint(g);
    (0.299 * r + 0.587 * gr + 0.114 * b) * g.tint_alpha > 0.4
}

/// The colour of a panel that grows out of the bubble at `at` (px of the window's `baked` glass,
/// widgets/grow.rs): the glass's there, opaque, and at least as dark as the panels' (`Panel.bg`),
/// since what they hold is written in white.
pub fn surface(g: &Glass, baked: &Image, at: RECT) -> Color {
    let mean = baked.to_rgba8_premultiplied().and_then(|img| {
        let (w, px) = (img.width() as i32, img.as_slice());
        let on = (at.top.max(0)..at.bottom.min(img.height() as i32)).step_by(4).flat_map(|y| (at.left.max(0)..at.right.min(w)).step_by(4).map(move |x| px[(y * w + x) as usize]));
        let (n, sum) = on.fold((0, [0f32; 3]), |(n, s), p| (n + 1, [s[0] + p.r as f32, s[1] + p.g as f32, s[2] + p.b as f32]));
        (n > 0).then(|| sum.map(|v| v / n as f32 / 255.0))
    });
    let [r, gr, b] = mean.unwrap_or_else(|| shade(NO_WALLPAPER, g));
    let k = (0.17 / (0.299 * r + 0.587 * gr + 0.114 * b).max(0.01)).min(1.0);
    let u = |v: f32| (v * k * 255.0).round() as u8;
    Color::from_rgb_u8(u(r), u(gr), u(b))
}

/// Saturation, then tint over it (the fragment shader's order).
pub(super) fn shade(c: [f32; 3], g: &Glass) -> [f32; 3] {
    let l = 0.299 * c[0] + 0.587 * c[1] + 0.114 * c[2];
    let t = tint(g);
    let a = g.tint_alpha.clamp(0.0, 1.0);
    std::array::from_fn(|i| ((l + (c[i] - l) * g.sat).clamp(0.0, 1.0)) * (1.0 - a) + t[i] * a)
}

/// Did the wallpaper (path or timestamp) change since the last time this said so?
/// `Event::Wallpaper` fires for every write Windows makes, usually several per change.
pub fn wallpaper_changed() -> bool {
    static LAST: Mutex<Option<(std::path::PathBuf, std::time::SystemTime)>> = Mutex::new(None);
    let now = wallpaper::current_path().map(|p| {
        let m = std::fs::metadata(&p).and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH);
        (p, m)
    });
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    let changed = *last != now;
    *last = now;
    changed
}

/// Bake the glass of `win` (physical px, virtual-screen coords, on monitor `mon`) on a worker and
/// hand it to `ui`. A newer bake (a higher `seq` than `mine`) supersedes this one.
pub fn bake(win: RECT, mon: RECT, g: Glass, seq: Arc<AtomicU64>, mine: u64, ui: Weak<DockUi>) {
    std::thread::spawn(move || {
        let inited = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).is_ok() };
        let img = render(win, mon, &g);
        if inited {
            unsafe { CoUninitialize() };
        }
        if seq.load(Ordering::Relaxed) != mine {
            return;
        }
        _ = slint::invoke_from_event_loop(move || {
            if seq.load(Ordering::Relaxed) != mine {
                return;
            }
            if let Some(ui) = ui.upgrade() {
                ui.set_glass_image(Image::from_rgba8_premultiplied(img));
                ui.set_tint(Color::from_argb_u8(0, 0, 0, 0)); // the image carries the tint now
            }
        });
    });
}

#[derive(Clone, Copy, PartialEq)]
enum Fit {
    Fill,
    Fit,
    Stretch,
    Center,
    Span,
}

/// How Windows draws the wallpaper (HKCU\Control Panel\Desktop). Spotlight / slideshow have no
/// value or "fill" semantics.
/// ponytail: "tile" is drawn as "center".
fn fit() -> Fit {
    let get = |name: PCWSTR| unsafe {
        let mut buf = [0u16; 8];
        let mut n = size_of_val(&buf) as u32;
        (RegGetValueW(HKEY_CURRENT_USER, w!("Control Panel\\Desktop"), name, RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr() as _), Some(&mut n)) == ERROR_SUCCESS)
            .then(|| String::from_utf16_lossy(&buf).trim_end_matches('\0').to_string())
    };
    if get(w!("TileWallpaper")).as_deref() == Some("1") {
        return Fit::Center;
    }
    match get(w!("WallpaperStyle")).as_deref() {
        Some("0") => Fit::Center,
        Some("2") => Fit::Stretch,
        Some("6") => Fit::Fit,
        Some("22") => Fit::Span,
        _ => Fit::Fill,
    }
}

fn virtual_screen() -> RECT {
    unsafe {
        let (x, y) = (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN));
        RECT { left: x, top: y, right: x + GetSystemMetrics(SM_CXVIRTUALSCREEN), bottom: y + GetSystemMetrics(SM_CYVIRTUALSCREEN) }
    }
}

/// The wallpaper as drawn on the canvas (a monitor, or the whole virtual screen for "span"):
/// a WIC pipeline (decode → scale) that is only pulled for the rows we copy, and where it lands.
struct Drawn {
    src: IWICBitmapSource,
    ox: i32,
    oy: i32,
    w: i32,
    h: i32,
}

fn open(path: &std::path::Path, cw: i32, ch: i32, fit: Fit) -> Option<Drawn> {
    unsafe {
        let f: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let name = windows::core::HSTRING::from(path.as_os_str());
        let dec = f.CreateDecoderFromFilename(&name, None, GENERIC_READ, WICDecodeMetadataCacheOnDemand).ok()?;
        let frame = dec.GetFrame(0).ok()?;
        let conv = f.CreateFormatConverter().ok()?;
        conv.Initialize(&frame, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom).ok()?;
        let (mut iw, mut ih) = (0u32, 0u32);
        conv.GetSize(&mut iw, &mut ih).ok()?;
        let (iw, ih) = (iw as i32, ih as i32);
        if iw == 0 || ih == 0 {
            return None;
        }
        let (cover, contain) = ((cw as f32 / iw as f32).max(ch as f32 / ih as f32), (cw as f32 / iw as f32).min(ch as f32 / ih as f32));
        let (w, h) = match fit {
            Fit::Fill | Fit::Span => ((iw as f32 * cover).round() as i32, (ih as f32 * cover).round() as i32),
            Fit::Fit => ((iw as f32 * contain).round() as i32, (ih as f32 * contain).round() as i32),
            Fit::Stretch => (cw, ch),
            Fit::Center => (iw, ih),
        };
        let src: IWICBitmapSource = if (w, h) == (iw, ih) {
            conv.cast().ok()?
        } else {
            let s = f.CreateBitmapScaler().ok()?;
            s.Initialize(&conv, w.max(1) as u32, h.max(1) as u32, WICBitmapInterpolationModeFant).ok()?;
            s.cast().ok()?
        };
        Some(Drawn { src, ox: (cw - w) / 2, oy: (ch - h) / 2, w, h })
    }
}

/// Box blur, radius `r`, edges clamped (rows, then columns), on a tightly packed BGRA buffer.
fn box_blur(buf: &mut [u8], w: usize, h: usize, r: usize) {
    let n = (2 * r + 1) as u32;
    let at = |i: isize, len: usize| i.clamp(0, len as isize - 1) as usize;
    let mut row = vec![0u8; w * 4];
    for line in buf.chunks_exact_mut(w * 4) {
        row.copy_from_slice(line);
        for c in 0..3 {
            let px = |x: isize| row[at(x, w) * 4 + c] as u32;
            let mut s: u32 = (-(r as isize)..=r as isize).map(px).sum();
            for x in 0..w {
                line[x * 4 + c] = ((s + n / 2) / n) as u8;
                s = s + px(x as isize + r as isize + 1) - px(x as isize - r as isize);
            }
        }
    }
    let src = buf.to_vec();
    let mut s = vec![0u32; w * 4];
    for d in -(r as isize)..=r as isize {
        let y = at(d, h);
        for (s, v) in s.iter_mut().zip(&src[y * w * 4..(y + 1) * w * 4]) {
            *s += *v as u32;
        }
    }
    for y in 0..h {
        let (add, sub) = (at((y + r + 1) as isize, h), at(y as isize - r as isize, h));
        for i in 0..w * 4 {
            buf[y * w * 4 + i] = ((s[i] + n / 2) / n) as u8;
            s[i] = s[i] + src[add * w * 4 + i] as u32 - src[sub * w * 4 + i] as u32;
        }
    }
}

/// The wallpaper as it's drawn on monitor `mon`, or a dusk of our own when there's none (the tests:
/// always). On a worker: it reads and scales the picture.
pub fn wallpaper(mon: RECT) -> SharedPixelBuffer<Rgba8Pixel> {
    if !cfg!(test) && wallpaper::current_path().is_some_and(|p| p.exists()) {
        let inited = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).is_ok() };
        let img = render(mon, mon, &Glass { blur: 0.0, sat: 1.0, tint_alpha: 0.0, ..Default::default() });
        if inited {
            unsafe { CoUninitialize() };
        }
        return img;
    }
    let (w, h) = ((mon.right - mon.left) as u32, (mon.bottom - mon.top) as u32);
    let mut out = SharedPixelBuffer::<Rgba8Pixel>::new(w, h);
    for (i, p) in out.make_mut_slice().iter_mut().enumerate() {
        let (x, y) = ((i as u32 % w) as f32 / w as f32, (i as u32 / w) as f32 / h as f32);
        // A lit horizon under a deep sky, warmer to the right.
        let near = |cx: f32, cy: f32, r: f32| (1.0 - ((x - cx).powi(2) + (y - cy).powi(2)).sqrt() / r).clamp(0.0, 1.0).powi(2);
        let (a, b, c) = (near(0.18, 0.95, 0.9), near(0.86, 0.8, 0.8), near(0.6, 0.1, 0.7));
        let v = |base: f32, i: usize| (base + a * [38.0, 120.0, 190.0][i] + b * [210.0, 92.0, 120.0][i] + c * [40.0, 30.0, 110.0][i]).min(255.0) as u8;
        *p = Rgba8Pixel { r: v(14.0, 0), g: v(16.0, 1), b: v(38.0, 2), a: 255 };
    }
    out
}

fn render(win: RECT, mon: RECT, g: &Glass) -> SharedPixelBuffer<Rgba8Pixel> {
    let (w, h) = ((win.right - win.left) as usize, (win.bottom - win.top) as usize);
    let fit = fit();
    let canvas = if fit == Fit::Span { virtual_screen() } else { mon };
    // `blur` is a mip level (a 2^blur px box); two boxes of 0.7 of that have the same variance.
    let bw = if g.blur > 0.0 { (2f32.powf(g.blur) * 0.7).round().max(1.0) as i32 } else { 0 };
    let r = bw / 2;
    let m = 2 * r; // context around the window the blur reads
    let region = RECT {
        left: (win.left - m).max(canvas.left),
        top: (win.top - m).max(canvas.top),
        right: (win.right + m).min(canvas.right),
        bottom: (win.bottom + m).min(canvas.bottom),
    };
    let (rw, rh) = ((region.right - region.left) as usize, (region.bottom - region.top) as usize);
    // BGRA, opaque; the fallback colour where there is no wallpaper (or it doesn't reach).
    let bg = NO_WALLPAPER.map(|v| (v * 255.0) as u8);
    let mut px = vec![0u8; rw * rh * 4];
    let letterbox = [0, 0, 0]; // ponytail: Windows' desktop colour (Fit/Center borders) is black here
    let drawn = wallpaper::current_path().and_then(|p| open(&p, canvas.right - canvas.left, canvas.bottom - canvas.top, fit));
    let fill = if drawn.is_some() { letterbox } else { [bg[2], bg[1], bg[0]] };
    px.chunks_exact_mut(4).for_each(|p| p.copy_from_slice(&[fill[0], fill[1], fill[2], 255]));
    if let Some(d) = drawn {
        // The part of the picture inside the region, in picture coords.
        let (rl, rt) = (region.left - canvas.left, region.top - canvas.top);
        let (x0, y0) = (rl.max(d.ox), rt.max(d.oy));
        let (x1, y1) = ((rl + rw as i32).min(d.ox + d.w), (rt + rh as i32).min(d.oy + d.h));
        if x1 > x0 && y1 > y0 {
            let (cw, ch) = ((x1 - x0) as usize, (y1 - y0) as usize);
            let mut tmp = vec![0u8; cw * ch * 4];
            let rect = WICRect { X: x0 - d.ox, Y: y0 - d.oy, Width: cw as i32, Height: ch as i32 };
            if unsafe { d.src.CopyPixels(&rect, (cw * 4) as u32, &mut tmp) }.is_ok() {
                for (y, line) in tmp.chunks_exact(cw * 4).enumerate() {
                    let at = ((y0 - rt) as usize + y) * rw * 4 + (x0 - rl) as usize * 4;
                    px[at..at + cw * 4].copy_from_slice(line);
                }
            }
        }
    }
    if r > 0 {
        for _ in 0..2 {
            box_blur(&mut px, rw, rh, r as usize);
        }
    }
    let (ox, oy) = ((win.left - region.left) as usize, (win.top - region.top) as usize);
    let mut out = SharedPixelBuffer::<Rgba8Pixel>::new(w as u32, h as u32);
    let dst = out.make_mut_bytes();
    for y in 0..h {
        for x in 0..w {
            let s = ((y + oy) * rw + x + ox) * 4;
            let c = shade([px[s + 2] as f32 / 255.0, px[s + 1] as f32 / 255.0, px[s] as f32 / 255.0], g);
            let d = (y * w + x) * 4;
            dst[d..d + 4].copy_from_slice(&[(c[0] * 255.0 + 0.5) as u8, (c[1] * 255.0 + 0.5) as u8, (c[2] * 255.0 + 0.5) as u8, 255]);
        }
    }
    out
}
