//! Fidelity: a screen drawn by vanGogh's renderer (`vangogh-render`, Skia) against Chrome's screenshot.
//! A pixel matches when the colour difference ΔE*ab (CIE76, sRGB → Lab D65) is below 3.

use std::path::Path;
use vangogh_doc::Doc;
use vangogh_render::skia_safe;
use vangogh_schema::NodeId;

#[derive(Debug, Clone, Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiffResult {
    pub width: u32,
    pub height: u32,
    pub pixels: u64,
    pub matching: u64,
    /// Share of pixels within ΔE < threshold, 0–100.
    pub percent: f64,
    pub mean_delta_e: f64,
    /// Share of pixels that match, or differ only by anti-aliasing: each image's colour is found
    /// within 1 px in the other (pixelmatch's rule for edge pixels), 0–100.
    pub percent_aa_tolerant: f64,
    /// Share of matching pixels outside text layers' boxes (shapes, images, backgrounds), 0–100.
    pub percent_outside_text: f64,
    /// Share of all differing pixels that lie inside text layers' boxes, 0–100.
    pub mismatch_in_text: f64,
}

pub struct Rgba {
    pub w: u32,
    pub h: u32,
    pub px: Vec<u8>,
}

pub fn to_rgba(img: &skia_safe::Image) -> Option<Rgba> {
    let (w, h) = (img.width(), img.height());
    let info = skia_safe::ImageInfo::new((w, h), skia_safe::ColorType::RGBA8888, skia_safe::AlphaType::Unpremul, None);
    let mut px = vec![0u8; (w * h * 4) as usize];
    img.read_pixels(&info, &mut px, (w * 4) as usize, (0, 0), skia_safe::image::CachingHint::Allow).then_some(Rgba {
        w: w as u32,
        h: h as u32,
        px,
    })
}

pub fn decode_png(path: &Path) -> anyhow::Result<Rgba> {
    let bytes = std::fs::read(path)?;
    let img = crate::assets::decode(&bytes).ok_or_else(|| anyhow::anyhow!("{} is not an image", path.display()))?;
    to_rgba(&img).ok_or_else(|| anyhow::anyhow!("can't read pixels of {}", path.display()))
}

/// Render `screen` (and what's in it) at 1×, images from `blobs`.
pub fn render_screen(doc: &Doc, blobs: &Path, screen: NodeId, save: Option<&Path>) -> anyhow::Result<Rgba> {
    let images = vangogh_render::BlobDir::new(blobs);
    let png = vangogh_render::render_with(doc, &images, &[screen], 1.0, vangogh_render::ImageFormat::Png)?;
    if let Some(p) = save {
        std::fs::write(p, &png)?;
    }
    let img = crate::assets::decode(&png).ok_or_else(|| anyhow::anyhow!("render produced no image"))?;
    to_rgba(&img).ok_or_else(|| anyhow::anyhow!("can't read rendered pixels"))
}

struct Lab {
    lut: [f64; 256],
}

impl Lab {
    fn new() -> Lab {
        let mut lut = [0.0; 256];
        for (i, v) in lut.iter_mut().enumerate() {
            let c = i as f64 / 255.0;
            *v = if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) };
        }
        Lab { lut }
    }

    /// Over white (screenshots are opaque; renders may be transparent where nothing draws).
    fn lab(&self, p: &[u8]) -> (f64, f64, f64) {
        let a = p[3] as f64 / 255.0;
        let ch = |c: u8| {
            let lin = self.lut[c as usize];
            lin * a + (1.0 - a)
        };
        let (r, g, b) = (ch(p[0]), ch(p[1]), ch(p[2]));
        let x = (0.412_456_4 * r + 0.357_576_1 * g + 0.180_437_5 * b) / 0.950_47;
        let y = 0.212_672_9 * r + 0.715_152_2 * g + 0.072_175_0 * b;
        let z = (0.019_333_9 * r + 0.119_192 * g + 0.950_304_1 * b) / 1.088_83;
        let f = |t: f64| if t > 216.0 / 24389.0 { t.cbrt() } else { (24389.0 / 27.0 * t + 16.0) / 116.0 };
        let (fx, fy, fz) = (f(x), f(y), f(z));
        (116.0 * fy - 16.0, 500.0 * (fx - fy), 200.0 * (fy - fz))
    }
}

/// Whether `img` has a colour within `threshold` of `want` in the 3×3 around (x, y).
fn near(lab: &Lab, img: &Rgba, x: u32, y: u32, want: &[u8], threshold: f64) -> bool {
    let w = lab.lab(want);
    for dy in -1i64..=1 {
        for dx in -1i64..=1 {
            let (nx, ny) = (x as i64 + dx, y as i64 + dy);
            if nx < 0 || ny < 0 || nx >= img.w as i64 || ny >= img.h as i64 {
                continue;
            }
            let k = ((ny as u32 * img.w + nx as u32) * 4) as usize;
            let c = lab.lab(&img.px[k..k + 4]);
            if ((w.0 - c.0).powi(2) + (w.1 - c.1).powi(2) + (w.2 - c.2).powi(2)).sqrt() < threshold {
                return true;
            }
        }
    }
    false
}

