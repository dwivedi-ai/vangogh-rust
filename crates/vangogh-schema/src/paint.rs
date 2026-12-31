use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use ts_rs::TS;
use vangogh_geometry::Vec2;

pub const MIN_TILE_SCALE: f64 = 0.01;
pub const MAX_TILE_SCALE: f64 = 100.0;

/// sRGB-encoded color, components in `0..=1` (what designers see in a hex value).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
#[ts(export)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    #[serde(default = "one")]
    pub a: f32,
}

fn one() -> f32 {
    1.0
}

impl Color {
    pub const BLACK: Color = Color { r: 0.0, g: 0.0, b: 0.0, a: 1.0 };
    pub const WHITE: Color = Color { r: 1.0, g: 1.0, b: 1.0, a: 1.0 };

    pub const fn rgba(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self { r, g, b, a }
    }

    /// Parse `#rgb`, `#rrggbb` or `#rrggbbaa` (leading `#` optional).
    pub fn from_hex(hex: &str) -> Option<Color> {
        let h = hex.trim().trim_start_matches('#');
        let expand = |c: char| c.to_digit(16).map(|v| (v * 17) as f32 / 255.0);
        let pair = |i: usize| u8::from_str_radix(h.get(i..i + 2)?, 16).ok().map(|v| v as f32 / 255.0);
        match h.len() {
            3 => {
                let mut c = h.chars();
                Some(Color::rgba(expand(c.next()?)?, expand(c.next()?)?, expand(c.next()?)?, 1.0))
            }
            6 => Some(Color::rgba(pair(0)?, pair(2)?, pair(4)?, 1.0)),
            8 => Some(Color::rgba(pair(0)?, pair(2)?, pair(4)?, pair(6)?)),
            _ => None,
        }
    }

    /// `#RRGGBB`, or `#RRGGBBAA` when the alpha *byte* isn't 255 (a = 0.999 is opaque here, as in
    /// the web and codegen: one color, one hex; H1 D1).
    pub fn to_hex(&self) -> String {
        let c = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        match c(self.a) {
            255 => format!("#{:02X}{:02X}{:02X}", c(self.r), c(self.g), c(self.b)),
            a => format!("#{:02X}{:02X}{:02X}{a:02X}", c(self.r), c(self.g), c(self.b)),
        }
    }

    pub fn is_valid(&self) -> bool {
        [self.r, self.g, self.b, self.a].iter().all(|v| v.is_finite() && (0.0..=1.0).contains(v))
    }
}

/// One color stop of a gradient; `position` runs 0–1 along it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
#[ts(export)]
pub struct ColorStop {
    pub position: f32,
    pub color: Color,
}

/// How a gradient spreads from its handles (Figma's four kinds).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum GradientKind {
    Linear,
    Radial,
    Angular,
    Diamond,
}

/// Most stops a gradient may have.
pub const MAX_GRADIENT_STOPS: usize = 32;

/// How an image fills its layer (Figma's image scale modes).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum ImageScaleMode {
    /// Cover the box, cropping the overflow (centered).
    #[default]
    Fill,
    /// Fit inside the box, letterboxed (centered).
    Fit,
    /// Show the `crop` part of the image stretched to the box.
    Crop,
    /// Repeat at `scale` × the image's natural size from the top-left.
    Tile,
}

/// Largest image side the document accepts (px).
pub const MAX_IMAGE_SIDE: u32 = 32_768;

