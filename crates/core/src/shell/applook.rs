//! An app's icon as the user styled it (settings `AppLook`): their own image or the app's, in one
//! colour, on a plate, outlined, glowing, with a shadow. Drawn once per icon (the dock's icon
//! worker, Settings' preview), never per frame: plain RGBA maths.
use crate::settings::AppLook;

/// Straight RGBA: (width, height, pixels).
pub type Rgba = (u32, u32, Vec<u8>);

/// `app`'s icon, `px` square, as `look` says (`accent`: `#rrggbb`, what "accent" means). None
/// without an image to start from. Blocks (shell): not on a UI thread.
pub fn icon(app: &str, look: &AppLook, px: i32, accent: &str) -> Option<Rgba> {
    let base = decode(&look.image).or_else(|| {
        unsafe { _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
        // At the size it's drawn: the shell scales it as Explorer does, nothing resamples it here.
        super::apps::icon_rgba_exact(app, (side(look, px.max(1) as f32, accent).round() as i32).max(1)).or_else(|| super::apps::icon_rgba(app, px))
    })?;
    Some(draw(&base, look, px.max(1) as u32, accent))
}

/// `base`, `px` square, with only `look`'s outline, glow and shadow around it (a folder's face
/// under the look for all apps). None when `look` has none of them.
pub fn effects(base: &Rgba, look: &AppLook, px: u32, accent: &str) -> Option<Rgba> {
    let only = AppLook { outline: look.outline.clone(), outline_width: look.outline_width, glow: look.glow.clone(), glow_size: look.glow_size, shadow: look.shadow, ..AppLook::default() };
    only.draws().then(|| draw(base, &only, px.max(1), accent))
}

/// An image in hand as `look` draws it at `px` (Settings' sample apps): `icon` without the loading.
pub fn styled(base: &Rgba, look: &AppLook, px: u32, accent: &str) -> Rgba {
    draw(base, look, px.max(1), accent)
}

/// The same as a PNG data URL (Settings' preview).
pub fn icon_url(app: &str, look: &AppLook, px: i32, accent: &str) -> Option<String> {
    let (w, h, p) = icon(app, look, px, accent)?;
    super::apps::png_url(w, h, &p)
}

/* ---- The apps Settings offers to style: (app key as the bar keys it, name). Slow-ish (the Apps
folder, the window list): call off the UI thread. ---- */

/// Every app Start lists, keyed as on the bar (`apps::dock_key`), A–Z.
pub fn start_apps() -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for (name, k) in super::apps::all_apps() {
        let k = super::apps::dock_key(&k);
        if !out.iter().any(|(a, _)| a.eq_ignore_ascii_case(&k)) {
            out.push((k, name));
        }
    }
    out
}

/// Each key once, named as Start lists it, else by `fallback`, else by its file.
fn named(keys: impl Iterator<Item = (String, Option<String>)>) -> Vec<(String, String)> {
    let listed = start_apps();
    let file = |k: &str| {
        let f = k.rsplit(['\\', '/']).next().unwrap_or(k);
        f.rsplit_once('.').filter(|(_, e)| e.len() <= 4).map_or(f, |(s, _)| s).to_string()
    };
    let mut out: Vec<(String, String)> = Vec::new();
    for (k, fallback) in keys {
        if out.iter().any(|(a, _)| a.eq_ignore_ascii_case(&k)) {
            continue;
        }
        let name = listed.iter().find(|(key, _)| key.eq_ignore_ascii_case(&k)).map(|(_, n)| n.clone()).or(fallback).unwrap_or_else(|| file(&k));
        out.push((k, name));
    }
    out
}

/// The bar's apps: pinned, then the rest of its saved order.
pub fn bar_apps() -> Vec<(String, String)> {
    let st = crate::settings::load_state();
    let pins = st.pins.iter().map(|p| (p.app.clone(), Some(p.name.clone())));
    named(pins.chain(st.layout.iter().chain(st.layouts.values().flatten()).map(|k| (k.clone(), None))))
}

/// The apps with a window open now, front-most first.
pub fn running_apps() -> Vec<(String, String)> {
    named(super::apps::list_windows_with(super::apps::app_key).windows.into_iter().map(|w| (w.app, None)))
}