/// Compare over the area both images cover; optionally write a diff picture (grey = Chrome,
/// red = pixels that differ) to `diff_png`.
pub fn compare(chrome: &Rgba, vangogh: &Rgba, threshold: f64, diff_png: Option<&Path>) -> DiffResult {
    compare_masked(chrome, vangogh, threshold, diff_png, &[])
}

/// [`compare`], also splitting the result by `text` boxes (page px).
pub fn compare_masked(
    chrome: &Rgba,
    vangogh: &Rgba,
    threshold: f64,
    diff_png: Option<&Path>,
    text: &[vangogh_geometry::Rect],
) -> DiffResult {
    let w = chrome.w.min(vangogh.w);
    let h = chrome.h.min(vangogh.h);
    let mut mask = vec![false; (w * h) as usize];
    for r in text {
        let (x0, y0) = (r.x.floor().max(0.0) as u32, r.y.floor().max(0.0) as u32);
        let (x1, y1) = (((r.x + r.w).ceil().max(0.0) as u32).min(w), ((r.y + r.h).ceil().max(0.0) as u32).min(h));
        for y in y0..y1 {
            for x in x0..x1 {
                mask[(y * w + x) as usize] = true;
            }
        }
    }
    let (mut outside, mut outside_ok, mut bad, mut bad_in_text) = (0u64, 0u64, 0u64, 0u64);
    let lab = Lab::new();
    let mut matching = 0u64;
    let mut aa = 0u64;
    let mut sum = 0.0;
    let mut out = diff_png.map(|_| vec![0u8; (w * h * 4) as usize]);
    for y in 0..h {
        for x in 0..w {
            let i = ((y * chrome.w + x) * 4) as usize;
            let j = ((y * vangogh.w + x) * 4) as usize;
            let (a, b) = (&chrome.px[i..i + 4], &vangogh.px[j..j + 4]);
            let d = if a == b {
                0.0
            } else {
                let (l1, a1, b1) = lab.lab(a);
                let (l2, a2, b2) = lab.lab(b);
                ((l1 - l2).powi(2) + (a1 - a2).powi(2) + (b1 - b2).powi(2)).sqrt()
            };
            sum += d;
            let ok = d < threshold;
            let in_text = mask[(y * w + x) as usize];
            if !in_text {
                outside += 1;
                outside_ok += ok as u64;
            }
            if !ok {
                bad += 1;
                bad_in_text += in_text as u64;
            }
            if ok {
                matching += 1;
            } else if near(&lab, chrome, x, y, b, threshold) && near(&lab, vangogh, x, y, a, threshold) {
                aa += 1;
            }
            if let Some(o) = &mut out {
                let k = ((y * w + x) * 4) as usize;
                let g = ((a[0] as u32 + a[1] as u32 + a[2] as u32) / 3) as u8;
                let g = 128 + g / 2;
                if ok {
                    o[k..k + 4].copy_from_slice(&[g, g, g, 255]);
                } else {
                    o[k..k + 4].copy_from_slice(&[255, 0, 0, 255]);
                }
            }
        }
    }
    if let (Some(path), Some(px)) = (diff_png, out) {
        let info = skia_safe::ImageInfo::new(
            (w as i32, h as i32),
            skia_safe::ColorType::RGBA8888,
            skia_safe::AlphaType::Unpremul,
            None,
        );
        if let Some(img) = skia_safe::images::raster_from_data(&info, skia_safe::Data::new_copy(&px), (w * 4) as usize)
            && let Some(data) = img.encode(None, skia_safe::EncodedImageFormat::PNG, 100)
        {
            let _ = std::fs::write(path, data.as_bytes());
        }
    }
    let pixels = w as u64 * h as u64;
    DiffResult {
        width: w,
        height: h,
        pixels,
        matching,
        percent: if pixels == 0 { 0.0 } else { matching as f64 * 100.0 / pixels as f64 },
        mean_delta_e: if pixels == 0 { 0.0 } else { sum / pixels as f64 },
        percent_aa_tolerant: if pixels == 0 { 0.0 } else { (matching + aa) as f64 * 100.0 / pixels as f64 },
        percent_outside_text: if outside == 0 { 100.0 } else { outside_ok as f64 * 100.0 / outside as f64 },
        mismatch_in_text: if bad == 0 { 0.0 } else { bad_in_text as f64 * 100.0 / bad as f64 },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identical_and_different() {
        let a = Rgba { w: 2, h: 1, px: vec![255, 255, 255, 255, 0, 0, 0, 255] };
        let b = Rgba { w: 2, h: 1, px: vec![255, 255, 255, 255, 40, 40, 40, 255] };
        let r = compare(&a, &a, 3.0, None);
        assert_eq!(r.matching, 2);
        let r = compare(&a, &b, 3.0, None);
        assert_eq!(r.matching, 1);
        assert!((r.percent - 50.0).abs() < 1e-9);
        // A barely different grey still matches.
        let c = Rgba { w: 2, h: 1, px: vec![254, 254, 254, 255, 1, 1, 1, 255] };
        assert_eq!(compare(&a, &c, 3.0, None).matching, 2);
    }
}
