//! Semantic HTML elements and inline SVG shared by all web targets.

use super::{Flavor, band, color_value, image_src, len_value, top_color};
use crate::Options;
use crate::ir::*;
use crate::names::{num, num_prec};

/// The element a node renders as.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Element {
    pub tag: &'static str,
    /// Attributes besides the class, in order. Values are unescaped.
    pub attrs: Vec<(&'static str, String)>,
    /// Inside the element, descendants must be phrasing content (`span`s).
    pub phrasing: bool,
}

/// Pick the tag and attributes of `n`. `inline` = inside phrasing content.
pub(crate) fn element(n: &IrNode, inline: bool, opts: &Options) -> Element {
    let sem = n.semantics.clone().unwrap_or_default();
    let mut attrs: Vec<(&'static str, String)> = Vec::new();
    let block = if inline { "span" } else { "div" };
    let mut phrasing = false;
    let mut label_attr = true;
    let tag: &'static str = match (n.kind, sem.role) {
        (IrKind::Vector, _) => {
            label_attr = false;
            "svg"
        }
        // A stroke drawn over the image needs an element that holds it: the picture is its background.
        (IrKind::Image, _) if super::overlay::overlaid(n) => {
            if sem.label.is_some() && sem.role != Some(IrRole::Image) {
                attrs.push(("role", "img".into()));
            }
            block
        }
        (IrKind::Image, _) => {
            label_attr = false;
            if let Some(img) = &n.image {
                attrs.push(("src", image_src(&img.hash, opts)));
            }
            attrs.push(("alt", sem.label.clone().unwrap_or_default()));
            "img"
        }
        (_, Some(IrRole::Button)) if !inline => {
            attrs.push(("type", "button".into()));
            phrasing = true;
            "button"
        }
        (_, Some(IrRole::Link)) if !inline => {
            attrs.push(("href", "#".into()));
            phrasing = true;
            "a"
        }
        (_, Some(IrRole::Heading)) if !inline => {
            phrasing = true;
            match sem.level.unwrap_or(2).clamp(1, 6) {
                1 => "h1",
                2 => "h2",
                3 => "h3",
                4 => "h4",
                5 => "h5",
                _ => "h6",
            }
        }
        (_, Some(IrRole::Navigation)) if !inline => "nav",
        (_, Some(IrRole::Header)) if !inline => "header",
        (_, Some(IrRole::Footer)) if !inline => "footer",
        (_, Some(IrRole::Main)) if !inline => "main",
        (_, Some(IrRole::Section)) if !inline => "section",
        (IrKind::Text, _) if !inline => {
            phrasing = true;
            "p"
        }
        _ => block,
    };
    match sem.role {
        Some(IrRole::Image) if tag != "img" && tag != "svg" => attrs.push(("role", "img".into())),
        Some(IrRole::TextField) => attrs.push(("role", "textbox".into())),
        Some(IrRole::List) => attrs.push(("role", "list".into())),
        Some(IrRole::ListItem) => attrs.push(("role", "listitem".into())),
        Some(IrRole::Button) if tag != "button" => attrs.push(("role", "button".into())),
        Some(IrRole::Link) if tag != "a" => attrs.push(("role", "link".into())),
        Some(IrRole::Heading) if !tag.starts_with('h') || tag.len() != 2 => {
            attrs.push(("role", "heading".into()));
            attrs.push(("aria-level", sem.level.unwrap_or(2).clamp(1, 6).to_string()));
        }
        // Widgets drawn from layers: the role, the state ARIA requires (as designed: off, at
        // the start), and a tab stop.
        Some(r @ (IrRole::Checkbox | IrRole::Radio | IrRole::Switch)) => {
            let role = match r {
                IrRole::Checkbox => "checkbox",
                IrRole::Radio => "radio",
                _ => "switch",
            };
            attrs.push(("role", role.into()));
            attrs.push(("aria-checked", "false".into()));
            attrs.push(("tabindex", "0".into()));
        }
        Some(IrRole::Tab) => {
            attrs.push(("role", "tab".into()));
            attrs.push(("aria-selected", "false".into()));
            attrs.push(("tabindex", "0".into()));
        }
        Some(IrRole::MenuItem) => {
            attrs.push(("role", "menuitem".into()));
            attrs.push(("tabindex", "-1".into()));
        }
        Some(IrRole::Slider) => {
            attrs.push(("role", "slider".into()));
            attrs.push(("aria-valuenow", "0".into()));
            attrs.push(("tabindex", "0".into()));
        }
        Some(IrRole::Dialog) => attrs.push(("role", "dialog".into())),
        Some(IrRole::Presentation) if tag != "svg" => {
            label_attr = false;
            attrs.push(("aria-hidden", "true".into()));
        }
        _ => {}
    }
    if tag == "svg" {
        match sem.label.as_ref().filter(|_| sem.role != Some(IrRole::Presentation)) {
            Some(l) => {
                attrs.push(("role", "img".into()));
                attrs.push(("aria-label", l.clone()));
            }
            None => attrs.push(("aria-hidden", "true".into())),
        }
    }
    if label_attr && let Some(l) = &sem.label {
        attrs.push(("aria-label", l.clone()));
    }
    if let Some(d) = n.layout.direction {
        attrs.push(("dir", if d == IrDirection::Rtl { "rtl" } else { "ltr" }.into()));
    }
    if n.kind == IrKind::ComponentRef
        && let Some(c) = &n.component
    {
        attrs.push(("data-component", c.name.clone()));
    }
    if opts.node_ids {
        attrs.push(("data-node-id", n.source.to_string()));
    }
    Element { tag, attrs, phrasing: phrasing || inline }
}