/// A program or shortcut the user picks in Windows' Open dialog (over `owner`, the Settings
/// window), as pinning it would key it (`apps::pin_target`: a profile's shortcut is that profile).
/// None when cancelled. `filter`: the file type's name in the user's language. Blocks.
pub fn pick_program(owner: isize, title: &str, filter: &str) -> Option<(String, String)> {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree};
    use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
    use windows::Win32::UI::Shell::{FOS_FILEMUSTEXIST, FOS_NODEREFERENCELINKS, FileOpenDialog, IFileOpenDialog, SIGDN_FILESYSPATH};
    use windows::core::{HSTRING, PCWSTR};
    let path = unsafe {
        _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let (name, spec) = (HSTRING::from(filter), HSTRING::from("*.exe;*.lnk"));
        d.SetFileTypes(&[COMDLG_FILTERSPEC { pszName: PCWSTR(name.as_ptr()), pszSpec: PCWSTR(spec.as_ptr()) }]).ok()?;
        d.SetTitle(&HSTRING::from(title)).ok()?;
        // The shortcut itself, not what it points to: a profile's carries that profile.
        d.SetOptions(d.GetOptions().ok()? | FOS_NODEREFERENCELINKS | FOS_FILEMUSTEXIST).ok()?;
        d.Show(Some(HWND(owner as _))).ok()?; // an error when cancelled
        let p = d.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as _));
        s?
    };
    let (key, name) = super::apps::pin_target(&path)?;
    // Named as Start lists it, when it does (a shortcut's own name otherwise).
    Some(named(std::iter::once((key, Some(name)))).remove(0))
}

/// A folder picked in Windows' folder dialog over window `owner`: its path. None if cancelled.
pub fn pick_folder(owner: isize, title: &str) -> Option<String> {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree};
    use windows::Win32::UI::Shell::{FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, FileOpenDialog, IFileOpenDialog, SIGDN_FILESYSPATH};
    use windows::core::HSTRING;
    unsafe {
        _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        d.SetTitle(&HSTRING::from(title)).ok()?;
        d.SetOptions(d.GetOptions().ok()? | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM).ok()?;
        d.Show(Some(HWND(owner as _))).ok()?; // an error when cancelled
        let p = d.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as _));
        s
    }
}

/// A folder's icon made from an emoji (Settings' Folders, `emojiIcon`): drawn in Windows' colour
/// emoji font into a transparent [`super::picture::SIZE`] px square, as a PNG data URL (the dock's
/// renderer has no colour emoji: it draws the picture). None if nothing could be drawn. Blocks
/// (COM): off the UI thread.
pub fn emoji_url(emoji: &str) -> Option<String> {
    let n = super::picture::SIZE;
    super::apps::png_url(n, n, &emoji_rgba(emoji, n)?)
}

/// `emoji` drawn `n` px square, straight RGBA: its ink fitted and centred, whatever the font's
/// metrics (Segoe UI Emoji sits low in its em box: centred as text, it came out low and cut at the
/// bottom). None: nothing drawn (not an emoji this PC has).
pub fn emoji_rgba(emoji: &str, n: u32) -> Option<Vec<u8>> {
    if n == 0 {
        return None;
    }
    // Drawn on twice the room, so none of it is cut, then trimmed to its ink. 100 px in a 128 px
    // square, as Settings' canvas.
    let m = n * 2;
    Some(fit_ink(&text_rgba(emoji, "Segoe UI Emoji", m, n as f32 * 100.0 / 128.0)?, m, n, 0.92))
}

/// A glyph of one of Windows' icon fonts (a setting's, winsettings.rs) drawn `n` px square in
/// `rgb`, straight RGBA: centred as the font has it, `fill` of the box tall (a symbol beside a
/// name: lighter than an app's icon, which fills it). None: nothing drawn.
pub fn glyph_rgba(glyph: &str, font: &str, n: u32, fill: f32, rgb: (u8, u8, u8)) -> Option<Vec<u8>> {
    let mut px = text_rgba(glyph, font, n, n as f32 * fill)?;
    for p in px.chunks_exact_mut(4) {
        (p[0], p[1], p[2]) = rgb;
    }
    Some(px)
}