/// Whether `hash` looks like a blob id: 64 lowercase hex characters (SHA-256).
pub fn is_blob_hash(hash: &str) -> bool {
    hash.len() == 64 && hash.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

/// Where an image's pixels land in a layer box `(w, h)`: the affine (a, b, c, d, e, f) mapping
/// image pixels to local pixels for `mode` (tile repeats it), with the picture turned by
/// `rotation` degrees clockwise about its centre first (Figma's image rotation: the turned
/// picture is what fills, fits, tiles or is cropped). Shared by every renderer; the web's
/// `imagePlacement` (editor/images.ts) runs the same cases (fixture `image-paint.json`).
pub fn image_placement(
    mode: ImageScaleMode,
    image: (f64, f64),
    box_size: (f64, f64),
    scale: f64,
    crop: Option<vangogh_geometry::Rect>,
    rotation: f64,
) -> vangogh_geometry::Affine {
    let (iw0, ih0) = (image.0.max(1.0), image.1.max(1.0));
    let r = rotation.to_radians();
    let (cos, sin) = if rotation.rem_euclid(90.0) == 0.0 {
        // Exact quarter turns (no 1e-17 leftovers).
        match rotation.rem_euclid(360.0) as i64 {
            90 => (0.0, 1.0),
            180 => (-1.0, 0.0),
            270 => (0.0, -1.0),
            _ => (1.0, 0.0),
        }
    } else {
        (r.cos(), r.sin())
    };
    // The turned picture's bounds, and the map from picture pixels into them.
    let (iw, ih) = (iw0 * cos.abs() + ih0 * sin.abs(), iw0 * sin.abs() + ih0 * cos.abs());
    let turn = vangogh_geometry::Affine {
        a: cos,
        b: sin,
        c: -sin,
        d: cos,
        e: iw / 2.0 - (cos * iw0 / 2.0 - sin * ih0 / 2.0),
        f: ih / 2.0 - (sin * iw0 / 2.0 + cos * ih0 / 2.0),
    };
    let (w, h) = box_size;
    let centered =
        |s: f64| vangogh_geometry::Affine { a: s, b: 0.0, c: 0.0, d: s, e: (w - iw * s) / 2.0, f: (h - ih * s) / 2.0 };
    let place = match mode {
        ImageScaleMode::Fill => centered((w / iw).max(h / ih)),
        ImageScaleMode::Fit => centered((w / iw).min(h / ih)),
        ImageScaleMode::Crop => {
            let c = crop.unwrap_or(vangogh_geometry::Rect::new(0.0, 0.0, 1.0, 1.0));
            let (sx, sy) = (w / (c.w * iw).max(1e-9), h / (c.h * ih).max(1e-9));
            vangogh_geometry::Affine { a: sx, b: 0.0, c: 0.0, d: sy, e: -c.x * iw * sx, f: -c.y * ih * sy }
        }
        ImageScaleMode::Tile => vangogh_geometry::Affine { a: scale, b: 0.0, c: 0.0, d: scale, e: 0.0, f: 0.0 },
    };
    place.mul(&turn)
}

/// Image adjustments (Figma's image settings: Exposure, Contrast, Saturation, Temperature, Tint,
/// Highlights, Shadows), each −1…1 with 0 = unchanged. Applied to the image's sRGB values as a
/// colour matrix then a tone curve ([`color_matrix`](Self::color_matrix), [`tone`](Self::tone)), the same
/// numbers in Skia and in the SVG canvas (`feColorMatrix` + `feComponentTransfer`).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ImageFilters {
    #[serde(default)]
    pub exposure: f32,
    #[serde(default)]
    pub contrast: f32,
    #[serde(default)]
    pub saturation: f32,
    #[serde(default)]
    pub temperature: f32,
    #[serde(default)]
    pub tint: f32,
    #[serde(default)]
    pub highlights: f32,
    #[serde(default)]
    pub shadows: f32,
}

/// Adjustment names in Figma's order (markup and the image panel).
pub const IMAGE_FILTER_NAMES: [&str; 7] =
    ["exposure", "contrast", "saturation", "temperature", "tint", "highlights", "shadows"];

impl ImageFilters {
    /// Values in [`IMAGE_FILTER_NAMES`] order.
    pub fn values(&self) -> [f32; 7] {
        [self.exposure, self.contrast, self.saturation, self.temperature, self.tint, self.highlights, self.shadows]
    }

    /// Set the value at `i` in [`IMAGE_FILTER_NAMES`] order.
    pub fn set(&mut self, i: usize, v: f32) {
        let slot = match i {
            0 => &mut self.exposure,
            1 => &mut self.contrast,
            2 => &mut self.saturation,
            3 => &mut self.temperature,
            4 => &mut self.tint,
            5 => &mut self.highlights,
            _ => &mut self.shadows,
        };
        *slot = v;
    }

    pub fn is_neutral(&self) -> bool {
        self.values().iter().all(|v| *v == 0.0)
    }

    pub fn is_valid(&self) -> bool {
        self.values().iter().all(|v| v.is_finite() && (-1.0..=1.0).contains(v))
    }

