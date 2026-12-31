use super::*;

fn paints(a: &Attrs, name: &str) -> Result<Option<Vec<Paint>>, CommandError> {
    let Some(v) = a.str(name)? else { return Ok(None) };
    let pos = a.pos_of(name);
    // Several paints are space-separated, bottom to top; gradients and images are CSS-like.
    vangogh_schema::parse_paints_css(&v).map(Some).map_err(|e| err(pos, format!("{name}: {e}")))
}

/// Common attributes are applied identically to a fresh node or a copy of an existing one.
pub(super) fn common(a: &Attrs, n: &mut Node) -> Result<(), CommandError> {
    assign(&mut n.name, a.str("name")?);
    let (x, y) = (a.num("x")?, a.num("y")?);
    let rot = a.num("rotation")?;
    if x.is_some() || y.is_some() || rot.is_some() {
        let t = n.transform;
        let (ex, ey) = (x.map_or(t.e, |x| echoed(x, t.e)), y.map_or(t.f, |y| echoed(y, t.f)));
        // Screen space is y-down: counter-clockwise is a negative angle. Only the angle is
        // replaced (the outline writes -atan2(b, a) to 0.01°): scale and flips stay, so an
        // echoed outline changes nothing (H1 R14).
        let linear = match rot {
            Some(deg) => {
                let off = (deg + t.rotation().to_degrees() + 180.0).rem_euclid(360.0) - 180.0;
                if off.abs() < 0.006 {
                    t
                } else {
                    Affine::rotate(-deg.to_radians()).mul(&Affine::rotate(-t.rotation())).mul(&t)
                }
            }
            None => t,
        };
        n.transform = Affine { e: ex, f: ey, ..linear };
    }
    let (w, h) = (a.dim("w")?.0, a.dim("h")?.0);
    if let Some(w) = w {
        n.size.w = echoed(w, n.size.w);
    }
    if let Some(h) = h {
        n.size.h = echoed(h, n.size.h);
    }
    if w.is_some() || h.is_some() {
        check_size(n.size.w, n.size.h).map_err(|e| err(a.el.pos, e.message))?;
    }
    // The outline writes visible paints only: the same ones keep the hidden ones (H1 R22).
    if let Some(f) =
        paints(a, "fill")?.filter(|f| vangogh_schema::paints_css(f) != vangogh_schema::paints_css(&n.fills))
    {
        n.fills = f;
    }
    if let Some(s) =
        paints(a, "stroke")?.filter(|s| vangogh_schema::paints_css(s) != vangogh_schema::paints_css(&n.strokes))
    {
        if !s.is_empty() && n.stroke_weight == 0.0 {
            n.stroke_weight = 1.0;
        }
        n.strokes = s;
    }
    if let Some(sw) = a.num("strokeWeight")? {
        if sw < 0.0 {
            return Err(err(a.pos_of("strokeWeight"), "strokeWeight can't be negative"));
        }
        n.stroke_weight = sw;
    }
    if let Some(r) = a.num("radius")? {
        if r < 0.0 {
            return Err(err(a.pos_of("radius"), "radius can't be negative"));
        }
        n.corner_radius = r;
    }
    if let Some(o) = a.num("opacity")? {
        if !(0.0..=1.0).contains(&o) {
            return Err(err(a.pos_of("opacity"), "opacity is between 0 and 1"));
        }
        n.opacity = o as f32;
    }
    effects(a, n)?;
    stroke_style(a, n)?;
    if let Some(b) = a.str("blend")? {
        let mode: BlendMode = serde_json::from_value(serde_json::Value::String(b.clone())).map_err(|_| {
            err(
                a.pos_of("blend"),
                format!("unknown blend mode {b:?} (normal, multiply, screen, overlay, darken, lighten, …)"),
            )
        })?;
        n.blend_mode = (mode != BlendMode::Normal).then_some(mode);
    }
    if let Some(h) = a.flag("hidden")? {
        n.visible = !h;
    }
    assign(&mut n.locked, a.flag("locked")?);
    if let Some((_, v, pos)) = a.get("mask") {
        n.mask = match v {
            Value::Flag => Some(vangogh_schema::MaskType::Alpha),
            Value::Str(s) => match s.as_str() {
                "alpha" | "true" => Some(vangogh_schema::MaskType::Alpha),
                "vector" => Some(vangogh_schema::MaskType::Vector),
                "luminance" => Some(vangogh_schema::MaskType::Luminance),
                "none" | "false" => None,
                other => {
                    return Err(err(*pos, format!("mask is alpha, vector, luminance or none (not {other:?})")));
                }
            },
            Value::Num(_) => return Err(err(*pos, "mask is alpha, vector, luminance or none")),
        };
    }
    assign(&mut n.clips_content, a.flag("clip")?);
    Ok(())
}

