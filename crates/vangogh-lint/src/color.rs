//! Color math: WCAG 2.x contrast, alpha compositing, OKLab distances, and the nearest color that
//! reaches a contrast target.
//!
//! Colors are sRGB-encoded floats 0–1 (the document's convention). Compositing happens in sRGB,
//! like browsers, Figma and vanGogh's renderers do.

use vangogh_schema::Color;

/// An opaque sRGB color (0–1 per channel) used for the math here.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rgb {
    pub r: f64,
    pub g: f64,
    pub b: f64,
}

impl Rgb {
    pub const WHITE: Rgb = Rgb { r: 1.0, g: 1.0, b: 1.0 };
    pub const BLACK: Rgb = Rgb { r: 0.0, g: 0.0, b: 0.0 };

    pub fn new(r: f64, g: f64, b: f64) -> Rgb {
        Rgb { r, g, b }
    }

    /// The color channels of `c` (alpha dropped).
    pub fn of(c: Color) -> Rgb {
        Rgb::new(c.r as f64, c.g as f64, c.b as f64)
    }

    /// `#RRGGBB`.
    pub fn to_hex(self) -> String {
        let q = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        format!("#{:02X}{:02X}{:02X}", q(self.r), q(self.g), q(self.b))
    }

    /// Rounded to 8 bits per channel (what a hex value can hold).
    pub fn quantized(self) -> Rgb {
        let q = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() / 255.0;
        Rgb::new(q(self.r), q(self.g), q(self.b))
    }

    pub fn to_color(self) -> Color {
        Color::rgba(self.r as f32, self.g as f32, self.b as f32, 1.0)
    }

    /// `self` drawn with `alpha` over `under` (source-over).
    pub fn over(self, alpha: f64, under: Rgb) -> Rgb {
        let a = alpha.clamp(0.0, 1.0);
        Rgb::new(self.r * a + under.r * (1.0 - a), self.g * a + under.g * (1.0 - a), self.b * a + under.b * (1.0 - a))
    }
}

fn to_linear(c: f64) -> f64 {
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

fn to_srgb(c: f64) -> f64 {
    if c <= 0.003_130_8 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 }
}

/// WCAG relative luminance.
pub fn luminance(c: Rgb) -> f64 {
    0.2126 * to_linear(c.r) + 0.7152 * to_linear(c.g) + 0.0722 * to_linear(c.b)
}

