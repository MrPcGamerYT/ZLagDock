//! Icons drawn 1:1. Slint's software renderer scales images nearest-neighbour (it ignores
//! `image-rendering: smooth`), so an icon drawn at any size but its own looks noisy. The dock
//! hands it icons already resampled to the exact physical size they are drawn at.
use slint::{Image, Rgba8Pixel, SharedPixelBuffer};
use std::collections::HashMap;

/// For each output pixel: first input pixel and the weights from there on.
fn weights(n_in: usize, n_out: usize) -> Vec<(usize, Vec<f32>)> {
    let r = n_in as f32 / n_out as f32;
    (0..n_out)
        .map(|o| {
            if r >= 1.0 {
                // Shrinking: average of the input pixels the output pixel covers (partial ones weighed).
                let (a, b) = (o as f32 * r, (o + 1) as f32 * r);
                let start = a.floor() as usize;
                let end = (b.ceil() as usize).min(n_in);
                let w: Vec<f32> = (start..end).map(|i| ((i + 1) as f32).min(b) - (i as f32).max(a)).collect();
                let sum: f32 = w.iter().sum();
                (start, w.into_iter().map(|w| w / sum).collect())
            } else {
                // Growing: linear between the two nearest input pixels.
                let c = ((o as f32 + 0.5) * r - 0.5).clamp(0.0, (n_in - 1) as f32);
                let i = c.floor() as usize;
                let f = c - i as f32;
                if i + 1 < n_in { (i, vec![1.0 - f, f]) } else { (i, vec![1.0]) }
            }
        })
        .collect()
}

/// `src` (straight alpha) resampled to `w`×`h`, filtered in premultiplied alpha so transparent
/// pixels don't bleed their colour into the edges.
pub fn resize(src: &[u8], sw: u32, sh: u32, w: u32, h: u32) -> SharedPixelBuffer<Rgba8Pixel> {
    let (sw, sh, w, h) = (sw as usize, sh as usize, w.max(1) as usize, h.max(1) as usize);
    let pre: Vec<f32> = src
        .chunks_exact(4)
        .flat_map(|p| {
            let a = p[3] as f32 / 255.0;
            [p[0] as f32 * a, p[1] as f32 * a, p[2] as f32 * a, p[3] as f32]
        })
        .collect();
    // Horizontal pass: sh rows of w pixels.
    let mut tmp = vec![0f32; w * sh * 4];
    for (x, (start, ws)) in weights(sw, w).into_iter().enumerate() {
        for y in 0..sh {
            let out = &mut tmp[(y * w + x) * 4..][..4];
            for (k, wt) in ws.iter().enumerate() {
                let p = &pre[(y * sw + start + k) * 4..][..4];
                for c in 0..4 {
                    out[c] += p[c] * wt;
                }
            }
        }
    }
    // Vertical pass, then back to straight alpha.
    let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(w as u32, h as u32);
    let dst = buf.make_mut_bytes();
    for (y, (start, ws)) in weights(sh, h).into_iter().enumerate() {
        for x in 0..w {
            let mut acc = [0f32; 4];
            for (k, wt) in ws.iter().enumerate() {
                let p = &tmp[((start + k) * w + x) * 4..][..4];
                for c in 0..4 {
                    acc[c] += p[c] * wt;
                }
            }
            let a = acc[3];
            let un = if a > 0.0 { 255.0 / a } else { 0.0 };
            let o = &mut dst[(y * w + x) * 4..][..4];
            for c in 0..3 {
                o[c] = (acc[c] * un).round().clamp(0.0, 255.0) as u8;
            }
            o[3] = a.round().clamp(0.0, 255.0) as u8;
        }
    }
    buf
}

/// `img` at exactly `px`×`px` physical pixels (itself if it already is; empty stays empty).
pub fn square(img: &Image, px: u32) -> Image {
    let s = img.size();
    if s.width == 0 || (s.width == px && s.height == px) {
        return img.clone();
    }
    match img.to_rgba8() {
        Some(b) => Image::from_rgba8(resize(b.as_bytes(), s.width, s.height, px, px)),
        None => img.clone(),
    }
}

/// Resampled sizes of a set of icons, for the magnifier (each frame asks for the size each icon
/// is drawn at; a size is resampled once, then reused). Cleared when the dock comes to rest:
/// the images on screen stay alive in the Slint model anyway.
#[derive(Default)]
pub struct Sizes {
    map: HashMap<(u32, u32), (Image, Image)>,
}

impl Sizes {
    /// Icon `id` (source `src`) at `px`.
    pub fn get(&mut self, id: u32, src: &Image, px: u32) -> Image {
        match self.map.get(&(id, px)) {
            Some((s, out)) if s == src => out.clone(),
            _ => {
                let out = square(src, px);
                self.map.insert((id, px), (src.clone(), out.clone()));
                out
            }
        }
    }

    pub fn clear(&mut self) {
        if !self.map.is_empty() {
            self.map = HashMap::new();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resize_averages_and_keeps_edges_clean() {
        // 4x1: opaque red, opaque red, transparent green, transparent green -> 2x1.
        let src = [255, 0, 0, 255, 255, 0, 0, 255, 0, 255, 0, 0, 0, 255, 0, 0];
        let b = resize(&src, 4, 1, 2, 1);
        assert_eq!(b.as_bytes(), [255, 0, 0, 255, 0, 0, 0, 0]);
        // 2x1 -> 3x1 grows linearly; 3x3 grey -> 2x2 stays the same grey.
        let b = resize(&[0, 0, 0, 255, 200, 200, 200, 255], 2, 1, 3, 1);
        assert_eq!(b.as_bytes()[4..8], [100, 100, 100, 255]);
        let b = resize(&[90u8, 90, 90, 255].repeat(9), 3, 3, 2, 2);
        assert!(b.as_bytes().chunks(4).all(|p| p == [90, 90, 90, 255]));
    }
}
