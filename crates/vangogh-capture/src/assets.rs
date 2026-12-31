//! The capture's images: the blob folder the driver filled (`<capture>/blobs/<sha256>`), their
//! sizes, and new blobs cut from screenshots.

use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use vangogh_geometry::Rect;
use vangogh_render::skia_safe;

pub struct Assets {
    pub dir: PathBuf,
    dims: HashMap<String, Option<(u32, u32)>>,
    shots: HashMap<PathBuf, Option<skia_safe::Image>>,
}

pub fn decode(bytes: &[u8]) -> Option<skia_safe::Image> {
    vangogh_render::decode_image(bytes)
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

impl Assets {
    pub fn new(dir: impl Into<PathBuf>) -> Assets {
        Assets { dir: dir.into(), dims: HashMap::new(), shots: HashMap::new() }
    }

    /// Pixel size of blob `hash` (`None` when missing or not an image Skia decodes).
    pub fn dims(&mut self, hash: &str) -> Option<(u32, u32)> {
        let dir = &self.dir;
        *self.dims.entry(hash.to_string()).or_insert_with(|| {
            let bytes = std::fs::read(dir.join(hash)).ok()?;
            let img = decode(&bytes)?;
            Some((img.width() as u32, img.height() as u32))
        })
    }

    /// Store `bytes` as a blob; returns its hash.
    pub fn put(&mut self, bytes: &[u8]) -> std::io::Result<String> {
        let hash = sha256_hex(bytes);
        let p = self.dir.join(&hash);
        if !p.exists() {
            std::fs::write(&p, bytes)?;
        }
        Ok(hash)
    }

    /// `r` (page px) cut out of screenshot `shot` as a new PNG blob: (hash, width, height).
    pub fn crop(&mut self, shot: &Path, r: Rect) -> Option<(String, u32, u32)> {
        let img = self
            .shots
            .entry(shot.to_path_buf())
            .or_insert_with(|| std::fs::read(shot).ok().and_then(|b| decode(&b)))
            .clone()?;
        let x0 = r.x.floor().max(0.0) as i32;
        let y0 = r.y.floor().max(0.0) as i32;
        let x1 = (r.x + r.w).ceil().min(img.width() as f64) as i32;
        let y1 = (r.y + r.h).ceil().min(img.height() as f64) as i32;
        if x1 <= x0 || y1 <= y0 {
            return None;
        }
        let (w, h) = (x1 - x0, y1 - y0);
        let mut surface = skia_safe::surfaces::raster_n32_premul((w, h))?;
        surface.canvas().draw_image(&img, (-x0 as f32, -y0 as f32), None);
        let data = surface.image_snapshot().encode(None, skia_safe::EncodedImageFormat::PNG, 100)?;
        let hash = self.put(data.as_bytes()).ok()?;
        Some((hash, w as u32, h as u32))
    }

    pub fn read(&self, hash: &str) -> Option<Vec<u8>> {
        std::fs::read(self.dir.join(hash)).ok()
    }
}

/// Viewport screenshots taken while scrolling (path, scroll y) → one `width × height` PNG.
pub fn stitch(tiles: &[(PathBuf, f64)], width: i32, height: i32, out: &Path) -> anyhow::Result<()> {
    let mut surface = skia_safe::surfaces::raster_n32_premul((width.max(1), height.max(1)))
        .ok_or_else(|| anyhow::anyhow!("can't allocate {width}×{height}"))?;
    let canvas = surface.canvas();
    canvas.clear(skia_safe::Color::WHITE);
    for (p, y) in tiles {
        let img = decode(&std::fs::read(p)?).ok_or_else(|| anyhow::anyhow!("{} is not an image", p.display()))?;
        canvas.draw_image(&img, (0.0, *y as f32), None);
    }
    let data = surface
        .image_snapshot()
        .encode(None, skia_safe::EncodedImageFormat::PNG, 100)
        .ok_or_else(|| anyhow::anyhow!("can't encode"))?;
    std::fs::write(out, data.as_bytes())?;
    Ok(())
}