    /// The linear part as a row-major 4×5 colour matrix (RGBA rows; the last column is an offset in
    /// 0–1 units): exposure (×2^e), contrast (around mid-grey, ×(1 + c)), saturation (Rec. 709
    /// luma, ×(1 + s)), then temperature (warmer: more red, less blue) and tint (positive = magenta).
    pub fn color_matrix(&self) -> [f32; 20] {
        type M = [[f64; 5]; 4];
        let id = |k: [f64; 3]| -> M {
            let mut m = [[0.0; 5]; 4];
            for (i, v) in k.iter().enumerate() {
                m[i][i] = *v;
            }
            m[3][3] = 1.0;
            m
        };
        // b ∘ a: apply `a`, then `b`.
        let then = |a: M, b: M| -> M {
            let mut out = [[0.0; 5]; 4];
            for i in 0..4 {
                for j in 0..5 {
                    let mut v: f64 = (0..4).map(|k| b[i][k] * a[k][j]).sum();
                    if j == 4 {
                        v += b[i][4];
                    }
                    out[i][j] = v;
                }
            }
            out
        };
        let e = 2f64.powf(self.exposure as f64);
        let k = 1.0 + self.contrast as f64;
        let mut contrast = id([k, k, k]);
        for row in contrast.iter_mut().take(3) {
            row[4] = (1.0 - k) / 2.0;
        }
        let s = 1.0 + self.saturation as f64;
        let luma = [0.2126, 0.7152, 0.0722];
        let mut sat = id([1.0, 1.0, 1.0]);
        for (i, row) in sat.iter_mut().take(3).enumerate() {
            for (j, l) in luma.iter().enumerate() {
                row[j] = (1.0 - s) * l + if i == j { s } else { 0.0 };
            }
        }
        let (t, g) = (self.temperature as f64, self.tint as f64);
        let warm = id([1.0 + 0.2 * t, 1.0 - 0.2 * g, 1.0 - 0.2 * t]);
        let m = then(then(then(id([e, e, e]), contrast), sat), warm);
        let mut out = [0.0f32; 20];
        for i in 0..4 {
            for j in 0..5 {
                out[i * 5 + j] = m[i][j] as f32;
            }
        }
        out
    }

    /// The tone curve for highlights and shadows: `x` (0–1) → its new value. Shadows lift or
    /// deepen the dark tones (a bump peaking at ⅓), highlights the light ones (peaking at ⅔); black
    /// and white stay put.
    pub fn tone(&self, x: f64) -> f64 {
        let bump_dark = x * (1.0 - x) * (1.0 - x) * 6.75;
        let bump_light = x * x * (1.0 - x) * 6.75;
        (x + 0.25 * (self.shadows as f64 * bump_dark + self.highlights as f64 * bump_light)).clamp(0.0, 1.0)
    }

    /// The tone curve sampled at `n` evenly spaced points (a lookup table).
    pub fn tone_table(&self, n: usize) -> Vec<f64> {
        (0..n).map(|i| self.tone(i as f64 / (n - 1).max(1) as f64)).collect()
    }

    /// Whether the tone curve changes anything.
    pub fn has_tone(&self) -> bool {
        self.highlights != 0.0 || self.shadows != 0.0
    }
}

/// A fill or stroke paint.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(tag = "type", rename_all = "camelCase")]
#[ts(export)]
pub enum Paint {
    Solid {
        color: Color,
        #[serde(default = "one")]
        opacity: f32,
        #[serde(default = "yes")]
        visible: bool,
    },
    /// A gradient across the layer's box. `handles` are Figma's three gradient handles in box
    /// units (0,0 top-left … 1,1 bottom-right): start (center for radial/angular/diamond), end,
    /// and width (the second axis of radial/diamond, unused by linear).
    Gradient {
        kind: GradientKind,
        stops: Vec<ColorStop>,
        handles: Vec<Vec2>,
        #[serde(default = "one")]
        opacity: f32,
        #[serde(default = "yes")]
        visible: bool,
    },
    /// An image from the project's blob store (`hash` = SHA-256 of the file).
    #[serde(rename_all = "camelCase")]
    Image {
        hash: String,
        /// Natural size of the image in pixels.
        width: u32,
        height: u32,
        #[serde(default)]
        scale_mode: ImageScaleMode,
        /// Tile size as a multiple of the natural size (tile mode; default 1).
        #[serde(default = "one")]
        scale: f32,
        /// Crop mode: the part of the image shown, in image units 0–1 (default: all of it).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        crop: Option<vangogh_geometry::Rect>,
        /// The picture turned clockwise, degrees (Figma's Rotate 90°; any angle draws).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        rotation: Option<f64>,
        /// Exposure, contrast, saturation, temperature, tint, highlights and shadows. `None` = none.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        filters: Option<ImageFilters>,
        #[serde(default = "one")]
        opacity: f32,
        #[serde(default = "yes")]
        visible: bool,
    },
}

fn yes() -> bool {
    true
}

impl Paint {
    pub fn solid(color: Color) -> Paint {
        Paint::Solid { color, opacity: 1.0, visible: true }
    }

    /// Figma's default gradient of a kind from one color: that color fading out, top to bottom
    /// (linear) or from the center (the others).
    pub fn gradient(kind: GradientKind, color: Color) -> Paint {
        let handles = match kind {
            GradientKind::Linear => vec![Vec2::new(0.5, 0.0), Vec2::new(0.5, 1.0), Vec2::new(0.0, 0.0)],
            _ => vec![Vec2::new(0.5, 0.5), Vec2::new(1.0, 0.5), Vec2::new(0.5, 1.0)],
        };
        let stops = vec![
            ColorStop { position: 0.0, color: Color { a: 1.0, ..color } },
            ColorStop { position: 1.0, color: Color { a: 0.0, ..color } },
        ];
        Paint::Gradient { kind, stops, handles, opacity: 1.0, visible: true }
    }

