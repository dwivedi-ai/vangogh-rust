//! Parsing Chrome's computed CSS values (what a DOM snapshot reports) into vanGogh's units:
//! lengths in px, sRGB colours 0–1 (from `rgb()`, `oklch()`, `oklab()`, `lab()`, `lch()`,
//! `color(srgb|display-p3|srgb-linear …)`), shadows, gradients.

use vangogh_schema::{Color, ColorStop, Effect, GradientKind, Paint, Vec2};

/// `12px`, `0`, `-3.5px` → px. Percentages and keywords → `None`.
pub fn px(s: &str) -> Option<f64> {
    let s = s.trim();
    if s == "0" {
        return Some(0.0);
    }
    s.strip_suffix("px")?.trim().parse().ok().filter(|v: &f64| v.is_finite())
}

/// A length that may be a percentage of `basis`.
pub fn px_or_pct(s: &str, basis: f64) -> Option<f64> {
    let s = s.trim();
    if let Some(p) = s.strip_suffix('%') {
        return p.trim().parse::<f64>().ok().map(|v| v / 100.0 * basis);
    }
    px(s)
}

pub fn num(s: &str) -> Option<f64> {
    s.trim().parse().ok().filter(|v: &f64| v.is_finite())
}

/// Split on `sep` outside parentheses.
pub fn split_top(s: &str, sep: char) -> Vec<&str> {
    let mut out = vec![];
    let (mut depth, mut start) = (0i32, 0usize);
    for (i, c) in s.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            c if c == sep && depth == 0 => {
                out.push(s[start..i].trim());
                start = i + c.len_utf8();
            }
            _ => {}
        }
    }
    let last = s[start..].trim();
    if !last.is_empty() {
        out.push(last);
    }
    out
}

/// Whitespace-separated tokens outside parentheses.
pub fn tokens(s: &str) -> Vec<&str> {
    let mut out = vec![];
    let (mut depth, mut start) = (0i32, None::<usize>);
    for (i, c) in s.char_indices() {
        match c {
            '(' => {
                depth += 1;
                start.get_or_insert(i);
            }
            ')' => depth -= 1,
            c if c.is_whitespace() && depth == 0 => {
                if let Some(st) = start.take() {
                    out.push(&s[st..i]);
                }
            }
            _ => {
                start.get_or_insert(i);
            }
        }
    }
    if let Some(st) = start {
        out.push(&s[st..]);
    }
    out
}

fn srgb_encode(v: f64) -> f64 {
    let v = v.clamp(0.0, 1.0);
    if v <= 0.0031308 { 12.92 * v } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }
}

fn srgb_decode(v: f64) -> f64 {
    let s = v.abs();
    let lin = if s <= 0.04045 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) };
    lin.copysign(v)
}

fn from_linear(r: f64, g: f64, b: f64, a: f64) -> Color {
    Color::rgba(srgb_encode(r) as f32, srgb_encode(g) as f32, srgb_encode(b) as f32, a.clamp(0.0, 1.0) as f32)
}

fn oklab_to_linear(l: f64, a: f64, b: f64) -> (f64, f64, f64) {
    let l_ = l + 0.396_337_777_4 * a + 0.215_803_757_3 * b;
    let m_ = l - 0.105_561_345_8 * a - 0.063_854_172_8 * b;
    let s_ = l - 0.089_484_177_5 * a - 1.291_485_548_0 * b;
    let (l3, m3, s3) = (l_ * l_ * l_, m_ * m_ * m_, s_ * s_ * s_);
    (
        4.076_741_662_1 * l3 - 3.307_711_591_3 * m3 + 0.230_969_929_2 * s3,
        -1.268_438_004_6 * l3 + 2.609_757_401_1 * m3 - 0.341_319_396_5 * s3,
        -0.004_196_086_3 * l3 - 0.703_418_614_7 * m3 + 1.707_614_701_0 * s3,
    )
}

/// CIE Lab (D50) → linear sRGB (D65, Bradford).
fn lab_to_linear(l: f64, a: f64, b: f64) -> (f64, f64, f64) {
    let fy = (l + 16.0) / 116.0;
    let fx = fy + a / 500.0;
    let fz = fy - b / 200.0;
    let (e, k) = (216.0 / 24389.0, 24389.0 / 27.0);
    let f3 = |f: f64| if f * f * f > e { f * f * f } else { (116.0 * f - 16.0) / k };
    let x = f3(fx) * 0.3457 / 0.3585;
    let y = if l > k * e { fy * fy * fy } else { l / k };
    let z = f3(fz) * (1.0 - 0.3457 - 0.3585) / 0.3585;
    // XYZ D50 → linear sRGB D65 (Bradford-adapted matrix).
    (
        3.134_136 * x - 1.617_386 * y - 0.490_662 * z,
        -0.978_795 * x + 1.916_254 * y + 0.033_443 * z,
        0.071_955 * x - 0.228_977 * y + 1.405_386 * z,
    )
}

