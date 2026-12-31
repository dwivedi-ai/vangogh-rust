//! Masks on the web. A mask layer isn't drawn; the layers above it (up to the next mask) show
//! through it as one picture, as the canvas draws them: out of an auto layout they are held by a
//! box over the parent that takes the mask as a CSS `mask-image` ([`group_rule`]); in an auto
//! layout, which a box would break, each of them takes it ([`declarations`]). The mask is an SVG of
//! its shape and paint, placed in the masked box's own coordinates (so rotated layers and rotated
//! masks line up). Painting outside the box (shadows, overflowing content) is masked too.
//!
//! A mask shows its opacity (alpha), its outline (vector) or its brightness (luminance), as the
//! canvas does (vangogh-render `draw_mask`).

use vangogh_geometry::{Affine, Vec2};

use super::Rule;
use super::elements::svg_gradient;
use crate::ir::*;
use crate::names::{num, num_prec, px, rgba8};

/// Where a layer sits in its parent: translate · rotate · skew · mirror, about its top-left corner.
fn placement(n: &IrNode) -> Affine {
    let b = n.layout.bounds;
    let skew = Affine { a: 1.0, b: 0.0, c: n.layout.skew.to_radians().tan(), d: 1.0, e: 0.0, f: 0.0 };
    let mut t = Affine::translate(b.x, b.y).mul(&Affine::rotate(n.layout.rotation.to_radians())).mul(&skew);
    if n.layout.flip_x {
        t = t.mul(&Affine::scale(-1.0, 1.0));
    }
    t
}

/// SVG paint attributes of the mask's top fill (`fill='…'`, its opacity), and a gradient definition.
fn fill(m: &IrNode, kind: IrMaskKind, id: &str, notes: &mut Vec<String>) -> (String, String) {
    if kind == IrMaskKind::Vector {
        return ("fill='#000'".into(), String::new());
    }
    // The canvas masks with all the mask layer draws; here it is its fill.
    let lost: Vec<&str> = [
        (m.style.effects.iter().any(|e| matches!(e, IrEffect::LayerBlur { .. })), "blur"),
        (m.style.stroke.is_some(), "stroke"),
        (m.style.opacity.as_ref().is_some_and(|o| o.value() < 1.0), "opacity"),
    ]
    .into_iter()
    .filter_map(|(lost, what)| lost.then_some(what))
    .collect();
    if !lost.is_empty() {
        notes.push(format!(
            "The mask is its fill here: its {} {} not exported.",
            lost.join(" and "),
            if lost.len() > 1 { "are" } else { "is" }
        ));
    }
    if m.image.is_some() {
        notes.push("An image mask is exported as its outline: its picture's transparency is not.".into());
        return ("fill='#000'".into(), String::new());
    }
    match m.style.fills.last() {
        Some(IrPaint::Solid { color }) => {
            let c = color.value();
            let [r, g, b, a] = rgba8(c);
            let op = if a == 255 { String::new() } else { format!(" fill-opacity='{}'", num_prec(c.a as f64, 3)) };
            (format!("fill='#{r:02X}{g:02X}{b:02X}'{op}"), String::new())
        }
        Some(IrPaint::Gradient { kind, start, end, width, stops }) => {
            let def = svg_gradient(id, *kind, *start, *end, *width, stops, notes).replace('"', "'");
            (format!("fill='url(#{id})'"), def)
        }
        Some(IrPaint::Image { .. }) => {
            notes.push("An image mask is exported as its outline: its picture's transparency is not.".into());
            ("fill='#000'".into(), String::new())
        }
        None => ("fill='none'".into(), String::new()),
    }
}

/// The mask's outline in its own pixels, as SVG.
fn shape(m: &IrNode, paint: &str, notes: &mut Vec<String>) -> String {
    let b = m.layout.bounds;
    if let Some(v) = &m.vector {
        let d = v.fill_path.as_ref().or(v.stroke_path.as_ref());
        let Some(d) = d else { return String::new() };
        let rule = if v.fill_rule == IrFillRule::Evenodd { " fill-rule='evenodd'" } else { "" };
        // The path was drawn for the designed size; stretch it to the box.
        let (sx, sy) = (
            if v.width > 0.0 { b.width / v.width } else { 1.0 },
            if v.height > 0.0 { b.height / v.height } else { 1.0 },
        );
        let t = if (sx - 1.0).abs() > 1e-9 || (sy - 1.0).abs() > 1e-9 {
            format!(" transform='scale({} {})'", num_prec(sx, 4), num_prec(sy, 4))
        } else {
            String::new()
        };
        return format!("<path d='{d}'{rule}{t} {paint}/>");
    }
    if m.kind == IrKind::Text || !m.children.is_empty() {
        notes.push("This mask is exported as its box: masks are exported from shapes.".into());
    }
    if m.shape == IrShape::Ellipse {
        let (rx, ry) = (b.width / 2.0, b.height / 2.0);
        return format!("<ellipse cx='{}' cy='{}' rx='{}' ry='{}' {paint}/>", num(rx), num(ry), num(rx), num(ry));
    }
    let r = m.style.corner_radius.as_ref().map(|r| r.value()).unwrap_or(0.0);
    let rx = if r > 0.0 { format!(" rx='{}'", num(r)) } else { String::new() };
    format!("<rect width='{}' height='{}'{rx} {paint}/>", num(b.width), num(b.height))
}