    pub fn visible(&self) -> bool {
        match self {
            Paint::Solid { visible, .. } | Paint::Gradient { visible, .. } | Paint::Image { visible, .. } => *visible,
        }
    }

    pub fn opacity(&self) -> f32 {
        match self {
            Paint::Solid { opacity, .. } | Paint::Gradient { opacity, .. } | Paint::Image { opacity, .. } => *opacity,
        }
    }

    /// The renderer skips hidden and fully transparent paints. An image's
    /// intrinsic alpha is only available after decoding.
    pub fn is_drawn(&self) -> bool {
        self.visible()
            && self.opacity() > 0.
            && match self {
                Paint::Solid { color, .. } => color.a > 0.,
                Paint::Gradient { stops, .. } => stops.iter().any(|s| s.color.a > 0.),
                Paint::Image { .. } => true,
            }
    }

    /// One color that stands for the paint (a gradient's first stop by position; stops aren't
    /// kept sorted): style digests, swatches, eval contrast. The web's agrees (`color.ts`).
    pub fn representative_color(&self) -> Color {
        match self {
            Paint::Solid { color, .. } => *color,
            Paint::Gradient { stops, .. } => {
                stops.iter().min_by(|a, b| a.position.total_cmp(&b.position)).map_or(Color::BLACK, |s| s.color)
            }
            Paint::Image { .. } => Color::rgba(0.5, 0.5, 0.5, 1.0),
        }
    }

    /// An image paint with Figma's defaults (fill the box).
    pub fn image(hash: impl Into<String>, width: u32, height: u32) -> Paint {
        Paint::Image {
            hash: hash.into(),
            width,
            height,
            scale_mode: ImageScaleMode::Fill,
            scale: 1.0,
            crop: None,
            rotation: None,
            filters: None,
            opacity: 1.0,
            visible: true,
        }
    }

    pub fn is_valid(&self) -> bool {
        match self {
            Paint::Solid { color, opacity, .. } => color.is_valid() && (0.0..=1.0).contains(opacity),
            Paint::Gradient { stops, handles, opacity, .. } => {
                (2..=MAX_GRADIENT_STOPS).contains(&stops.len())
                    && stops.iter().all(|s| s.color.is_valid() && (0.0..=1.0).contains(&s.position))
                    && handles.len() == 3
                    && handles.iter().all(|h| h.x.is_finite() && h.y.is_finite() && h.x.abs() < 1e4 && h.y.abs() < 1e4)
                    && (0.0..=1.0).contains(opacity)
            }
            Paint::Image { hash, width, height, scale, crop, rotation, filters, opacity, .. } => {
                is_blob_hash(hash)
                    && rotation.is_none_or(|r| r.is_finite() && r.abs() <= 3600.0)
                    && filters.is_none_or(|f| f.is_valid())
                    && (1..=MAX_IMAGE_SIDE).contains(width)
                    && (1..=MAX_IMAGE_SIDE).contains(height)
                    && scale.is_finite()
                    && (MIN_TILE_SCALE as f32..=MAX_TILE_SCALE as f32).contains(scale)
                    && crop.is_none_or(|c| {
                        [c.x, c.y, c.w, c.h].iter().all(|v| v.is_finite())
                            && c.w > 0.0
                            && c.h > 0.0
                            && c.x >= 0.0
                            && c.y >= 0.0
                            && c.x + c.w <= 1.0 + 1e-9
                            && c.y + c.h <= 1.0 + 1e-9
                    })
                    && (0.0..=1.0).contains(opacity)
            }
        }
    }

    /// Text for an image paint (what the AI reads and may write back unchanged):
    /// `image(<hash> 800x600 fill)`, then `rotate=90` and any adjustments (`exposure=0.2
    /// contrast=-0.1 …`, −1…1). None for other paints.
    pub fn image_css(&self) -> Option<String> {
        let Paint::Image { hash, width, height, scale_mode, rotation, filters, .. } = self else { return None };
        let mode = serde_json::to_value(scale_mode).ok()?.as_str()?.to_string();
        let mut out = format!("image({hash} {width}x{height} {mode}");
        if let Some(r) = rotation.filter(|r| *r != 0.0) {
            out += &format!(" rotate={}", fmt_num(r));
        }
        if let Some(f) = filters {
            for (name, v) in IMAGE_FILTER_NAMES.iter().zip(f.values()) {
                if v != 0.0 {
                    out += &format!(" {name}={}", fmt_num(v as f64));
                }
            }
        }
        out.push(')');
        Some(out)
    }