fn channel(tok: &str, scale: f64) -> Option<f64> {
    let t = tok.trim();
    if t == "none" {
        return Some(0.0);
    }
    if let Some(p) = t.strip_suffix('%') {
        return num(p).map(|v| v / 100.0 * scale);
    }
    num(t)
}

fn hue(tok: &str) -> Option<f64> {
    let t = tok.trim();
    if t == "none" {
        return Some(0.0);
    }
    if let Some(d) = t.strip_suffix("deg") {
        return num(d);
    }
    if let Some(r) = t.strip_suffix("rad") {
        return num(r).map(f64::to_degrees);
    }
    if let Some(r) = t.strip_suffix("turn") {
        return num(r).map(|v| v * 360.0);
    }
    num(t)
}

/// The arguments of a CSS colour function: (channels, alpha).
fn args(inner: &str) -> (Vec<&str>, f64) {
    let (main, alpha) = match inner.split_once('/') {
        Some((m, a)) => (m, channel(a, 1.0).unwrap_or(1.0)),
        None => (inner, 1.0),
    };
    let parts: Vec<&str> = if main.contains(',') {
        main.split(',').map(str::trim).filter(|s| !s.is_empty()).collect()
    } else {
        main.split_whitespace().collect()
    };
    (parts, alpha)
}

/// A computed colour → sRGB (out-of-gamut values clipped, like Chrome draws them on sRGB).
pub fn color(s: &str) -> Option<Color> {
    let s = s.trim();
    let lower = s.to_ascii_lowercase();
    match lower.as_str() {
        "transparent" | "none" | "" => return Some(Color::rgba(0.0, 0.0, 0.0, 0.0)),
        "black" => return Some(Color::BLACK),
        "white" => return Some(Color::WHITE),
        _ => {}
    }
    if s.starts_with('#') {
        return Color::from_hex(s);
    }
    let open = s.find('(')?;
    let name = lower[..open].trim();
    let inner = s[open + 1..].strip_suffix(')')?;
    match name {
        "rgb" | "rgba" => {
            let (p, mut a) = args(inner);
            if p.len() == 4 {
                a = channel(p[3], 1.0)?;
            }
            let c = |i: usize| channel(p.get(i).copied().unwrap_or("0"), 255.0).map(|v| (v / 255.0).clamp(0.0, 1.0));
            Some(Color::rgba(c(0)? as f32, c(1)? as f32, c(2)? as f32, a.clamp(0.0, 1.0) as f32))
        }
        "oklch" | "oklab" | "lab" | "lch" => {
            let (p, a) = args(inner);
            if p.len() < 3 {
                return None;
            }
            let ok = name.starts_with("ok");
            let l = channel(p[0], if ok { 1.0 } else { 100.0 })?;
            let (aa, bb) = if name.ends_with("ch") {
                let c = channel(p[1], if ok { 0.4 } else { 150.0 })?;
                let h = hue(p[2])?.to_radians();
                (c * h.cos(), c * h.sin())
            } else {
                (channel(p[1], if ok { 0.4 } else { 125.0 })?, channel(p[2], if ok { 0.4 } else { 125.0 })?)
            };
            let (r, g, b) = if ok { oklab_to_linear(l, aa, bb) } else { lab_to_linear(l, aa, bb) };
            Some(from_linear(r, g, b, a))
        }
        "color" => {
            let (p, a) = args(inner);
            let space = *p.first()?;
            let v = |i: usize| channel(p.get(i).copied().unwrap_or("0"), 1.0);
            let (r, g, b) = (v(1)?, v(2)?, v(3)?);
            let (lr, lg, lb) = match space {
                "srgb" => (srgb_decode(r), srgb_decode(g), srgb_decode(b)),
                "srgb-linear" => (r, g, b),
                "display-p3" => {
                    let (r, g, b) = (srgb_decode(r), srgb_decode(g), srgb_decode(b));
                    (
                        1.224_940_2 * r - 0.224_940_4 * g,
                        -0.042_056_9 * r + 1.042_057_1 * g,
                        -0.019_637_6 * r - 0.078_636_1 * g + 1.098_273_5 * b,
                    )
                }
                _ => return None,
            };
            Some(from_linear(lr, lg, lb, a))
        }
        _ => None,
    }
}