pub(super) fn text_data(a: &Attrs, mut t: TextData, content: Option<&str>) -> Result<TextData, CommandError> {
    assign(&mut t.font_family, a.str("font")?);
    assign(&mut t.font_size, a.num("size")?);
    if let Some(w) = a.num("weight")? {
        t.font_weight = w.round().clamp(1.0, 1000.0) as u16;
    }
    assign(&mut t.italic, a.flag("italic")?);
    if let Some(lh) = a.length("lineHeight", true)? {
        // 0 or "auto" = Auto.
        t.line_height = lh.filter(|l| l.value() > 0.0);
    }
    if let Some(ls) = a.length("letterSpacing", false)? {
        t.letter_spacing = ls.unwrap_or_default();
    }
    assign(&mut t.align, a.keyword("align", "left, center, right or justify")?);
    if let Some(v) = a.str("alignV")? {
        t.align_v = match v.as_str() {
            "top" => TextAlignV::Top,
            "middle" | "center" => TextAlignV::Middle,
            "bottom" => TextAlignV::Bottom,
            other => return Err(err(a.pos_of("alignV"), format!("alignV is top, middle or bottom (not {other:?})"))),
        };
    }
    assign(&mut t.resize, a.keyword("resize", "autoWidth, autoHeight or fixed")?);
    assign(&mut t.decoration, a.parsed("decoration", text_markup::parse_decoration)?);
    assign(&mut t.case, a.parsed("case", text_markup::parse_case)?);
    assign(&mut t.paragraph_spacing, a.num("paragraphSpacing")?);
    assign(&mut t.paragraph_indent, a.num("paragraphIndent")?);
    assign(&mut t.truncate, a.flag("truncate")?);
    if let Some(v) = a.num("maxLines")? {
        t.max_lines = (v >= 1.0).then_some(v.round() as u32);
    }
    if let Some(f) = a.parsed("features", text_markup::parse_features)? {
        t.features = (!f.is_empty()).then_some(f);
    }
    assign(&mut t.decoration_style, a.parsed("decorationStyle", text_markup::parse_decoration_style)?);
    assign(&mut t.decoration_offset, a.parsed("decorationOffset", str::parse)?.map(Some));
    assign(&mut t.decoration_thickness, a.parsed("decorationThickness", str::parse)?.map(Some));
    if let Some(f) = a.parsed("variations", text_markup::parse_variations)? {
        t.variations = (!f.is_empty()).then_some(f);
    }
    assign(&mut t.vertical_trim, a.parsed("verticalTrim", text_markup::parse_vertical_trim)?);
    if let Some(c) = content {
        let rich = text_markup::parse(c).map_err(|e| err(a.el.pos, format!("in <Text>: {e}")))?;
        text_markup::apply(&mut t, rich).map_err(|e| err(a.el.pos, format!("in <Text>: {e}")))?;
    }
    t.validate().map_err(|e| err(a.el.pos, e))?;
    Ok(t)
}