    /// Parse [`image_css`](Self::image_css) text: `image(<hash> <w>x<h> [fill|fit|crop|tile] [rotate=deg] [exposure=…] …)`.
    pub fn parse_image_css(text: &str) -> Result<Paint, String> {
        let inner = text
            .trim()
            .strip_prefix("image(")
            .and_then(|t| t.strip_suffix(')'))
            .ok_or("an image paint looks like image(<hash> <w>x<h> fill)")?;
        let all: Vec<&str> = inner.split_whitespace().collect();
        // `key=value` settings come after the hash, size and mode.
        let (parts, settings): (Vec<&str>, Vec<&str>) = all.into_iter().partition(|p| !p.contains('='));
        let (hash, size) = match parts.as_slice() {
            [h, s] | [h, s, _] => (*h, *s),
            _ => return Err("an image paint looks like image(<hash> <w>x<h> fill)".into()),
        };
        if !is_blob_hash(hash) {
            return Err("an image's hash is the 64-character SHA-256 of a file in the project".into());
        }
        let (w, h) = size.split_once('x').ok_or("image size looks like 800x600")?;
        let (w, h): (u32, u32) = (w.parse().map_err(|_| "image width")?, h.parse().map_err(|_| "image height")?);
        let mode = match parts.get(2) {
            None => ImageScaleMode::Fill,
            Some(m) => serde_json::from_value(serde_json::Value::String((*m).to_string()))
                .map_err(|_| format!("image scale mode is fill, fit, crop or tile (not {m:?})"))?,
        };
        let mut p = Paint::image(hash, w, h);
        if let Paint::Image { scale_mode, rotation, filters, .. } = &mut p {
            *scale_mode = mode;
            let mut f = ImageFilters::default();
            for s in settings {
                let (key, value) = s.split_once('=').expect("partitioned on =");
                let v: f64 = value.parse().map_err(|_| format!("{key} needs a number (not {value:?})"))?;
                if key == "rotate" {
                    *rotation = (v != 0.0).then_some(v);
                    continue;
                }
                let i = IMAGE_FILTER_NAMES.iter().position(|n| *n == key).ok_or_else(|| {
                    format!("unknown image setting {key:?}: rotate, {}", IMAGE_FILTER_NAMES.join(", "))
                })?;
                f.set(i, v as f32);
            }
            *filters = (!f.is_neutral()).then_some(f);
        }
        if !p.is_valid() {
            return Err("image size must be 1–32768 px, rotate finite, adjustments −1 to 1".into());
        }
        Ok(p)
    }
}

/// Split `s` on top-level occurrences of `sep` (not inside parentheses).
pub fn split_top_level(s: &str, sep: impl Fn(char) -> bool) -> Vec<&str> {
    let (mut out, mut depth, mut start) = (vec![], 0i32, 0usize);
    for (i, c) in s.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            c if depth == 0 && sep(c) => {
                if i > start {
                    out.push(&s[start..i]);
                }
                start = i + c.len_utf8();
            }
            _ => {}
        }
    }
    if start < s.len() {
        out.push(&s[start..]);
    }
    out.into_iter().map(str::trim).filter(|p| !p.is_empty()).collect()
}

/// Paints as markup text (what `get_outline` shows and `markup.apply` reads): solid colors as hex
/// with the paint opacity folded in, gradients and images CSS-like, space-separated bottom to top.
/// `None` when no paint is visible.
pub fn paints_css(p: &[Paint]) -> Option<String> {
    let visible: Vec<String> = p
        .iter()
        .filter_map(|p| match p {
            Paint::Solid { color, opacity, visible: true } => Some(Color { a: color.a * opacity, ..*color }.to_hex()),
            g @ Paint::Gradient { visible: true, .. } => g.gradient_css(),
            i @ Paint::Image { visible: true, .. } => i.image_css(),
            _ => None,
        })
        .collect();
    (!visible.is_empty()).then(|| visible.join(" "))
}

/// Parse [`paints_css`]'s format; `"none"` or empty = no paints.
pub fn parse_paints_css(v: &str) -> Result<Vec<Paint>, String> {
    if v.trim().is_empty() || v.trim() == "none" {
        return Ok(vec![]);
    }
    split_top_level(v, char::is_whitespace)
        .into_iter()
        .map(|p| {
            if p.starts_with("image(") {
                Paint::parse_image_css(p)
            } else if p.contains('(') {
                Paint::parse_gradient_css(p)
            } else {
                Color::from_hex(p).map(Paint::solid).ok_or_else(|| {
                    format!("\"{p}\" is not a color; use #RRGGBB, #RRGGBBAA, a gradient like linear-gradient(180deg, #A, #B), or none")
                })
            }
        })
        .collect()
}