pub fn is_visible(c: &Color) -> bool {
    c.a > 0.001
}

/// `box-shadow` (computed: `rgba(…) 0px 1px 3px 0px [inset], …`) → effects, bottom first.
pub fn shadows(s: &str) -> Vec<Effect> {
    if s.trim() == "none" || s.trim().is_empty() {
        return vec![];
    }
    let mut out = vec![];
    // CSS lists the top shadow first; vanGogh draws bottom first.
    for item in split_top(s, ',').into_iter().rev() {
        let mut col = Color::rgba(0.0, 0.0, 0.0, 1.0);
        let mut lens = vec![];
        let mut inset = false;
        for t in tokens(item) {
            if t == "inset" {
                inset = true;
            } else if let Some(v) = px(t) {
                lens.push(v);
            } else if let Some(c) = color(t) {
                col = c;
            }
        }
        if col.a <= 0.001 || lens.len() < 2 {
            continue;
        }
        let (x, y) = (lens[0], lens[1]);
        let blur = lens.get(2).copied().unwrap_or(0.0).max(0.0);
        let spread = lens.get(3).copied().unwrap_or(0.0);
        out.push(if inset {
            Effect::InnerShadow { color: col, x, y, blur, spread, visible: true }
        } else {
            Effect::DropShadow { color: col, x, y, blur, spread, visible: true, show_shadow_behind_node: None }
        });
    }
    out
}

/// One `url(…)` or gradient of a `background-image` list.
#[derive(Debug, Clone, PartialEq)]
pub enum Background {
    Url(String),
    Gradient(Paint),
}

/// `background-image` → layers, bottom first (CSS lists the top layer first).
pub fn backgrounds(s: &str, w: f64, h: f64) -> Vec<Background> {
    if s.trim() == "none" || s.trim().is_empty() {
        return vec![];
    }
    let mut out = vec![];
    for item in split_top(s, ',').into_iter().rev() {
        if let Some(rest) = item.strip_prefix("url(") {
            let u = rest.trim_end_matches(')').trim().trim_matches('"').trim_matches('\'');
            out.push(Background::Url(u.to_string()));
        } else if let Some(p) = gradient(item, w, h) {
            out.push(Background::Gradient(p));
        }
    }
    out
}