/// WCAG contrast ratio of two opaque colors (1–21).
pub fn contrast(a: Rgb, b: Rgb) -> f64 {
    let (la, lb) = (luminance(a), luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

/// OKLab (L 0–1, a, b).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Oklab {
    pub l: f64,
    pub a: f64,
    pub b: f64,
}

pub fn to_oklab(c: Rgb) -> Oklab {
    let (r, g, b) = (to_linear(c.r), to_linear(c.g), to_linear(c.b));
    let l = (0.412_221_470_8 * r + 0.536_332_536_3 * g + 0.051_445_992_9 * b).cbrt();
    let m = (0.211_903_498_2 * r + 0.680_699_545_1 * g + 0.107_396_956_6 * b).cbrt();
    let s = (0.088_302_461_9 * r + 0.281_718_837_6 * g + 0.629_978_700_5 * b).cbrt();
    Oklab {
        l: 0.210_454_255_3 * l + 0.793_617_785 * m - 0.004_072_046_8 * s,
        a: 1.977_998_495_1 * l - 2.428_592_205 * m + 0.450_593_709_9 * s,
        b: 0.025_904_037_1 * l + 0.782_771_766_2 * m - 0.808_675_766 * s,
    }
}

/// Linear sRGB of an OKLab color (may be out of gamut).
fn oklab_to_linear(c: Oklab) -> (f64, f64, f64) {
    let l = (c.l + 0.396_337_777_4 * c.a + 0.215_803_757_3 * c.b).powi(3);
    let m = (c.l - 0.105_561_345_8 * c.a - 0.063_854_172_8 * c.b).powi(3);
    let s = (c.l - 0.089_484_177_5 * c.a - 1.291_485_548 * c.b).powi(3);
    (
        4.076_741_662_1 * l - 3.307_711_591_3 * m + 0.230_969_929_2 * s,
        -1.268_438_004_6 * l + 2.609_757_401_1 * m - 0.341_319_396_5 * s,
        -0.004_196_086_3 * l - 0.703_418_614_7 * m + 1.707_614_701 * s,
    )
}

/// The in-gamut sRGB color with lightness `l` and the hue of `(a, b)`, reducing chroma until it
/// fits (CSS Color 4 style gamut mapping, by bisection on chroma).
fn oklab_lightness_in_gamut(l: f64, a: f64, b: f64) -> Rgb {
    let inside = |k: f64| {
        let (r, g, bl) = oklab_to_linear(Oklab { l, a: a * k, b: b * k });
        let eps = 1e-7;
        (r >= -eps && r <= 1.0 + eps && g >= -eps && g <= 1.0 + eps && bl >= -eps && bl <= 1.0 + eps)
            .then(|| Rgb::new(to_srgb(r.clamp(0.0, 1.0)), to_srgb(g.clamp(0.0, 1.0)), to_srgb(bl.clamp(0.0, 1.0))))
    };
    if let Some(c) = inside(1.0) {
        return c;
    }
    let (mut lo, mut hi) = (0.0, 1.0);
    for _ in 0..30 {
        let mid = (lo + hi) / 2.0;
        if inside(mid).is_some() { lo = mid } else { hi = mid }
    }
    inside(lo).unwrap_or_else(|| {
        let v = to_srgb(l.clamp(0.0, 1.0).powi(3));
        Rgb::new(v, v, v)
    })
}

/// Perceptual distance (Euclidean in OKLab, × 100 so ~1 is a just-noticeable difference).
pub fn delta_e(a: Rgb, b: Rgb) -> f64 {
    delta_e_lab(to_oklab(a), to_oklab(b))
}

/// [`delta_e`] of colors already in OKLab.
pub fn delta_e_lab(x: Oklab, y: Oklab) -> f64 {
    ((x.l - y.l).powi(2) + (x.a - y.a).powi(2) + (x.b - y.b).powi(2)).sqrt() * 100.0
}

/// The color closest to `fg` (same hue, changed lightness) whose rendering at `alpha` over `under`
/// has at least `target` contrast against `bg`, quantized to 8-bit. `under` and `bg` differ when a
/// faded group is drawn over something else: the text fades toward what lies outside the group,
/// its background is the group's. `None` when no lightness reaches the target (e.g. the layer is
/// too transparent).
pub fn nearest_accessible(fg: Rgb, alpha: f64, under: Rgb, bg: Rgb, target: f64) -> Option<Rgb> {
    let ratio = |c: Rgb| contrast(c.over(alpha, under), bg);
    if ratio(fg.quantized()) >= target {
        return Some(fg.quantized());
    }
    let lab = to_oklab(fg);
    let at = |l: f64| oklab_lightness_in_gamut(l, lab.a, lab.b);
    let mut best: Option<(f64, Rgb)> = None;
    for end in [0.0, 1.0] {
        if ratio(at(end)) < target {
            continue;
        }
        // Contrast against a fixed background is monotonic along the lightness ray from the
        // original color to the end it moves toward: bisect for the smallest step that passes.
        let (mut near, mut far) = (lab.l, end);
        for _ in 0..40 {
            let mid = (near + far) / 2.0;
            if ratio(at(mid)) >= target { far = mid } else { near = mid }
        }
        // Quantizing to hex may lose a hair of contrast: step outward until it passes.
        let step = if end > lab.l { 0.002 } else { -0.002 };
        let mut l = far;
        let mut found = None;
        for _ in 0..=500 {
            let c = at(l).quantized();
            if ratio(c) >= target {
                found = Some(c);
                break;
            }
            if (l - end).abs() < 1e-9 {
                break;
            }
            l = if step > 0.0 { (l + step).min(end) } else { (l + step).max(end) };
        }
        if let Some(c) = found {
            let d = delta_e(fg, c);
            if best.is_none_or(|(bd, _)| d < bd) {
                best = Some((d, c));
            }
        }
    }
    best.map(|(_, c)| c)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(s: &str) -> Rgb {
        Rgb::of(Color::from_hex(s).unwrap())
    }

    #[test]
    fn wcag_reference_ratios() {
        assert!((contrast(Rgb::BLACK, Rgb::WHITE) - 21.0).abs() < 1e-9);
        assert!((contrast(hex("#767676"), Rgb::WHITE) - 4.54).abs() < 0.01);
        assert!((contrast(hex("#777777"), Rgb::WHITE) - 4.48).abs() < 0.01);
        assert!((contrast(hex("#2563EB"), Rgb::WHITE) - 5.17).abs() < 0.01);
        assert!((contrast(hex("#D1D5DB"), Rgb::WHITE) - 1.47).abs() < 0.01);
        assert_eq!(contrast(hex("#123456"), hex("#123456")), 1.0);
    }

    #[test]
    fn compositing_and_oklab_round_trip() {
        let c = Rgb::BLACK.over(0.5, Rgb::WHITE);
        assert!((c.r - 0.5).abs() < 1e-12);
        for h in ["#000000", "#FFFFFF", "#2563EB", "#D1D5DB", "#FF0000", "#00FF00"] {
            let c = hex(h);
            let lab = to_oklab(c);
            let back = oklab_lightness_in_gamut(lab.l, lab.a, lab.b);
            assert_eq!(back.to_hex(), h, "{h}");
        }
        assert!(delta_e(hex("#2563EB"), hex("#2563EC")) < 0.5);
        assert!(delta_e(Rgb::BLACK, Rgb::WHITE) > 99.0);
    }

    #[test]
    fn nearest_accessible_keeps_hue_and_passes() {
        let fg = hex("#D1D5DB");
        let c = nearest_accessible(fg, 1.0, Rgb::WHITE, Rgb::WHITE, 4.5).unwrap();
        assert!(contrast(c, Rgb::WHITE) >= 4.5, "{}", c.to_hex());
        // Just past the line, not all the way to black.
        assert!(contrast(c, Rgb::WHITE) < 4.8, "{}", c.to_hex());
        // Still a cool gray: blue channel stays the largest.
        assert!(c.b >= c.r && c.b >= c.g, "{}", c.to_hex());
        // Light text on a dark background gets lighter.
        let c = nearest_accessible(hex("#555555"), 1.0, hex("#1E1E1E"), hex("#1E1E1E"), 4.5).unwrap();
        assert!(luminance(c) > luminance(hex("#555555")) && contrast(c, hex("#1E1E1E")) >= 4.5);
        // Already fine → unchanged.
        assert_eq!(nearest_accessible(hex("#111827"), 1.0, Rgb::WHITE, Rgb::WHITE, 4.5).unwrap().to_hex(), "#111827");
        // Too transparent to ever pass.
        assert!(nearest_accessible(fg, 0.2, Rgb::WHITE, Rgb::WHITE, 4.5).is_none());
        // Saturated colors map into gamut.
        let c = nearest_accessible(hex("#FFFF00"), 1.0, Rgb::WHITE, Rgb::WHITE, 4.5).unwrap();
        assert!(contrast(c, Rgb::WHITE) >= 4.5);
    }
}