fn fmt_num(v: f64) -> String {
    let r = (v * 100.0).round() / 100.0;
    if r.fract() == 0.0 { format!("{}", r as i64) } else { format!("{r}") }
}

impl Paint {
    /// CSS-like text for a gradient (what the AI reads and writes): `linear-gradient(180deg,
    /// #1473E6 0%, #1473E600 100%)`, `radial-gradient(…)`, `conic-gradient(from 90deg, …)`,
    /// `diamond-gradient(…)`. Linear angles follow CSS (0deg = to top, 90deg = to right).
    /// Paint opacity folds into the stops. None for solid paints.
    pub fn gradient_css(&self) -> Option<String> {
        let Paint::Gradient { kind, stops, handles, opacity, .. } = self else { return None };
        let stops: Vec<String> = stops
            .iter()
            .map(|s| {
                format!(
                    "{} {}%",
                    Color { a: s.color.a * opacity, ..s.color }.to_hex(),
                    fmt_num(s.position as f64 * 100.0)
                )
            })
            .collect();
        let (s0, s1) = (handles[0], handles[1]);
        let angle = (s1.x - s0.x).atan2(-(s1.y - s0.y)).to_degrees().rem_euclid(360.0);
        Some(match kind {
            GradientKind::Linear => format!("linear-gradient({}deg, {})", fmt_num(angle), stops.join(", ")),
            GradientKind::Radial => format!("radial-gradient({})", stops.join(", ")),
            GradientKind::Angular => format!("conic-gradient(from {}deg, {})", fmt_num(angle), stops.join(", ")),
            GradientKind::Diamond => format!("diamond-gradient({})", stops.join(", ")),
        })
    }