/// `text` in `font` at `size` px, centred on an `m` px square: straight RGBA, white where the
/// font has no colours of its own. None: nothing drawn. Blocks (COM): off the UI thread for
/// more than a glyph or two.
fn text_rgba(text: &str, font: &str, m: u32, size: f32) -> Option<Vec<u8>> {
    use windows::Win32::Graphics::Direct2D::Common::{D2D_RECT_F, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT};
    use windows::Win32::Graphics::Direct2D::{
        D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT, D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_DEFAULT, D2D1CreateFactory, ID2D1Brush,
        ID2D1Factory,
    };
    use windows::Win32::Graphics::DirectWrite::{
        DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_MEASURING_MODE_NATURAL, DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
        DWRITE_TEXT_ALIGNMENT_CENTER, DWriteCreateFactory, IDWriteFactory, IDWriteFontCollection,
    };
    use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
    use windows::Win32::Graphics::Imaging::{CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory, WICBitmapCacheOnLoad};
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx};
    use windows::core::{HSTRING, Interface, w};
    let text: Vec<u16> = text.trim().encode_utf16().collect();
    if text.is_empty() || m == 0 {
        return None;
    }
    let s = m as f32;
    let mut px = vec![0u8; (m * m * 4) as usize];
    unsafe {
        _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let bmp = wic.CreateBitmap(m, m, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad).ok()?;
        let d2d: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None).ok()?;
        let props = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
            ..Default::default()
        };
        let rt = d2d.CreateWicBitmapRenderTarget(&bmp, &props).ok()?;
        let dw: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).ok()?;
        let format = dw
            .CreateTextFormat(&HSTRING::from(font), None::<&IDWriteFontCollection>, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size, w!(""))
            .ok()?;
        format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER).ok()?;
        format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER).ok()?;
        let ink: ID2D1Brush = rt.CreateSolidColorBrush(&D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 1.0 }, None).ok()?.cast().ok()?;
        let rect = D2D_RECT_F { left: 0.0, top: 0.0, right: s, bottom: s };
        rt.BeginDraw();
        let clear = D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 };
        rt.Clear(Some(&clear as *const _));
        rt.DrawText(&text, &format, &rect, &ink, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT, DWRITE_MEASURING_MODE_NATURAL);
        rt.EndDraw(None, None).ok()?;
        drop(rt);
        bmp.CopyPixels(std::ptr::null(), m * 4, &mut px).ok()?;
    }
    if px.chunks_exact(4).all(|p| p[3] == 0) {
        return None;
    }
    // Premultiplied BGRA to straight RGBA.
    for p in px.chunks_exact_mut(4) {
        let a = p[3] as u32;
        let un = |c: u8| if a == 0 { 0 } else { ((c as u32 * 255 + a / 2) / a).min(255) as u8 };
        let (b, g, r) = (un(p[0]), un(p[1]), un(p[2]));
        p[0] = r;
        p[1] = g;
        p[2] = b;
    }
    Some(px)
}

