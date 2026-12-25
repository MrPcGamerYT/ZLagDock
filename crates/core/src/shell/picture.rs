//! A picture the user picks for an icon (the Start button's own, an app's, a folder's: Settings'
//! `imageToIcon`): any image Windows can read (WIC: PNG, JPEG, GIF, BMP, ICO, TIFF, and WebP or
//! HEIC with their extensions) or an SVG (Direct2D draws it), fitted into a transparent square of
//! [`SIZE`] px, its shape kept, as a PNG data URL small enough for settings.json. Blocks (it reads
//! a file, COM): call it off the UI thread.
use std::path::Path;
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppBGRA, GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory, WICBitmapCacheOnLoad, WICBitmapDitherTypeNone,
    WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnDemand, WICRect,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx};
use windows::core::{HSTRING, Interface};

/// The icon's side, px.
pub const SIZE: u32 = 128;

/// The files the picker offers.
pub const FILTER: &str = "*.png;*.jpg;*.jpeg;*.gif;*.bmp;*.ico;*.tif;*.tiff;*.webp;*.heic;*.svg";

/// A file bigger than this isn't an icon: not read.
const MAX_BYTES: u64 = 64 << 20;

/// The picture at `path` as an icon's data URL. None: not a picture this PC can read.
pub fn icon_url(path: &Path) -> Option<String> {
    if std::fs::metadata(path).ok()?.len() > MAX_BYTES {
        return None;
    }
    unsafe { _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let svg = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("svg"));
    let px = if svg { draw_svg(&std::fs::read(path).ok()?)? } else { raster(path)? };
    super::apps::png_url(SIZE, SIZE, &px)
}

/// Where a `w` x `h` picture goes in the square: its size there and its corner, centred.
fn fit(w: u32, h: u32) -> (u32, u32, u32, u32) {
    let k = (SIZE as f64 / w as f64).min(SIZE as f64 / h as f64);
    let (fw, fh) = (((w as f64 * k).round() as u32).clamp(1, SIZE), ((h as f64 * k).round() as u32).clamp(1, SIZE));
    (fw, fh, (SIZE - fw) / 2, (SIZE - fh) / 2)
}

/// A bitmap file, decoded and scaled into the square (straight RGBA).
fn raster(path: &Path) -> Option<Vec<u8>> {
    unsafe {
        let f: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let dec = f.CreateDecoderFromFilename(&HSTRING::from(path.as_os_str()), None, windows::Win32::Foundation::GENERIC_READ, WICDecodeMetadataCacheOnDemand).ok()?;
        let frame = dec.GetFrame(0).ok()?;
        let (mut w, mut h) = (0, 0);
        frame.GetSize(&mut w, &mut h).ok()?;
        if w == 0 || h == 0 {
            return None;
        }
        let conv = f.CreateFormatConverter().ok()?;
        conv.Initialize(&frame, &GUID_WICPixelFormat32bppBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom).ok()?;
        let (fw, fh, x, y) = fit(w, h);
        let scaled = f.CreateBitmapScaler().ok()?;
        scaled.Initialize(&conv, fw, fh, WICBitmapInterpolationModeFant).ok()?;
        let mut part = vec![0u8; (fw * fh * 4) as usize];
        scaled.CopyPixels(&WICRect { X: 0, Y: 0, Width: fw as i32, Height: fh as i32 }, fw * 4, &mut part).ok()?;
        let mut px = vec![0u8; (SIZE * SIZE * 4) as usize];
        for row in 0..fh {
            let from = (row * fw * 4) as usize;
            let to = (((y + row) * SIZE + x) * 4) as usize;
            px[to..to + (fw * 4) as usize].copy_from_slice(&part[from..from + (fw * 4) as usize]);
        }
        // BGRA to RGBA.
        px.chunks_exact_mut(4).for_each(|p| p.swap(0, 2));
        Some(px)
    }
}

/// An SVG drawn into the square by Direct2D (Windows 10 1703 and later; its viewBox scaled to
/// fit, as a browser's <img>), straight RGBA.
fn draw_svg(xml: &[u8]) -> Option<Vec<u8>> {
    use windows::Win32::Graphics::Direct2D::Common::{D2D_SIZE_F, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT};
    use windows::Win32::Graphics::Direct2D::{D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_DEFAULT, D2D1CreateFactory, ID2D1DeviceContext5, ID2D1Factory};
    use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
    use windows::Win32::UI::Shell::SHCreateMemStream;
    unsafe {
        let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let bmp = wic.CreateBitmap(SIZE, SIZE, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad).ok()?;
        let d2d: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None).ok()?;
        let props = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
            ..Default::default()
        };
        let rt = d2d.CreateWicBitmapRenderTarget(&bmp, &props).ok()?;
        let dc: ID2D1DeviceContext5 = rt.cast().ok()?;
        let stream = SHCreateMemStream(Some(xml))?;
        let doc = dc.CreateSvgDocument(&stream, D2D_SIZE_F { width: SIZE as f32, height: SIZE as f32 }).ok()?;
        dc.BeginDraw();
        let clear = D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 };
        dc.Clear(Some(&clear as *const _));
        dc.DrawSvgDocument(&doc);
        dc.EndDraw(None, None).ok()?;
        drop(dc);
        drop(rt);
        let mut px = vec![0u8; (SIZE * SIZE * 4) as usize];
        bmp.CopyPixels(std::ptr::null(), SIZE * 4, &mut px).ok()?;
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fits_the_square() {
        assert_eq!(fit(256, 128), (128, 64, 0, 32));
        assert_eq!(fit(16, 32), (64, 128, 32, 0));
        assert_eq!(fit(1000, 1), (128, 1, 0, 63));
    }
}