    /// Parse [`Paint::gradient_css`]'s format (stop positions optional: spread evenly).
    pub fn parse_gradient_css(text: &str) -> Result<Paint, String> {
        let t = text.trim();
        let open = t.find('(').ok_or("expected name(…)")?;
        if !t.ends_with(')') {
            return Err("missing )".into());
        }
        let kind = match &t[..open] {
            "linear-gradient" => GradientKind::Linear,
            "radial-gradient" => GradientKind::Radial,
            "conic-gradient" => GradientKind::Angular,
            "diamond-gradient" => GradientKind::Diamond,
            other => return Err(format!("unknown gradient {other:?}")),
        };
        let mut parts = split_top_level(&t[open + 1..t.len() - 1], |c| c == ',');
        let mut angle: f64 = if kind == GradientKind::Linear { 180.0 } else { 90.0 };
        if let Some(first) = parts.first() {
            let a = first.strip_prefix("from ").unwrap_or(first).trim();
            if let Some(deg) = a.strip_suffix("deg") {
                angle = deg.trim().parse().map_err(|_| format!("bad angle {first:?}"))?;
                parts.remove(0);
            } else if let Some(dir) = a.strip_prefix("to ") {
                angle = match dir.trim() {
                    "top" => 0.0,
                    "right" => 90.0,
                    "bottom" => 180.0,
                    "left" => 270.0,
                    other => return Err(format!("unknown direction {other:?}")),
                };
                parts.remove(0);
            }
        }
        if parts.len() < 2 || parts.len() > MAX_GRADIENT_STOPS {
            return Err(format!("a gradient needs 2–{MAX_GRADIENT_STOPS} color stops"));
        }
        let n = parts.len();
        let stops = parts
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let mut it = p.split_whitespace();
                let color = it.next().and_then(Color::from_hex).ok_or_else(|| format!("bad color stop {p:?}"))?;
                let position = match it.next() {
                    Some(pct) => {
                        pct.strip_suffix('%')
                            .and_then(|v| v.parse::<f32>().ok())
                            .ok_or_else(|| format!("bad stop position {p:?}"))?
                            / 100.0
                    }
                    None => i as f32 / (n - 1) as f32,
                };
                if !(0.0..=1.0).contains(&position) {
                    return Err(format!("stop position out of 0–100%: {p:?}"));
                }
                Ok(ColorStop { position, color })
            })
            .collect::<Result<Vec<_>, String>>()?;
        let rad = angle.to_radians();
        let r6 = |v: f64| (v * 1e6).round() / 1e6;
        let d = Vec2::new(r6(rad.sin() / 2.0), r6(-rad.cos() / 2.0));
        let handles = match kind {
            GradientKind::Linear => {
                vec![Vec2::new(0.5 - d.x, 0.5 - d.y), Vec2::new(0.5 + d.x, 0.5 + d.y), Vec2::new(0.0, 0.0)]
            }
            GradientKind::Angular => {
                vec![Vec2::new(0.5, 0.5), Vec2::new(0.5 + d.x, 0.5 + d.y), Vec2::new(0.5 - d.y, 0.5 + d.x)]
            }
            _ => vec![Vec2::new(0.5, 0.5), Vec2::new(1.0, 0.5), Vec2::new(0.5, 1.0)],
        };
        Ok(Paint::Gradient { kind, stops, handles, opacity: 1.0, visible: true })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_gradient_stands_for_its_first_stop_by_position() {
        // H1 D7: stops aren't kept sorted (the web appends new ones); the first listed was used.
        let (red, blue) = (Color::from_hex("#FF0000").unwrap(), Color::from_hex("#0000FF").unwrap());
        let mut g = Paint::gradient(GradientKind::Linear, red);
        if let Paint::Gradient { stops, .. } = &mut g {
            *stops = vec![ColorStop { position: 1.0, color: red }, ColorStop { position: 0.0, color: blue }];
        }
        assert_eq!(g.representative_color(), blue);
    }

    #[test]
    fn hex_round_trip() {
        assert_eq!(Color::from_hex("#1473E6").unwrap().to_hex(), "#1473E6");
        assert_eq!(Color::from_hex("fff").unwrap(), Color::WHITE);
        assert_eq!(Color::from_hex("#00000080").unwrap().to_hex(), "#00000080");
        // 6 or 8 digits by the alpha byte, as the web and codegen decide (H1 D1).
        assert_eq!(Color::rgba(0.0, 0.0, 0.0, 0.999).to_hex(), "#000000");
        assert_eq!(Color::rgba(0.0, 0.0, 0.0, 0.997).to_hex(), "#000000FE");
        assert!(Color::from_hex("#12345").is_none());
        assert!(Color::from_hex("#zzzzzz").is_none());
    }

    #[test]
    fn drawing_requires_visible_paint_and_nonzero_alpha() {
        assert!(!Paint::solid(Color::rgba(1., 0., 0., 0.)).is_drawn());
        let mut gradient = Paint::gradient(GradientKind::Linear, Color::BLACK);
        assert!(gradient.is_drawn());
        if let Paint::Gradient { stops, .. } = &mut gradient {
            stops[0].color.a = 0.;
        }
        assert!(!gradient.is_drawn());
        let mut image = Paint::image("ab".repeat(32), 1, 1);
        assert!(image.is_drawn());
        if let Paint::Image { visible, .. } = &mut image {
            *visible = false;
        }
        assert!(!image.is_drawn());
        assert!(!Paint::Solid { color: Color::BLACK, opacity: 0., visible: true }.is_drawn());
    }

    #[test]
    fn paint_json_shape() {
        let p = Paint::solid(Color::BLACK);
        let v = serde_json::to_value(&p).unwrap();
        assert_eq!(v["type"], "solid");
        let back: Paint =
            serde_json::from_value(serde_json::json!({"type":"solid","color":{"r":0,"g":0,"b":0}})).unwrap();
        assert_eq!(back, p);
    }

    #[test]
    fn gradients_serialize_validate_and_default() {
        let g = Paint::gradient(GradientKind::Linear, Color::rgba(0.2, 0.4, 0.9, 1.0));
        assert!(g.is_valid() && g.visible() && g.opacity() == 1.0);
        let v = serde_json::to_value(&g).unwrap();
        assert_eq!(v["type"], "gradient");
        assert_eq!(v["kind"], "linear");
        assert_eq!(v["stops"][1]["color"]["a"], 0.0);
        assert_eq!(serde_json::from_value::<Paint>(v).unwrap(), g);
        assert_eq!(g.representative_color(), Color::rgba(0.2, 0.4, 0.9, 1.0));
        let Paint::Gradient { kind, stops, mut handles, opacity, visible } = g else { unreachable!() };
        assert!(
            !Paint::Gradient { kind, stops: stops[..1].to_vec(), handles: handles.clone(), opacity, visible }
                .is_valid()
        );
        handles.pop();
        assert!(!Paint::Gradient { kind, stops, handles, opacity, visible }.is_valid());
    }

    #[test]
    fn gradient_css_round_trips() {
        let g = Paint::parse_gradient_css("linear-gradient(90deg, #1473E6, #7B61FF 100%)").unwrap();
        let Paint::Gradient { kind, handles, stops, .. } = &g else { unreachable!() };
        assert_eq!((*kind, stops.len(), stops[1].position), (GradientKind::Linear, 2, 1.0));
        assert!(
            (handles[0].x - 0.0).abs() < 1e-9 && (handles[1].x - 1.0).abs() < 1e-9 && (handles[0].y - 0.5).abs() < 1e-9
        );
        assert_eq!(g.gradient_css().unwrap(), "linear-gradient(90deg, #1473E6 0%, #7B61FF 100%)");
        let down = Paint::gradient(GradientKind::Linear, Color::BLACK);
        assert_eq!(down.gradient_css().unwrap(), "linear-gradient(180deg, #000000 0%, #00000000 100%)");
        assert_eq!(Paint::parse_gradient_css(&down.gradient_css().unwrap()).unwrap(), down);
        let r = Paint::parse_gradient_css("radial-gradient(#FFFFFF, #000000 80%)").unwrap();
        assert_eq!(r.gradient_css().unwrap(), "radial-gradient(#FFFFFF 0%, #000000 80%)");
        assert!(Paint::parse_gradient_css("conic-gradient(from 45deg, #FFF, #000, #FFF)").is_ok());
        assert!(Paint::parse_gradient_css("linear-gradient(to right, #FFF, #000)").is_ok());
        assert!(Paint::parse_gradient_css("linear-gradient(#FFF)").is_err());
        assert!(Paint::parse_gradient_css("wavy-gradient(#FFF, #000)").is_err());
        assert!(Paint::parse_gradient_css("linear-gradient(#FFF 150%, #000)").is_err());
        assert_eq!(
            split_top_level("#FFF linear-gradient(90deg, #A, #B)  #000", char::is_whitespace),
            vec!["#FFF", "linear-gradient(90deg, #A, #B)", "#000"]
        );
    }

    #[test]
    fn image_paints_validate_round_trip_and_place() {
        let hash = "a".repeat(64);
        let p = Paint::image(hash.clone(), 800, 600);
        assert!(p.is_valid());
        let v = serde_json::to_value(&p).unwrap();
        assert_eq!(v["type"], "image");
        assert_eq!(v["scaleMode"], "fill");
        assert!(v.get("crop").is_none());
        assert_eq!(serde_json::from_value::<Paint>(v).unwrap(), p);
        assert_eq!(p.image_css().unwrap(), format!("image({hash} 800x600 fill)"));
        let back = Paint::parse_image_css(&format!("image({hash} 800x600 tile)")).unwrap();
        assert!(matches!(back, Paint::Image { scale_mode: ImageScaleMode::Tile, width: 800, .. }));
        for bad in [
            "image(abc 1x1)",
            "image(x)",
            &format!("image({hash} 0x10)"),
            &format!("image({hash} 10x10 stretch)"),
            &format!("image({hash} 10x10 fill glow=1)"),
            &format!("image({hash} 10x10 fill exposure=3)"),
        ] {
            assert!(Paint::parse_image_css(bad).is_err(), "{bad}");
        }
        // Rotation and adjustments round-trip.
        let css = format!("image({hash} 800x600 crop rotate=90 exposure=0.25 shadows=-0.5)");
        let p = Paint::parse_image_css(&css).unwrap();
        assert!(
            matches!(&p, Paint::Image { rotation: Some(90.0), filters: Some(f), .. } if f.exposure == 0.25 && f.shadows == -0.5)
        );
        assert_eq!(p.image_css().unwrap(), css);
        assert!(!Paint::image("ABC", 1, 1).is_valid());
        // Fill covers (scaled by the larger ratio, centered); fit contains; crop maps the crop rect.
        let fill = image_placement(ImageScaleMode::Fill, (200.0, 100.0), (100.0, 100.0), 1.0, None, 0.0);
        assert_eq!((fill.a, fill.e, fill.f), (1.0, -50.0, 0.0));
        let fit = image_placement(ImageScaleMode::Fit, (200.0, 100.0), (100.0, 100.0), 1.0, None, 0.0);
        assert_eq!((fit.a, fit.e, fit.f), (0.5, 0.0, 25.0));
        let crop = image_placement(
            ImageScaleMode::Crop,
            (200.0, 100.0),
            (100.0, 50.0),
            1.0,
            Some(vangogh_geometry::Rect::new(0.5, 0.0, 0.5, 1.0)),
            0.0,
        );
        assert_eq!((crop.a, crop.d, crop.e), (1.0, 0.5, -100.0));
        // Turned a quarter, a 200×100 picture fills a 100×100 box as a 100×200 one: its top-left
        // pixel lands at the top right.
        let turned = image_placement(ImageScaleMode::Fill, (200.0, 100.0), (100.0, 100.0), 1.0, None, 90.0);
        let p = turned.apply(vangogh_geometry::Vec2::new(0.0, 0.0));
        assert!((p.x - 100.0).abs() < 1e-9 && (p.y + 50.0).abs() < 1e-9, "{p:?}");
    }
}