/// `px` (`m` px square, straight RGBA) trimmed to its ink, fitted to `fill` of an `n` px square
/// (its aspect kept) and centred there.
fn fit_ink(px: &[u8], m: u32, n: u32, fill: f32) -> Vec<u8> {
    let (mut x0, mut y0, mut x1, mut y1) = (m, m, 0, 0);
    for y in 0..m {
        for x in 0..m {
            if px[((y * m + x) * 4 + 3) as usize] > 0 {
                (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
            }
        }
    }
    let mut out = vec![0u8; (n * n * 4) as usize];
    if x1 < x0 {
        return out;
    }
    let (bw, bh) = (x1 - x0 + 1, y1 - y0 + 1);
    let crop: Vec<u8> = (y0..=y1).flat_map(|y| px[((y * m + x0) * 4) as usize..((y * m + x1 + 1) * 4) as usize].to_vec()).collect();
    let k = n as f32 * fill / bw.max(bh) as f32;
    let (w, h) = (((bw as f32 * k).round() as u32).clamp(1, n), ((bh as f32 * k).round() as u32).clamp(1, n));
    let small = resize(&crop, bw, bh, w, h);
    let (ox, oy) = ((n - w) / 2, (n - h) / 2);
    for y in 0..h {
        for x in 0..w {
            let p = small[(y * w + x) as usize];
            let a = p[3].clamp(0.0, 1.0);
            let ch = |v: f32| if a > 0.0 { (v / a * 255.0).round().clamp(0.0, 255.0) as u8 } else { 0 };
            let o = (((y + oy) * n + x + ox) * 4) as usize;
            out[o..o + 4].copy_from_slice(&[ch(p[0]), ch(p[1]), ch(p[2]), (a * 255.0).round() as u8]);
        }
    }
    out
}

/// The first character of `text` as the eye sees it (one emoji with its modifiers, joiners,
/// variation selector, keycap or flag pair), for an emoji typed or pasted. None: nothing typed.
pub fn first_emoji(text: &str) -> Option<String> {
    let mut it = text.trim().chars().peekable();
    let first = it.next()?;
    let mut out = String::from(first);
    let regional = |c: char| ('\u{1F1E6}'..='\u{1F1FF}').contains(&c);
    if regional(first) {
        if let Some(&c) = it.peek().filter(|&&c| regional(c)) {
            out.push(c);
        }
        return Some(out);
    }
    while let Some(&c) = it.peek() {
        let joins = c == '\u{200D}';
        let modifies = matches!(c, '\u{FE0E}' | '\u{FE0F}' | '\u{20E3}') || ('\u{1F3FB}'..='\u{1F3FF}').contains(&c) || ('\u{E0020}'..='\u{E007F}').contains(&c);
        if !joins && !modifies {
            break;
        }
        out.push(c);
        it.next();
        // A joiner glues the next character on.
        if joins && let Some(next) = it.next() {
            out.push(next);
        }
    }
    Some(out)
}

/// A `data:image/png;base64,…` URL's pixels.
fn decode(url: &str) -> Option<Rgba> {
    use base64::{Engine, engine::general_purpose::STANDARD};
    let bytes = STANDARD.decode(url.split_once(";base64,")?.1).ok()?;
    let mut dec = png::Decoder::new(std::io::Cursor::new(bytes));
    dec.set_transformations(png::Transformations::normalize_to_color8());
    let mut r = dec.read_info().ok()?;
    let mut buf = vec![0; r.output_buffer_size()?];
    let f = r.next_frame(&mut buf).ok()?;
    let px = &buf[..f.buffer_size()];
    let rgba: Vec<u8> = match f.color_type {
        png::ColorType::Rgba => px.to_vec(),
        png::ColorType::Rgb => px.chunks(3).flat_map(|c| [c[0], c[1], c[2], 255]).collect(),
        png::ColorType::GrayscaleAlpha => px.chunks(2).flat_map(|c| [c[0], c[0], c[0], c[1]]).collect(),
        png::ColorType::Grayscale => px.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        _ => return None,
    };
    Some((f.width, f.height, rgba))
}

/// `#rrggbb` / `#rrggbbaa` / "accent" as straight 0–1 RGBA; None for "" (off).
fn color(c: &str, accent: &str) -> Option<[f32; 4]> {
    let s = if c == "accent" { accent } else { c }.strip_prefix('#')?;
    let v = u32::from_str_radix(s, 16).ok()?;
    let b = |sh: u32| ((v >> sh) & 255) as f32 / 255.0;
    match s.len() {
        6 => Some([b(16), b(8), b(0), 1.0]),
        8 => Some([b(24), b(16), b(8), b(0)]),
        _ => None,
    }
}

/// Straight 0–1 RGB to hue (0–6), saturation, value.
fn hsv([r, g, b]: [f32; 3]) -> (f32, f32, f32) {
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let d = max - min;
    let h = if d <= 0.0 {
        0.0
    } else if max == r {
        ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    (h, if max > 0.0 { d / max } else { 0.0 }, max)
}

fn rgb(h: f32, s: f32, v: f32) -> [f32; 3] {
    let c = v * s;
    let x = c * (1.0 - (h.rem_euclid(2.0) - 1.0).abs());
    let [r, g, b] = match h as u32 {
        0 => [c, x, 0.0],
        1 => [x, c, 0.0],
        2 => [0.0, c, x],
        3 => [0.0, x, c],
        4 => [x, 0.0, c],
        _ => [c, 0.0, x],
    };
    let m = v - c;
    [r + m, g + m, b + m]
}

/// Premultiplied 0–1 RGBA, row by row.
type Canvas = Vec<[f32; 4]>;

fn over(dst: &mut Canvas, src: &Canvas) {
    for (d, s) in dst.iter_mut().zip(src) {
        let k = 1.0 - s[3];
        for i in 0..4 {
            d[i] = s[i] + d[i] * k;
        }
    }
}

/// A mask in one colour.
fn paint(mask: &[f32], c: [f32; 4]) -> Canvas {
    mask.iter().map(|&a| {
        let a = a.clamp(0.0, 1.0) * c[3];
        [c[0] * a, c[1] * a, c[2] * a, a]
    }).collect()
}

/// `src` (straight RGBA, sw x sh) scaled to dw x dh, premultiplied: averaged over the source pixels
/// each one covers when shrinking, bilinear when growing.
fn resize(src: &[u8], sw: u32, sh: u32, dw: u32, dh: u32) -> Canvas {
    let px = |x: u32, y: u32| {
        let p = &src[((y * sw + x) * 4) as usize..][..4];
        let a = p[3] as f32 / 255.0;
        [p[0] as f32 / 255.0 * a, p[1] as f32 / 255.0 * a, p[2] as f32 / 255.0 * a, a]
    };
    let (fx, fy) = (sw as f32 / dw as f32, sh as f32 / dh as f32);
    let mut out = vec![[0.0; 4]; (dw * dh) as usize];
    for y in 0..dh {
        for x in 0..dw {
            let o = &mut out[(y * dw + x) as usize];
            if fx >= 1.0 && fy >= 1.0 {
                // Each source pixel by how much of it the output pixel covers (a whole box filter
                // would weigh the edge pixels in full and blur).
                let (ax, bx) = (x as f32 * fx, ((x + 1) as f32 * fx).min(sw as f32));
                let (ay, by) = (y as f32 * fy, ((y + 1) as f32 * fy).min(sh as f32));
                let n = ((bx - ax) * (by - ay)).max(1e-6);
                for sy in ay as u32..(by.ceil() as u32).min(sh) {
                    let wy = (by.min(sy as f32 + 1.0) - ay.max(sy as f32)).max(0.0);
                    for sx in ax as u32..(bx.ceil() as u32).min(sw) {
                        let wx = (bx.min(sx as f32 + 1.0) - ax.max(sx as f32)).max(0.0);
                        let p = px(sx, sy);
                        for i in 0..4 {
                            o[i] += p[i] * wx * wy / n;
                        }
                    }
                }
            } else {
                let cx = ((x as f32 + 0.5) * fx - 0.5).clamp(0.0, (sw - 1) as f32);
                let cy = ((y as f32 + 0.5) * fy - 0.5).clamp(0.0, (sh - 1) as f32);
                let (x0, y0) = (cx as u32, cy as u32);
                let (x1, y1) = ((x0 + 1).min(sw - 1), (y0 + 1).min(sh - 1));
                let (tx, ty) = (cx - x0 as f32, cy - y0 as f32);
                let (a, b, c, d) = (px(x0, y0), px(x1, y0), px(x0, y1), px(x1, y1));
                for i in 0..4 {
                    o[i] = (a[i] * (1.0 - tx) + b[i] * tx) * (1.0 - ty) + (c[i] * (1.0 - tx) + d[i] * tx) * ty;
                }
            }
        }
    }
    out
}

/// The mask grown by `r` px (antialiased).
fn dilate(a: &[f32], w: usize, h: usize, r: f32) -> Vec<f32> {
    let k = r.ceil() as isize;
    let disc: Vec<(isize, isize, f32)> = (-k..=k)
        .flat_map(|dy| (-k..=k).map(move |dx| (dx, dy)))
        .filter_map(|(dx, dy)| {
            let cover = (r + 0.5 - ((dx * dx + dy * dy) as f32).sqrt()).clamp(0.0, 1.0);
            (cover > 0.0).then_some((dx, dy, cover))
        })
        .collect();
    let mut out = vec![0.0f32; w * h];
    for y in 0..h as isize {
        for x in 0..w as isize {
            let mut m = 0.0f32;
            for &(dx, dy, c) in &disc {
                let (sx, sy) = (x + dx, y + dy);
                if sx >= 0 && sy >= 0 && sx < w as isize && sy < h as isize {
                    m = m.max(a[sy as usize * w + sx as usize] * c);
                }
            }
            out[y as usize * w + x as usize] = m;
        }
    }
    out
}

/// About a gaussian of radius `r`: three box blurs each way.
fn blur(a: &[f32], w: usize, h: usize, r: f32) -> Vec<f32> {
    let k = (r / 2.0).round().max(1.0) as isize;
    let mut v = a.to_vec();
    let pass = |v: &mut Vec<f32>, len: usize, lines: usize, at: &dyn Fn(usize, usize) -> usize| {
        let mut line = vec![0.0f32; len];
        for l in 0..lines {
            for (i, s) in line.iter_mut().enumerate() {
                *s = v[at(l, i)];
            }
            for i in 0..len as isize {
                let (lo, hi) = ((i - k).max(0), (i + k).min(len as isize - 1));
                let sum: f32 = (lo..=hi).map(|j| line[j as usize]).sum();
                v[at(l, i as usize)] = sum / (2 * k + 1) as f32;
            }
        }
    };
    for _ in 0..3 {
        pass(&mut v, w, h, &|y, x| y * w + x);
        pass(&mut v, h, w, &|x, y| y * w + x);
    }
    v
}

/// Coverage of a rounded square of side `s` and corner `r`, centred in a `px` canvas.
fn rounded(px: usize, s: f32, r: f32) -> Vec<f32> {
    let c = px as f32 / 2.0;
    let half = s / 2.0 - r;
    (0..px * px)
        .map(|i| {
            let (x, y) = ((i % px) as f32 + 0.5 - c, (i / px) as f32 + 0.5 - c);
            let (qx, qy) = (x.abs() - half, y.abs() - half);
            let d = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt() + qx.max(qy).min(0.0) - r;
            (0.5 - d).clamp(0.0, 1.0)
        })
        .collect()
}

/// A styled icon's image to its icon's size: room around it for the widest outline and glow (8 +
/// 16 px of 64 each side). What shows it draws it this much bigger, centred where the icon goes,
/// so the effects go around the icon instead of shrinking it.
pub const ROOM: f32 = 1.75;

/// The plate's (or the icon's) side in a `px` tile: the user's size.
fn shape(look: &AppLook, px: f32) -> f32 {
    let scale = if look.scale <= 0.0 { 1.0 } else { look.scale.clamp(0.5, 1.0) };
    (px * scale).max(4.0)
}

/// The icon's side in a `px` tile: on a plate, inside it.
fn side(look: &AppLook, px: f32, accent: &str) -> f32 {
    let shape = shape(look, px);
    if color(&look.plate, accent).is_some() { shape * 0.68 } else { shape }
}

/// The styled icon, `px` square; with an outline, a glow or a shadow, centred in a `px * ROOM` image.
fn draw(base: &Rgba, look: &AppLook, px: u32, accent: &str) -> Rgba {
    let s = px as f32 / 64.0; // effect sizes are px of a 64 px icon
    let outline = color(&look.outline, accent).map(|c| (c, look.outline_width.clamp(0.5, 8.0) * s));
    let glow = color(&look.glow, accent).map(|c| (c, look.glow_size.clamp(1.0, 16.0) * s));
    let shadow = look.shadow.then_some(3.0 * s);
    // The room is even, so the icon sits on whole pixels: drawn 1:1, as sharp as the app's own.
    let room = if outline.is_some() || glow.is_some() || shadow.is_some() { 2 * (px as f32 * (ROOM - 1.0) / 2.0).round() as usize } else { 0 };
    let n = px as usize + room;
    let shape = shape(look, px as f32);
    let plate = color(&look.plate, accent);

    let mut fg: Canvas = vec![[0.0; 4]; n * n];
    if let Some(c) = plate {
        fg = paint(&rounded(n, shape, shape * 0.22), c);
    }
    // The icon, fitted (keeping its proportions) and centred.
    let (bw, bh, ref bp) = *base;
    let side = side(look, px as f32, accent);
    let k = side / bw.max(bh) as f32;
    let (iw, ih) = (((bw as f32 * k).round() as u32).max(1), ((bh as f32 * k).round() as u32).max(1));
    let mut ic = resize(bp, bw, bh, iw, ih);
    if let Some(t) = color(&look.tint, accent) {
        let k = look.tint_strength.clamp(0.1, 1.0); // the rest: its own colours
        let (th, ts, tv) = hsv([t[0], t[1], t[2]]);
        for p in &mut ic {
            if p[3] > 0.0 {
                let new = if look.tint_colors_only {
                    // Its hue becomes the colour's, as much as the pixel has colour: white, black
                    // and greys (no saturation) stay; a full colour takes the colour's saturation
                    // and brightness too.
                    let (_, s, v) = hsv([p[0] / p[3], p[1] / p[3], p[2] / p[3]]);
                    rgb(th, ts * s, v * (1.0 - s + s * tv))
                } else {
                    let l = (0.2126 * p[0] + 0.7152 * p[1] + 0.0722 * p[2]) / p[3];
                    let f = 0.65 + 0.35 * l; // even, a little of its shading left
                    [t[0] * f, t[1] * f, t[2] * f]
                };
                for c in 0..3 {
                    p[c] += (new[c] * p[3] - p[c]) * k;
                }
            }
        }
    }
    let mut placed: Canvas = vec![[0.0; 4]; n * n];
    let (ox, oy) = ((n as i64 - iw as i64) / 2, (n as i64 - ih as i64) / 2);
    for y in 0..ih as i64 {
        for x in 0..iw as i64 {
            let (tx, ty) = (x + ox, y + oy);
            if tx >= 0 && ty >= 0 && tx < n as i64 && ty < n as i64 {
                placed[(ty * n as i64 + tx) as usize] = ic[(y * iw as i64 + x) as usize];
            }
        }
    }
    over(&mut fg, &placed);

    let mask: Vec<f32> = fg.iter().map(|p| p[3]).collect();
    let mut out: Canvas = vec![[0.0; 4]; n * n];
    if let Some(r) = shadow {
        let b = blur(&mask, n, n, r);
        let dy = (2.0 * s).round() as usize;
        let moved: Vec<f32> = (0..n * n).map(|i| if i / n >= dy { b[i - dy * n] } else { 0.0 }).collect();
        over(&mut out, &paint(&moved, [0.0, 0.0, 0.0, 0.45]));
    }
    if let Some((c, r)) = glow {
        // As CSS's `drop-shadow(0 0 r)`: the icon's shape blurred, half strength at its edge, so the
        // edge stays sharp against a glow of its own colour.
        over(&mut out, &paint(&blur(&mask, n, n, r), c));
    }
    if let Some((c, w)) = outline {
        over(&mut out, &paint(&dilate(&mask, n, n, w), c));
    }
    over(&mut out, &fg);

    let px8 = out
        .iter()
        .flat_map(|p| {
            let a = p[3].clamp(0.0, 1.0);
            let ch = |v: f32| if a > 0.0 { (v / a * 255.0).round().clamp(0.0, 255.0) as u8 } else { 0 };
            [ch(p[0]), ch(p[1]), ch(p[2]), (a * 255.0).round() as u8]
        })
        .collect();
    (n as u32, n as u32, px8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_emoji_keeps_its_parts() {
        assert_eq!(first_emoji("  🎮 games").as_deref(), Some("🎮"));
        assert_eq!(first_emoji("👍🏽x").as_deref(), Some("👍🏽"));
        assert_eq!(first_emoji("👩‍💻!").as_deref(), Some("👩‍💻"));
        assert_eq!(first_emoji("❤️❤️").as_deref(), Some("❤️"));
        assert_eq!(first_emoji("🇪🇸🇫🇷").as_deref(), Some("🇪🇸"));
        assert_eq!(first_emoji("1️⃣2").as_deref(), Some("1️⃣"));
        assert_eq!(first_emoji("ab").as_deref(), Some("a"));
        assert_eq!(first_emoji("   "), None);
    }

    /// A 4 x 4 opaque white square.
    fn white() -> Rgba {
        (4, 4, vec![255; 64])
    }
    fn alpha(r: &Rgba, x: u32, y: u32) -> u8 {
        r.2[((y * r.0 + x) * 4 + 3) as usize]
    }

    #[test]
    fn plain_fills_the_tile() {
        let r = draw(&white(), &AppLook::default(), 32, "#0078d4");
        assert_eq!((r.0, r.1), (32, 32)); // nothing around it: no room either
        assert_eq!(alpha(&r, 0, 0), 255);
        assert_eq!(&r.2[..4], &[255, 255, 255, 255]);
    }

    #[test]
    fn effects_go_around_the_icon() {
        let look = AppLook { outline: "#ff0000".into(), outline_width: 4.0, tint: "accent".into(), ..AppLook::default() };
        let r = draw(&white(), &look, 64, "#00ff00");
        // The icon keeps its 64 px (24..88 of 112); the outline sits outside it.
        assert_eq!(alpha(&r, 0, 0), 0);
        let at = |x: u32, y: u32| &r.2[((y * 112 + x) * 4) as usize..][..4];
        assert_eq!(at(22, 56), &[255, 0, 0, 255]);
        assert_eq!(at(24, 56), &[0, 255, 0, 255]);
        assert_eq!(at(56, 56), &[0, 255, 0, 255]); // white, tinted with the accent
        // Half strength: half its own white, half the accent.
        let r = draw(&white(), &AppLook { tint_strength: 0.5, ..look }, 64, "#00ff00");
        assert_eq!(&r.2[((56 * 112 + 56) * 4) as usize..][..4], &[128, 255, 128, 255]);
    }

    #[test]
    fn colours_only_keeps_white() {
        // Left half white, right half yellow.
        let px: Vec<u8> = (0..16).flat_map(|i| if i % 4 < 2 { [255, 255, 255, 255] } else { [255, 220, 0, 255] }).collect();
        let look = AppLook { tint: "#00ff00".into(), tint_colors_only: true, ..AppLook::default() };
        let r = draw(&(4, 4, px), &look, 64, "#000");
        let at = |x: u32, y: u32| r.2[((y * 64 + x) * 4) as usize..][..4].to_vec();
        assert_eq!(at(8, 32), [255, 255, 255, 255]); // white stays
        assert_eq!(at(56, 32), [0, 255, 0, 255]); // yellow takes the colour
        assert_eq!(rgb(hsv([0.2, 0.4, 0.6]).0, hsv([0.2, 0.4, 0.6]).1, hsv([0.2, 0.4, 0.6]).2).map(|c| (c * 100.0).round()), [20.0, 40.0, 60.0]);
    }

    #[test]
    fn ink_fitted_and_centred() {
        // A 4 x 2 white block in the bottom right corner of a 16 px square...
        let mut px = vec![0u8; 16 * 16 * 4];
        for y in 13..15 {
            for x in 11..15 {
                px[(y * 16 + x) * 4..][..4].copy_from_slice(&[255; 4]);
            }
        }
        // ...fills half of an 8 px one across, in its middle.
        let out = fit_ink(&px, 16, 8, 1.0);
        let a = |x: usize, y: usize| out[(y * 8 + x) * 4 + 3];
        assert_eq!((a(0, 2), a(7, 2), a(0, 5), a(7, 5)), (255, 255, 255, 255));
        assert_eq!((a(0, 1), a(0, 6)), (0, 0));
    }

    #[test]
    fn colours() {
        assert_eq!(color("", "#fff"), None);
        assert_eq!(color("#ff000080", "#fff").map(|c| c[3]), Some(128.0 / 255.0));
        assert_eq!(color("accent", "#0000ff"), Some([0.0, 0.0, 1.0, 1.0]));
    }
}