/// `linear-gradient(…)` / `radial-gradient(…)` → a vanGogh gradient over a `w × h` box.
pub fn gradient(s: &str, w: f64, h: f64) -> Option<Paint> {
    let s = s.trim();
    let (kind, inner) = if let Some(r) = s.strip_prefix("linear-gradient(") {
        (GradientKind::Linear, r.strip_suffix(')')?)
    } else if let Some(r) = s.strip_prefix("repeating-linear-gradient(") {
        (GradientKind::Linear, r.strip_suffix(')')?)
    } else if let Some(r) = s.strip_prefix("radial-gradient(") {
        (GradientKind::Radial, r.strip_suffix(')')?)
    } else {
        return None;
    };
    let mut parts = split_top(inner, ',');
    let mut angle = 180.0f64; // "to bottom"
    let mut radial_center = (0.5, 0.5);
    let mut radial_size: Option<(f64, f64)> = None;
    if let Some(first) = parts.first().copied() {
        let lead = first.trim();
        let is_color = color(tokens(lead).first().copied().unwrap_or("")).is_some();
        if !is_color {
            parts.remove(0);
            // `to right in oklab`, `45deg`, `circle at 50% 50%`…
            let head = lead.split(" in ").next().unwrap_or(lead).trim();
            if kind == GradientKind::Linear {
                if let Some(a) =
                    hue(head).filter(|_| head.ends_with("deg") || head.ends_with("turn") || head.ends_with("rad"))
                {
                    angle = a;
                } else if let Some(to) = head.strip_prefix("to ") {
                    let (mut dx, mut dy) = (0.0f64, 0.0f64);
                    for t in to.split_whitespace() {
                        match t {
                            "top" => dy = -1.0,
                            "bottom" => dy = 1.0,
                            "left" => dx = -1.0,
                            "right" => dx = 1.0,
                            _ => {}
                        }
                    }
                    // Corner directions follow the box's aspect ratio (CSS "magic corners").
                    angle = if dx != 0.0 && dy != 0.0 {
                        (dx * h).atan2(-dy * w).to_degrees()
                    } else {
                        dx.atan2(-dy).to_degrees()
                    };
                }
            } else {
                let (size, at) = match head.split_once("at ") {
                    Some((size, at)) => (size.trim(), Some(at)),
                    None => (head, None),
                };
                let lens: Vec<f64> = size
                    .split_whitespace()
                    .enumerate()
                    .filter_map(|(k, t)| {
                        px_or_pct(t, if k == 0 { w } else { h }).map(|v| v / if k == 0 { w } else { h }.max(1e-9))
                    })
                    .collect();
                if !lens.is_empty() {
                    radial_size = Some(match lens.len() {
                        1 if size.contains("circle") || !size.contains('%') => (lens[0], lens[0] * w / h.max(1e-9)),
                        1 => (lens[0], lens[0]),
                        _ => (lens[0], lens[1]),
                    });
                }
                if let Some(at) = at {
                    let t: Vec<&str> = at.split_whitespace().collect();
                    let pos = |v: Option<&&str>, basis: f64| -> f64 {
                        match v.copied() {
                            Some("left") | Some("top") => 0.0,
                            Some("right") | Some("bottom") => 1.0,
                            Some("center") | None => 0.5,
                            Some(o) => px_or_pct(o, basis).map(|p| p / basis.max(1e-9)).unwrap_or(0.5),
                        }
                    };
                    radial_center = (pos(t.first(), w), pos(t.get(1), h));
                }
            }
        }
    }
    // Stops: `color [pos [pos]]`.
    let theta = angle.to_radians();
    let len = (w * theta.sin()).abs() + (h * theta.cos()).abs();
    let mut stops: Vec<(Color, Option<f64>)> = vec![];
    for p in &parts {
        let t = tokens(p);
        let Some(c) = t.first().and_then(|c| color(c)) else { continue };
        let positions: Vec<f64> =
            t[1..].iter().filter_map(|v| px_or_pct(v, len.max(1e-9)).map(|x| x / len.max(1e-9))).collect();
        if positions.is_empty() {
            stops.push((c, None));
        }
        for pos in positions {
            stops.push((c, Some(pos)));
        }
    }
    if stops.len() < 2 {
        return None;
    }
    // Missing positions: first 0, last 1, the rest evenly between their neighbours.
    let n = stops.len();
    if stops[0].1.is_none() {
        stops[0].1 = Some(0.0);
    }
    if stops[n - 1].1.is_none() {
        stops[n - 1].1 = Some(1.0);
    }
    let mut i = 0;
    while i < n {
        if stops[i].1.is_none() {
            let start = i - 1;
            let mut end = i;
            while stops[end].1.is_none() {
                end += 1;
            }
            let (a, b) = (stops[start].1.unwrap(), stops[end].1.unwrap());
            for (k, stop) in stops.iter_mut().enumerate().take(end).skip(start + 1) {
                stop.1 = Some(a + (b - a) * (k - start) as f64 / (end - start) as f64);
            }
            i = end;
        }
        i += 1;
    }
    let stops: Vec<ColorStop> = stops
        .into_iter()
        .map(|(c, p)| ColorStop { position: p.unwrap_or(0.0).clamp(0.0, 1.0) as f32, color: c })
        .collect();
    let handles = match kind {
        GradientKind::Linear => {
            let (dx, dy) = (theta.sin(), -theta.cos());
            let (cx, cy) = (w / 2.0, h / 2.0);
            let (sx, sy) = (cx - dx * len / 2.0, cy - dy * len / 2.0);
            let (ex, ey) = (cx + dx * len / 2.0, cy + dy * len / 2.0);
            let nz = |v: f64, d: f64| if d > 0.0 { v / d } else { 0.0 };
            vec![
                Vec2::new(nz(sx, w), nz(sy, h)),
                Vec2::new(nz(ex, w), nz(ey, h)),
                Vec2::new(nz(sx - dy * len / 2.0, w), nz(sy + dx * len / 2.0, h)),
            ]
        }
        _ => {
            // Farthest corner ellipse.
            let (cx, cy) = radial_center;
            let (rx, ry) = radial_size
                .unwrap_or((cx.max(1.0 - cx) * std::f64::consts::SQRT_2, cy.max(1.0 - cy) * std::f64::consts::SQRT_2));
            vec![Vec2::new(cx, cy), Vec2::new(cx + rx, cy), Vec2::new(cx, cy + ry)]
        }
    };
    Some(Paint::Gradient { kind, stops, handles, opacity: 1.0, visible: true })
}