/// A data URL as an unquoted CSS `url()`: every character a URL, an unquoted `url()` or a
/// Tailwind class can't hold is escaped (quotes, spaces, parentheses, `_`).
pub(super) fn data_url(svg: &str) -> String {
    let mut out = String::from("url(data:image/svg+xml,");
    for c in svg.chars() {
        match c {
            '%' | '#' | '<' | '>' | '"' | '\'' | ' ' | '(' | ')' | '_' | '\\' => {
                out.push_str(&format!("%{:02X}", c as u32))
            }
            '\n' => {}
            c => out.push(c),
        }
    }
    out.push(')');
    out
}

/// The declarations that show `n` through the mask `m` (a sibling below it).
pub(super) fn declarations(r: &mut Rule, n: &IrNode, m: &IrNode) {
    show_through(r, placement(n), m);
}

/// The box that shows the layers above the mask `m` through it as one picture, out of an auto
/// layout: over the padding box of the parent `p`, where they are placed, letting clicks through
/// to what is below it (its layers take them: [`super::Ctx::in_mask_group`]). `stacked`: the
/// parent's layers have a paint level ([`super::Ctx::z_index`]).
pub(crate) fn group_rule(p: &IrNode, m: &IrNode, stacked: bool) -> Rule {
    let mut r = Rule::default();
    r.add("position", "absolute");
    r.add("inset", "0");
    if stacked {
        r.add_tw("z-index", "0", vec!["z-[0]".into()]);
    }
    r.add("pointer-events", "none");
    let [top, _, _, left] = super::overlay::border(p);
    show_through(&mut r, Affine::translate(left, top), m);
    r
}

/// Show what the box placed at `frame` in the mask's parent draws through the mask `m`.
fn show_through(r: &mut Rule, frame: Affine, m: &IrNode) {
    let kind = m.mask.unwrap_or(IrMaskKind::Alpha);
    let mut notes = Vec::new();
    let id = format!("m{}-{}", m.source.session, m.source.counter);
    let (paint, defs) = fill(m, kind, &id, &mut notes);
    let body = shape(m, &paint, &mut notes);
    // The mask in the box's own coordinates.
    let t = frame.invert().unwrap_or(Affine::IDENTITY).mul(&placement(m));
    let b = m.layout.bounds;
    let corners =
        [(0.0, 0.0), (b.width, 0.0), (0.0, b.height), (b.width, b.height)].map(|(x, y)| t.apply(Vec2::new(x, y)));
    let (x0, x1) = corners.iter().fold((f64::MAX, f64::MIN), |(a, z), p| (a.min(p.x), z.max(p.x)));
    let (y0, y1) = corners.iter().fold((f64::MAX, f64::MIN), |(a, z), p| (a.min(p.y), z.max(p.y)));
    let (w, h) = ((x1 - x0).max(1.0), (y1 - y0).max(1.0));
    let opacity = match (kind, &m.style.opacity) {
        (IrMaskKind::Vector, _) | (_, None) => String::new(),
        (_, Some(o)) => format!(" opacity='{}'", num_prec(o.value(), 3)),
    };
    let m6 = [t.a, t.b, t.c, t.d, t.e, t.f].map(|v| num_prec(v, 4)).join(" ");
    let svg = format!(
        "<svg xmlns='http://www.w3.org/2000/svg' width='{}' height='{}' viewBox='{} {} {} {}'>{}<g transform='matrix({m6})'{opacity}>{body}</g></svg>",
        num(w),
        num(h),
        num(x0),
        num(y0),
        num(w),
        num(h),
        if defs.is_empty() { String::new() } else { format!("<defs>{defs}</defs>") },
    );
    let url = data_url(&svg);
    let tw = vec![format!("[mask-image:{url}]")];
    r.add_tw("mask-image", url, tw);
    let tw = vec!["[mask-repeat:no-repeat]".into()];
    r.add_tw("mask-repeat", "no-repeat", tw);
    let pos = format!("{} {}", px(x0), px(y0));
    let tw = vec![format!("[mask-position:{}]", pos.replace(' ', "_"))];
    r.add_tw("mask-position", pos, tw);
    let size = format!("{} {}", px(w), px(h));
    let tw = vec![format!("[mask-size:{}]", size.replace(' ', "_"))];
    r.add_tw("mask-size", size, tw);
    // What the layer paints outside its own box shows too, where the mask is.
    r.add_tw("mask-clip", "no-clip", vec!["[mask-clip:no-clip]".into()]);
    if kind == IrMaskKind::Luminance {
        r.add_tw("mask-mode", "luminance", vec!["[mask-mode:luminance]".into()]);
    }
    r.comments.extend(notes);
}