/// `shadow`, `innerShadow` ("x y blur spread #RRGGBBAA", several separated by commas), `blur`
/// and `bgBlur` (px). Each replaces only effects of its own kind; "none" removes them.
fn effects(a: &Attrs, n: &mut Node) -> Result<(), CommandError> {
    let mut list = n.effects.clone().unwrap_or_default();
    let mut touched = false;
    for (attr, kind) in [("shadow", 0), ("innerShadow", 1)] {
        let Some(v) = a.str(attr)? else { continue };
        touched = true;
        let pos = a.pos_of(attr);
        list.retain(|e| !matches!((kind, e), (0, Effect::DropShadow { .. }) | (1, Effect::InnerShadow { .. })));
        if v.trim().is_empty() || v.trim() == "none" {
            continue;
        }
        for part in v.split(',') {
            let mut f: Vec<&str> = part.split_whitespace().collect();
            // "… behind": Figma's "Show behind transparent areas" (drop shadows).
            let behind = kind == 0 && f.last() == Some(&"behind");
            if behind {
                f.pop();
            }
            let bad = || {
                err(pos, format!("{attr}=\"{part}\": use \"x y blur spread #RRGGBBAA\" (e.g. \"0 4 12 0 #00000033\")"))
            };
            if f.len() != 5 {
                return Err(bad());
            }
            let num = |s: &str| s.parse::<f64>().map_err(|_| bad());
            let color = vangogh_schema::Color::from_hex(f[4]).ok_or_else(bad)?;
            let (x, y, blur, spread) = (num(f[0])?, num(f[1])?, num(f[2])?, num(f[3])?);
            list.push(if kind == 0 {
                Effect::DropShadow {
                    color,
                    x,
                    y,
                    blur,
                    spread,
                    visible: true,
                    show_shadow_behind_node: behind.then_some(true),
                }
            } else {
                Effect::InnerShadow { color, x, y, blur, spread, visible: true }
            });
        }
    }
    for (attr, layer) in [("blur", true), ("bgBlur", false)] {
        let Some(b) = a.num(attr)? else { continue };
        touched = true;
        list.retain(|e| {
            !matches!((layer, e), (true, Effect::LayerBlur { .. }) | (false, Effect::BackgroundBlur { .. }))
        });
        if b > 0.0 {
            list.push(if layer {
                Effect::LayerBlur { blur: b, visible: true }
            } else {
                Effect::BackgroundBlur { blur: b, visible: true }
            });
        }
    }
    // The outline writes visible effects only: the same ones keep the hidden ones (H1 R22).
    let visible = |l: &[Effect]| l.iter().filter(|e| e.visible()).cloned().collect::<Vec<_>>();
    if !touched || visible(&list) == visible(n.effects.as_deref().unwrap_or_default()) {
        return Ok(());
    }
    if let Some(p) = list.iter().find_map(Effect::problem) {
        return Err(err(a.el.pos, p));
    }
    n.effects = (!list.is_empty()).then_some(list);
    Ok(())
}

/// `strokeAlign`, `strokeWeights` ("top right bottom left"), `dash` ("4 2"), `join`, `cap`.
fn stroke_style(a: &Attrs, n: &mut Node) -> Result<(), CommandError> {
    let keys = ["strokeAlign", "strokeWeights", "dash", "join", "cap"];
    if !keys.iter().any(|k| a.has(k)) {
        return Ok(());
    }
    let mut st = n.stroke_style.clone().unwrap_or_default();
    assign(&mut st.align, a.keyword("strokeAlign", "inside|center|outside")?.map(Some));
    assign(&mut st.join, a.keyword("join", "miter|round|bevel")?);
    assign(&mut st.cap, a.keyword("cap", "none|round|square")?);
    if let Some(d) = a.str("dash")? {
        let pos = a.pos_of("dash");
        st.dashes = if d.trim().is_empty() || d.trim() == "none" {
            vec![]
        } else {
            d.split_whitespace()
                .map(|v| v.parse::<f64>().ok().filter(|v| v.is_finite() && (0.0..=1000.0).contains(v)))
                .collect::<Option<Vec<_>>>()
                .filter(|v| v.len() <= 8 && v.iter().any(|x| *x > 0.0))
                .ok_or_else(|| err(pos, "dash is dash and gap lengths in px, e.g. \"4 2\""))?
        };
    }
    if let Some(v) = a.str("strokeWeights")? {
        let pos = a.pos_of("strokeWeights");
        let w: Vec<f64> = v
            .split_whitespace()
            .map(|x| x.parse::<f64>().ok().filter(|x| x.is_finite() && (0.0..=1000.0).contains(x)))
            .collect::<Option<Vec<_>>>()
            .filter(|w| w.len() == 4)
            .ok_or_else(|| err(pos, "strokeWeights is \"top right bottom left\" in px, e.g. \"0 0 1 0\""))?;
        if !n.kind.is_rect_like() {
            return Err(err(pos, "strokeWeights is only for rectangles, frames and screens"));
        }
        stroke_weights(&mut st, &mut n.stroke_weight, &w);
    }
    n.stroke_style = compact_stroke(n.kind, st);
    Ok(())
}