/// The `viewBox` of a vector's `<svg>`: the size its paths were drawn for, and for a line the
/// band its stroke covers (`None`: no geometry).
pub(crate) fn view_box(n: &IrNode) -> Option<String> {
    let v = n.vector.as_ref()?;
    let (bx, by) = band(n);
    let (w, h) = (v.width.max(bx), v.height.max(by));
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    let (x, y) = (if v.width > 0.0 { 0.0 } else { -bx / 2.0 }, if v.height > 0.0 { 0.0 } else { -by / 2.0 });
    Some(format!("{} {} {} {}", num(x), num(y), num(w), num(h)))
}

/// An SVG element: attributes in order (fill / stroke presentation attributes, or a `style`
/// declaration list when a value is a token, since `var()` is not valid in attributes), and the
/// elements inside it.
#[derive(Clone)]
pub(crate) struct SvgShape {
    pub tag: &'static str,
    pub attrs: Vec<(&'static str, String)>,
    pub style: Vec<(&'static str, String)>,
    pub children: Vec<SvgShape>,
}

impl SvgShape {
    pub(crate) fn new(tag: &'static str, attrs: Vec<(&'static str, String)>) -> Self {
        SvgShape { tag, attrs, style: Vec::new(), children: Vec::new() }
    }
    fn path(d: &str, attrs: Vec<(&'static str, String)>, style: Vec<(&'static str, String)>) -> Self {
        let mut all = vec![("d", d.to_string())];
        all.extend(attrs);
        SvgShape { style, ..SvgShape::new("path", all) }
    }
    pub(crate) fn with(mut self, children: Vec<SvgShape>) -> Self {
        self.children = children;
        self
    }
}

/// A stroke's presentation: its top paint (a token's in `style`), its width × `k`, join, cap
/// and dashes. `None` when no paint shows.
pub(super) type Presentation = (Vec<(&'static str, String)>, Vec<(&'static str, String)>);

pub(super) fn stroke_presentation(
    s: &IrStroke,
    k: f64,
    flavor: Flavor,
    notes: &mut Vec<String>,
) -> Option<Presentation> {
    let c = top_color(&s.paints, flavor, "stroke", notes)?;
    let (mut attrs, mut style) = (Vec::new(), Vec::new());
    if c.starts_with("var(") {
        style.push(("stroke", c));
    } else {
        attrs.push(("stroke", c));
    }
    match &s.weight {
        StyleValue::Raw { value } => attrs.push(("stroke-width", num(*value * k))),
        w if k == 1.0 => style.push(("stroke-width", len_value(w, flavor))),
        w => style.push(("stroke-width", format!("calc({} * {})", len_value(w, flavor), num(k)))),
    }
    match s.join {
        IrStrokeJoin::Miter => {}
        IrStrokeJoin::Round => attrs.push(("stroke-linejoin", "round".into())),
        IrStrokeJoin::Bevel => attrs.push(("stroke-linejoin", "bevel".into())),
    }
    match s.cap {
        IrStrokeCap::None => {}
        IrStrokeCap::Round => attrs.push(("stroke-linecap", "round".into())),
        IrStrokeCap::Square => attrs.push(("stroke-linecap", "square".into())),
    }
    if !s.dashes.is_empty() {
        attrs.push(("stroke-dasharray", s.dashes.iter().map(|d| num(*d)).collect::<Vec<_>>().join(" ")));
    }
    Some((attrs, style))
}

/// The paths of a vector node (fill and stroke share one path when they are the same).
pub(crate) fn svg_paths(n: &IrNode, flavor: Flavor, notes: &mut Vec<String>) -> (Vec<SvgShape>, Vec<String>) {
    let mut defs: Vec<String> = Vec::new();
    let Some(v) = &n.vector else { return (Vec::new(), defs) };
    let mut fill_attrs: Vec<(&'static str, String)> = Vec::new();
    let mut fill_style: Vec<(&'static str, String)> = Vec::new();
    let fill = v.fill_path.as_ref().and_then(|_| n.style.fills.last());
    match fill {
        Some(IrPaint::Solid { color }) => match color {
            StyleValue::Raw { value } => {
                let [r, g, b, a] = crate::names::rgba8(*value);
                fill_attrs.push(("fill", format!("#{r:02X}{g:02X}{b:02X}")));
                if a != 255 {
                    fill_attrs.push(("fill-opacity", crate::names::alpha(*value)));
                }
            }
            StyleValue::Token { .. } => fill_style.push(("fill", color_value(color, flavor))),
        },
        Some(IrPaint::Gradient { kind, start, end, width, stops }) => {
            let id = format!("fill-{}-{}", n.source.session, n.source.counter);
            defs.push(svg_gradient(&id, *kind, *start, *end, *width, stops, notes));
            fill_attrs.push(("fill", format!("url(#{id})")));
        }
        Some(IrPaint::Image { .. }) => {
            notes.push("Image fills on vectors are not exported.".into());
            fill_attrs.push(("fill", "none".into()));
        }
        None => fill_attrs.push(("fill", "none".into())),
    }
    if n.style.fills.len() > 1 {
        notes.push("Only the top fill of a vector is exported.".into());
    }
    if v.fill_rule == IrFillRule::Evenodd && fill.is_some() {
        fill_attrs.push(("fill-rule", "evenodd".into()));
    }
    let mut stroke_attrs: Vec<(&'static str, String)> = Vec::new();
    let mut stroke_style: Vec<(&'static str, String)> = Vec::new();
    // Inside / outside strokes (vangogh-render `stroke_shape`): a double-width stroke, clipped to
    // the fill area or masked to everything outside it. Without an area they are centred.
    let aligned = n
        .style
        .stroke
        .as_ref()
        .map(|s| s.align)
        .filter(|a| *a != IrStrokeAlign::Center && v.source != IrVectorSource::Line)
        .and_then(|a| Some((a, v.fill_path.as_ref()?)));
    let mut caps: Vec<SvgShape> = Vec::new();
    if let (Some(s), Some(_)) = (&n.style.stroke, &v.stroke_path) {
        let k = if aligned.is_some() { 2.0 } else { 1.0 };
        if let Some((attrs, style)) = stroke_presentation(s, k, flavor, notes) {
            let color_attr = attrs.iter().find(|(k, _)| *k == "stroke").cloned();
            let color_style = style.iter().find(|(k, _)| *k == "stroke").cloned();
            let c = color_attr.as_ref().or(color_style.as_ref()).map(|(_, c)| c.clone()).unwrap_or_default();
            stroke_attrs = attrs;
            stroke_style = style;
            // End caps: filled with the stroke's color, or (line arrows) stroked round.
            for cap in &v.caps {
                let mut attrs = Vec::new();
                let mut style = Vec::new();
                if cap.filled {
                    match &color_style {
                        Some((_, c)) => style.push(("fill", c.clone())),
                        None => attrs.push(("fill", c.clone())),
                    }
                } else {
                    attrs.push(("fill", "none".to_string()));
                    attrs.extend(color_attr.clone());
                    style.extend(color_style.clone());
                    match &s.weight {
                        StyleValue::Raw { value } => attrs.push(("stroke-width", num(*value))),
                        w => style.push(("stroke-width", len_value(w, flavor))),
                    }
                    attrs.push(("stroke-linecap", "round".into()));
                    attrs.push(("stroke-linejoin", "round".into()));
                }
                caps.push(SvgShape::path(&cap.path, attrs, style));
            }
        }
    }
    if let Some((align, area)) = aligned.filter(|_| !stroke_attrs.is_empty() || !stroke_style.is_empty()) {
        let id = format!(
            "{}-{}-{}",
            if align == IrStrokeAlign::Inside { "sc" } else { "sm" },
            n.source.session,
            n.source.counter
        );
        let rule = if v.fill_rule == IrFillRule::Evenodd { " clip-rule=\"evenodd\" fill-rule=\"evenodd\"" } else { "" };
        defs.push(if align == IrStrokeAlign::Inside {
            format!("<clipPath id=\"{id}\"><path d=\"{area}\"{rule} /></clipPath>")
        } else {
            format!(
                "<mask id=\"{id}\" maskUnits=\"userSpaceOnUse\" x=\"-10000\" y=\"-10000\" width=\"20000\" height=\"20000\"><rect x=\"-10000\" y=\"-10000\" width=\"20000\" height=\"20000\" fill=\"#fff\" /><path d=\"{area}\"{rule} fill=\"#000\" /></mask>"
            )
        });
        stroke_attrs.push(if align == IrStrokeAlign::Inside {
            ("clip-path", format!("url(#{id})"))
        } else {
            ("mask", format!("url(#{id})"))
        });
    }
    let mut out = Vec::new();
    match (&v.fill_path, &v.stroke_path) {
        (Some(f), Some(s)) if f == s && aligned.is_none() => {
            let mut attrs = fill_attrs;
            attrs.extend(stroke_attrs);
            let mut style = fill_style;
            style.extend(stroke_style);
            out.push(SvgShape::path(f, attrs, style));
        }
        (f, s) => {
            if let Some(f) = f.as_ref().filter(|_| fill.is_some()) {
                out.push(SvgShape::path(f, fill_attrs, fill_style));
            }
            if let Some(s) = s.as_ref().filter(|_| !stroke_attrs.is_empty() || !stroke_style.is_empty()) {
                let mut attrs = vec![("fill", "none".to_string())];
                attrs.extend(stroke_attrs);
                out.push(SvgShape::path(s, attrs, stroke_style));
            }
        }
    }
    out.extend(caps);
    if out.is_empty() {
        return (out, defs);
    }
    let size = (v.width, v.height);
    let reach = n.style.stroke.as_ref().map_or(0.0, |s| s.weight.value() * 2.0);
    let tag = |what: &str| format!("{what}-{}-{}", n.source.session, n.source.counter);
    // Drop shadows under the vector, each cast from what it draws (a copy, under a filter that
    // keeps only the shadow), cut out by its filled outline unless shown behind it.
    let mut under = Vec::new();
    let mut cut = None;
    for (i, e) in n.style.effects.iter().filter(|e| matches!(e, IrEffect::DropShadow { .. })).enumerate() {
        let id = tag(&format!("ds{i}"));
        let filled = fill.is_some().then_some(v.fill_path.as_deref()).flatten();
        let IrEffect::DropShadow { behind, .. } = e else { continue };
        defs.push(drop_shadow_filter(&id, e, size, reach, !behind && filled.is_none()));
        let mut attrs = vec![("filter", format!("url(#{id})"))];
        if let Some(area) = filled.filter(|_| !behind) {
            let cid = cut.get_or_insert_with(|| {
                let cid = tag("dc");
                defs.push(cut_out_mask(&cid, area, v.fill_rule));
                cid
            });
            attrs.push(("mask", format!("url(#{cid})")));
        }
        under.push(SvgShape::new("g", attrs).with(out.clone()));
    }
    // Inner shadows over everything it draws.
    let inner: Vec<&IrEffect> = n.style.effects.iter().filter(|e| matches!(e, IrEffect::InnerShadow { .. })).collect();
    if !inner.is_empty() {
        let id = tag("is");
        defs.push(inner_shadow_filter(&id, &inner, size, reach));
        out = vec![SvgShape::new("g", vec![("filter", format!("url(#{id})"))]).with(out)];
    }
    under.extend(out);
    (under, defs)
}

/// How far past what it is cast from a shadow may paint.
fn shadow_pad(x: f64, y: f64, blur: f64, spread: f64) -> f64 {
    x.abs().max(y.abs()) + 1.5 * blur + spread.abs() + 2.0
}

/// The region of a filter over a drawing of `size` that paints up to `pad` past it.
fn filter_region(size: (f64, f64), pad: f64) -> String {
    let p = pad.ceil();
    format!(
        "x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" filterUnits=\"userSpaceOnUse\" color-interpolation-filters=\"sRGB\"",
        num(-p),
        num(-p),
        num(size.0 + 2.0 * p),
        num(size.1 + 2.0 * p)
    )
}

/// An SVG filter drawing only a drop shadow as the canvas casts it (vangogh-render
/// `image_filter`): what the layer draws, spread, blurred, offset and colored; `cut`: left out
/// where the layer draws (a layer that fills nothing), else [`cut_out_mask`] cuts it.
fn drop_shadow_filter(id: &str, e: &IrEffect, size: (f64, f64), reach: f64, cut: bool) -> String {
    let IrEffect::DropShadow { color, x, y, blur, spread, .. } = e else { return String::new() };
    let mut prims = String::new();
    let mut src = "SourceAlpha";
    if *spread != 0.0 {
        let op = if *spread > 0.0 { "dilate" } else { "erode" };
        prims.push_str(&format!(
            "<feMorphology in=\"SourceAlpha\" operator=\"{op}\" radius=\"{}\" result=\"m\" />",
            num(spread.abs())
        ));
        src = "m";
    }
    prims.push_str(&format!("<feGaussianBlur in=\"{src}\" stdDeviation=\"{}\" result=\"b\" />", num(blur / 2.0)));
    prims.push_str(&format!("<feOffset in=\"b\" dx=\"{}\" dy=\"{}\" result=\"o\" />", num(*x), num(*y)));
    let [cr, cg, cb, _] = crate::names::rgba8(color.value());
    prims.push_str(&format!(
        "<feFlood flood-color=\"#{cr:02X}{cg:02X}{cb:02X}\" flood-opacity=\"{}\" result=\"c\" />",
        crate::names::alpha(color.value())
    ));
    prims.push_str("<feComposite in=\"c\" in2=\"o\" operator=\"in\" result=\"s\" />");
    if cut {
        prims.push_str("<feComposite in=\"s\" in2=\"SourceAlpha\" operator=\"out\" />");
    }
    format!("<filter id=\"{id}\" {}>{prims}</filter>", filter_region(size, shadow_pad(*x, *y, *blur, *spread) + reach))
}

/// A mask leaving out the filled outline `area`, drawn smooth: what cuts a drop shadow out under
/// its layer on the canvas (whatever its paints' opacity).
fn cut_out_mask(id: &str, area: &str, rule: IrFillRule) -> String {
    let rule = if rule == IrFillRule::Evenodd { " fill-rule=\"evenodd\"" } else { "" };
    format!(
        "<mask id=\"{id}\" maskUnits=\"userSpaceOnUse\" x=\"-10000\" y=\"-10000\" width=\"20000\" height=\"20000\"><rect x=\"-10000\" y=\"-10000\" width=\"20000\" height=\"20000\" fill=\"#fff\" /><path d=\"{area}\"{rule} fill=\"#000\" /></mask>"
    )
}

/// An SVG filter drawing inner shadows as the canvas does (vangogh-render `image_filter`, the SVG
/// export's `effectFilter`): everything outside what the layer draws, spread, blurred, offset,
/// colored and kept inside it, over it. `size`: the drawing's; `reach`: how far it draws past it.
fn inner_shadow_filter(id: &str, shadows: &[&IrEffect], size: (f64, f64), reach: f64) -> String {
    let mut prims = String::new();
    let mut merge = String::from("<feMergeNode in=\"SourceGraphic\" />");
    let mut pad: f64 = 0.0;
    for (i, e) in shadows.iter().enumerate() {
        let IrEffect::InnerShadow { color, x, y, blur, spread } = e else { continue };
        pad = pad.max(shadow_pad(*x, *y, *blur, *spread));
        let r = format!("is{i}");
        prims.push_str(&format!("<feFlood flood-color=\"#000\" result=\"{r}f\" />"));
        prims.push_str(&format!("<feComposite in=\"{r}f\" in2=\"SourceAlpha\" operator=\"out\" result=\"{r}i\" />"));
        let mut src = format!("{r}i");
        if *spread != 0.0 {
            let op = if *spread > 0.0 { "dilate" } else { "erode" };
            prims.push_str(&format!(
                "<feMorphology in=\"{src}\" operator=\"{op}\" radius=\"{}\" result=\"{r}m\" />",
                num(spread.abs())
            ));
            src = format!("{r}m");
        }
        prims
            .push_str(&format!("<feGaussianBlur in=\"{src}\" stdDeviation=\"{}\" result=\"{r}b\" />", num(blur / 2.0)));
        prims.push_str(&format!("<feOffset in=\"{r}b\" dx=\"{}\" dy=\"{}\" result=\"{r}o\" />", num(*x), num(*y)));
        let [cr, cg, cb, _] = crate::names::rgba8(color.value());
        prims.push_str(&format!(
            "<feFlood flood-color=\"#{cr:02X}{cg:02X}{cb:02X}\" flood-opacity=\"{}\" result=\"{r}c\" />",
            crate::names::alpha(color.value())
        ));
        prims.push_str(&format!("<feComposite in=\"{r}c\" in2=\"{r}o\" operator=\"in\" result=\"{r}s\" />"));
        prims.push_str(&format!("<feComposite in=\"{r}s\" in2=\"SourceAlpha\" operator=\"in\" result=\"{r}\" />"));
        merge.push_str(&format!("<feMergeNode in=\"{r}\" />"));
    }
    format!("<filter id=\"{id}\" {}>{prims}<feMerge>{merge}</feMerge></filter>", filter_region(size, pad + reach))
}

/// An SVG `<linearGradient>` / `<radialGradient>` definition (user-space pixels).
pub(super) fn svg_gradient(
    id: &str,
    kind: IrGradientKind,
    start: IrPoint,
    end: IrPoint,
    width: IrPoint,
    stops: &[IrStop],
    notes: &mut Vec<String>,
) -> String {
    let stop_els: String = stops
        .iter()
        .map(|s| {
            let [r, g, b, a] = crate::names::rgba8(s.color);
            let op =
                if a == 255 { String::new() } else { format!(" stop-opacity=\"{}\"", crate::names::alpha(s.color)) };
            format!("<stop offset=\"{}\" stop-color=\"#{r:02X}{g:02X}{b:02X}\"{op} />", num(s.position))
        })
        .collect();
    match kind {
        IrGradientKind::Linear => format!(
            "<linearGradient id=\"{id}\" gradientUnits=\"userSpaceOnUse\" x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\">{stop_els}</linearGradient>",
            num(start.x),
            num(start.y),
            num(end.x),
            num(end.y)
        ),
        _ => {
            if kind != IrGradientKind::Radial {
                notes.push("Angular and diamond gradients on vectors are approximated by radial gradients.".into());
            }
            // The unit circle mapped onto the gradient's axes: exact for any ellipse and rotation.
            let m = [end.x - start.x, end.y - start.y, width.x - start.x, width.y - start.y, start.x, start.y];
            format!(
                "<radialGradient id=\"{id}\" gradientUnits=\"userSpaceOnUse\" cx=\"0\" cy=\"0\" r=\"1\" gradientTransform=\"matrix({})\">{stop_els}</radialGradient>",
                m.iter().map(|v| num_prec(*v, 3)).collect::<Vec<_>>().join(" ")
            )
        }
    }
}