/// The families of a `font-family` stack, unquoted.
pub fn font_stack(s: &str) -> Vec<String> {
    s.split(',').map(|f| f.trim().trim_matches('"').trim_matches('\'').to_string()).filter(|f| !f.is_empty()).collect()
}

/// A corner radius (`8px`, `8px 4px` elliptical → the first, `50%` of the shorter side).
pub fn radius(s: &str, w: f64, h: f64) -> f64 {
    let first = s.split_whitespace().next().unwrap_or("0");
    px_or_pct(first, w.min(h)).unwrap_or(0.0).max(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(c: Color, r: f32, g: f32, b: f32, a: f32) -> bool {
        (c.r - r).abs() < 0.01 && (c.g - g).abs() < 0.01 && (c.b - b).abs() < 0.01 && (c.a - a).abs() < 0.01
    }

    #[test]
    fn colors() {
        assert!(close(color("rgb(255, 0, 0)").unwrap(), 1.0, 0.0, 0.0, 1.0));
        assert!(close(color("rgba(0, 0, 0, 0.5)").unwrap(), 0.0, 0.0, 0.0, 0.5));
        assert!(close(color("rgb(0 128 255 / 0.25)").unwrap(), 0.0, 0.502, 1.0, 0.25));
        // Tailwind v4's neutral-900 / white / blue-500 in OKLCH.
        assert!(close(color("oklch(0.205 0 0)").unwrap(), 0.090, 0.090, 0.090, 1.0));
        assert!(close(color("oklch(1 0 0)").unwrap(), 1.0, 1.0, 1.0, 1.0));
        assert!(close(color("oklch(62.3% 0.214 259.815)").unwrap(), 0.169, 0.498, 1.0, 1.0));
        assert!(close(color("color(srgb 1 0.5 0 / 0.5)").unwrap(), 1.0, 0.5, 0.0, 0.5));
        assert!(close(color("lab(50 0 0)").unwrap(), 0.467, 0.467, 0.467, 1.0));
        assert_eq!(color("transparent").unwrap().a, 0.0);
    }

    #[test]
    fn lengths_and_tokens() {
        assert_eq!(px("12.5px"), Some(12.5));
        assert_eq!(px("auto"), None);
        assert_eq!(px_or_pct("50%", 200.0), Some(100.0));
        assert_eq!(
            tokens("rgba(0, 0, 0, 0.1) 0px 1px 3px 0px"),
            vec!["rgba(0, 0, 0, 0.1)", "0px", "1px", "3px", "0px"]
        );
        assert_eq!(split_top("a(1, 2), b", ','), vec!["a(1, 2)", "b"]);
        assert_eq!(radius("9999px", 80.0, 32.0), 9999.0);
        assert_eq!(radius("50%", 80.0, 32.0), 16.0);
    }

    #[test]
    fn box_shadows() {
        let fx = shadows("rgba(0, 0, 0, 0.1) 0px 1px 3px 0px, rgba(0, 0, 0, 0.1) 0px 1px 2px -1px");
        assert_eq!(fx.len(), 2);
        match &fx[1] {
            Effect::DropShadow { y, blur, spread, .. } => assert_eq!((*y, *blur, *spread), (1.0, 3.0, 0.0)),
            e => panic!("{e:?}"),
        }
        assert!(matches!(shadows("rgb(0, 0, 0) 0px 0px 0px 1px inset")[0], Effect::InnerShadow { .. }));
        assert!(shadows("none").is_empty());
    }

    #[test]
    fn gradients() {
        let Some(Paint::Gradient { stops, handles, .. }) =
            gradient("linear-gradient(to right in oklab, rgb(255, 0, 0) 0%, rgb(0, 0, 255) 100%)", 200.0, 100.0)
        else {
            panic!()
        };
        assert_eq!(stops.len(), 2);
        assert!((handles[0].x - 0.0).abs() < 1e-9 && (handles[1].x - 1.0).abs() < 1e-9);
        assert!((handles[0].y - 0.5).abs() < 1e-9);
        let Some(Paint::Gradient { stops, .. }) =
            gradient("linear-gradient(rgb(0, 0, 0), rgb(255, 0, 0), rgb(255, 255, 255))", 10.0, 10.0)
        else {
            panic!()
        };
        assert_eq!(stops[1].position, 0.5);
        assert_eq!(
            backgrounds("url(\"http://x/a.png\"), linear-gradient(rgb(255, 0, 0), rgb(0, 0, 255))", 1.0, 1.0).len(),
            2
        );
    }
}
