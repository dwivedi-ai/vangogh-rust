//! The web model shared by the HTML/CSS, React (CSS modules) and Tailwind emitters: one CSS rule
//! per IR node (docs/07 § CSS mapping) and one element per IR node.
//!
//! Tailwind reuses the same declarations and translates each to utility classes, so every web
//! target has the same semantics; declarations whose Tailwind form is not a plain translation
//! carry it pre-computed ([`Decl::tw`]).

mod elements;
mod layout;
mod mask;
mod overlay;
mod text;

pub(crate) use elements::{SvgShape, element, svg_paths, view_box};
pub(crate) use mask::group_rule as mask_group_rule;
pub(crate) use overlay::{StrokeSvg, svg as stroke_svg};
pub(crate) use text::{Inline, content as text_content};
use vangogh_schema::Color;

use crate::Options;
use crate::ir::*;
use crate::names::{block_comment, css_color, css_string, css_var, js_string, num, px};

/// How token references are written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Flavor {
    /// `var(--token, fallback)`.
    Css,
    /// `var(--token)` (Tailwind arbitrary values; the theme provides the variable).
    Tailwind,
}

/// One CSS declaration.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Decl {
    pub prop: &'static str,
    pub value: String,
    /// Tailwind classes, when the generic translation does not apply.
    pub tw: Option<Vec<String>>,
}

/// The CSS for one node.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Rule {
    pub decls: Vec<Decl>,
    /// A box drawn over the element and its content (`::after`): strokes of chosen sides.
    pub after: Vec<Decl>,
    /// Hints (IR notes and emitter approximations), one per line.
    pub comments: Vec<String>,
    /// Declarations naming a picture, for Tailwind: the element's `style` holds them, where the
    /// bundler finds the picture next to the component ([`bundled_url`]); a class would name it
    /// from the app's stylesheet.
    pub inline: Vec<Decl>,
}

impl Rule {
    fn add(&mut self, prop: &'static str, value: impl Into<String>) {
        self.decls.push(Decl { prop, value: value.into(), tw: None });
    }

    fn add_tw(&mut self, prop: &'static str, value: impl Into<String>, tw: Vec<String>) {
        self.decls.push(Decl { prop, value: value.into(), tw: Some(tw) });
    }

    /// Set `prop`, replacing a declaration of it made earlier (one `display`, one `overflow`).
    fn set_tw(&mut self, prop: &'static str, value: impl Into<String>, tw: Vec<String>) {
        let d = Decl { prop, value: value.into(), tw: Some(tw) };
        match self.decls.iter_mut().find(|x| x.prop == prop) {
            Some(x) => *x = d,
            None => self.decls.push(d),
        }
    }

    fn has(&self, prop: &str) -> bool {
        self.decls.iter().any(|d| d.prop == prop)
    }

    fn note(&mut self, s: impl Into<String>) {
        self.comments.push(s.into());
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.decls.is_empty() && self.after.is_empty() && self.comments.is_empty() && self.inline.is_empty()
    }
}

/// Spaces → `_` for Tailwind arbitrary values (and `_` → `\_`).
pub(crate) fn tw_arb(v: &str) -> String {
    v.replace('_', "\\_").replace(", ", ",").replace(' ', "_")
}

fn css_value<T: Copy>(value: &StyleValue<T>, flavor: Flavor, literal: fn(T) -> String) -> String {
    match value {
        StyleValue::Raw { value } => literal(*value),
        StyleValue::Token { name, fallback, code_syntax, .. } => {
            let var = css_var(name, code_syntax.as_ref());
            match flavor {
                Flavor::Css => format!("var({var}, {})", literal(*fallback)),
                Flavor::Tailwind => format!("var({var})"),
            }
        }
    }
}

pub(crate) fn color_value(v: &StyleValue<Color>, flavor: Flavor) -> String {
    css_value(v, flavor, css_color)
}

pub(crate) fn len_value(v: &StyleValue<f64>, flavor: Flavor) -> String {
    if matches!(v, StyleValue::Token { unitless: true, .. }) {
        // Keep the expression one word in shorthands and arbitrary utilities.
        format!("calc({}*1px)", css_value(v, flavor, num))
    } else {
        css_value(v, flavor, px)
    }
}

/// `t r b l` shorthand, shortened like a human would write it.
fn sides(t: String, r: String, b: String, l: String) -> String {
    if t == r && r == b && b == l {
        t
    } else if t == b && r == l {
        format!("{t} {r}")
    } else if r == l {
        format!("{t} {r} {b}")
    } else {
        format!("{t} {r} {b} {l}")
    }
}

// ---------------------------------------------------------------------------------------------
// Paints
// ---------------------------------------------------------------------------------------------

fn stops_css(stops: &[IrStop], map: impl Fn(f64) -> f64) -> String {
    stops
        .iter()
        .map(|s| format!("{} {}%", css_color(s.color), num(map(s.position) * 100.0)))
        .collect::<Vec<_>>()
        .join(", ")
}

/// CSS angle of a direction (0deg = up, clockwise).
fn css_angle(dx: f64, dy: f64) -> f64 {
    let a = dx.atan2(-dy).to_degrees().rem_euclid(360.0);
    if (a - 360.0).abs() < 1e-9 { 0.0 } else { a }
}

/// A gradient as a CSS image for a box of `w × h`. Linear gradients are exact (the stop positions
/// are re-projected onto CSS's gradient line); radial gradients are exact when their axes are
/// horizontal/vertical; angular gradients are exact when they turn clockwise; diamonds become
/// radial gradients (CSS has none).
pub(crate) fn gradient_css(
    kind: IrGradientKind,
    start: IrPoint,
    end: IrPoint,
    width: IrPoint,
    stops: &[IrStop],
    (w, h): (f64, f64),
    notes: &mut Vec<String>,
) -> String {
    let (ux, uy) = (end.x - start.x, end.y - start.y);
    let (vx, vy) = (width.x - start.x, width.y - start.y);
    let pct = |v: f64, of: f64| if of > 0.0 { format!("{}%", num(v / of * 100.0)) } else { px(v) };
    match kind {
        IrGradientKind::Linear => {
            let len = ux.hypot(uy);
            if len < 1e-9 {
                return format!("linear-gradient({})", stops_css(stops, |t| t));
            }
            let theta = css_angle(ux, uy);
            let (dx, dy) = (ux / len, uy / len);
            let line = (w * dx).abs() + (h * dy).abs();
            let off = (start.x - w / 2.0) * dx + (start.y - h / 2.0) * dy;
            let map = |t: f64| if line > 1e-9 { (off + t * len) / line + 0.5 } else { t };
            format!("linear-gradient({}deg, {})", num(theta), stops_css(stops, map))
        }
        IrGradientKind::Radial | IrGradientKind::Diamond => {
            if kind == IrGradientKind::Diamond {
                notes.push("Diamond gradient approximated by a radial gradient.".into());
            }
            let (ru, rv) = (ux.hypot(uy), vx.hypot(vy));
            let (rx, ry) = if uy.abs() <= 1e-6 * ru.max(1.0) {
                (ru, rv)
            } else if ux.abs() <= 1e-6 * ru.max(1.0) {
                (rv, ru)
            } else {
                notes.push("Rotated radial gradient approximated without its rotation.".into());
                (ru, rv)
            };
            format!(
                "radial-gradient({} {} at {} {}, {})",
                pct(rx, w),
                pct(ry, h),
                pct(start.x, w),
                pct(start.y, h),
                stops_css(stops, |t| t)
            )
        }
        IrGradientKind::Angular => {
            if ux * vy - uy * vx < 0.0 {
                notes.push("Counter-clockwise angular gradient approximated as clockwise.".into());
            }
            format!(
                "conic-gradient(from {}deg at {} {}, {})",
                num(css_angle(ux, uy)),
                pct(start.x, w),
                pct(start.y, h),
                stops_css(stops, |t| t)
            )
        }
    }
}

/// Where an image paint's file is served from.
pub(crate) fn image_src(hash: &str, opts: &Options) -> String {
    crate::assets::image_path(crate::Target::Html, hash, opts)
}

/// A picture's address in JSX, as an expression. A bundler (Vite, webpack, Parcel) ships the
/// picture `new URL("./…", import.meta.url)` names, from the component's folder; a plain string
/// stays as it is, looked up from the page's address, where the picture isn't. An absolute
/// address (`/…`, `https://…`) is a string.
pub(crate) fn bundled_url(path: &str) -> String {
    if path.starts_with('/') || path.contains("://") || path.starts_with("data:") {
        return js_string(path);
    }
    let path = if path.starts_with("./") || path.starts_with("../") { path.to_string() } else { format!("./{path}") };
    format!("new URL({}, import.meta.url).href", js_string(&path))
}

/// One `background` layer; `bottom` = the last layer (which may be a plain color).
fn background_layer(
    p: &IrPaint,
    bottom: bool,
    size: (f64, f64),
    flavor: Flavor,
    opts: &Options,
    notes: &mut Vec<String>,
) -> String {
    match p {
        IrPaint::Solid { color } => {
            let c = color_value(color, flavor);
            if bottom { c } else { format!("linear-gradient({c}, {c})") }
        }
        IrPaint::Gradient { kind, start, end, width, stops } => {
            gradient_css(*kind, *start, *end, *width, stops, size, notes)
        }
        IrPaint::Image { hash, width, height, scale_mode, scale, opacity } => {
            if *opacity < 1.0 {
                notes.push(format!("Image fill opacity {} is not applied.", num(*opacity)));
            }
            let src = image_src(hash, opts);
            let url = match flavor {
                // (The body of a JS template literal: see `Rule::inline`.)
                Flavor::Tailwind => format!("url(\"${{{}}}\")", bundled_url(&src)),
                Flavor::Css => format!("url({})", css_string(&src)),
            };
            match scale_mode {
                IrImageScale::Fill | IrImageScale::Crop => format!("{url} center / cover no-repeat"),
                IrImageScale::Fit => format!("{url} center / contain no-repeat"),
                IrImageScale::Tile => {
                    format!("{url} 0 0 / {} {} repeat", px(*width as f64 * scale), px(*height as f64 * scale))
                }
            }
        }
    }
}

fn background(rule: &mut Rule, fills: &[IrPaint], size: (f64, f64), flavor: Flavor, opts: &Options) {
    if fills.is_empty() {
        return;
    }
    if let [IrPaint::Solid { color }] = fills {
        let v = color_value(color, flavor);
        let tw = vec![format!("bg-[{}]", tw_arb(&v))];
        rule.add_tw("background-color", v, tw);
        return;
    }
    let mut notes = Vec::new();
    let layers: Vec<String> = fills
        .iter()
        .rev()
        .enumerate()
        .map(|(i, p)| background_layer(p, i == fills.len() - 1, size, flavor, opts, &mut notes))
        .collect();
    let value = layers.join(", ");
    if flavor == Flavor::Tailwind && fills.iter().any(|p| matches!(p, IrPaint::Image { .. })) {
        rule.inline.push(Decl { prop: "background", value, tw: None });
        rule.comments.extend(notes);
        return;
    }
    let tw = match fills {
        [IrPaint::Gradient { .. }] => vec![format!("bg-[{}]", tw_arb(&value))],
        _ => vec![format!("[background:{}]", tw_arb(&value))],
    };
    rule.add_tw("background", value, tw);
    rule.comments.extend(notes);
}

/// The color a stroke or text is drawn with (the top paint; gradients use their first stop).
fn top_color(paints: &[IrPaint], flavor: Flavor, what: &str, notes: &mut Vec<String>) -> Option<String> {
    let top = paints.last()?;
    if paints.len() > 1 {
        notes.push(format!("Only the top {what} paint is exported."));
    }
    Some(match top {
        IrPaint::Solid { color } => color_value(color, flavor),
        IrPaint::Gradient { stops, .. } => {
            notes.push(format!("Gradient {what} approximated by its first color."));
            css_color(stops.first().map(|s| s.color).unwrap_or(Color::BLACK))
        }
        IrPaint::Image { .. } => {
            notes.push(format!("Image {what} is not exported."));
            "currentColor".into()
        }
    })
}

// ---------------------------------------------------------------------------------------------
// Rules
// ---------------------------------------------------------------------------------------------

/// The parent-side context of a node.
#[derive(Clone, Copy)]
pub(crate) struct Ctx<'a> {
    pub parent: Option<&'a IrNode>,
    /// Paint level inside the parent, independent of DOM order and layout.
    pub z_index: Option<usize>,
    /// First in-flow child of its parent.
    pub first_in_flow: bool,
    /// Rendered as a `<span>` inside phrasing content (a button, a link or a heading), so it
    /// needs an explicit `display: block` when it is not a flex/grid container.
    pub inline_tag: bool,
    /// The node is rendered as a reference to its component's code (`<Button … />`): only its
    /// placement in the parent applies; the component draws itself.
    pub component_ref: bool,
    /// Inside a link or a button, where HTML allows no link: its text's links are written as text.
    pub in_control: bool,
    /// The mask layer below it that it shows through on its own (a sibling, in an auto layout).
    pub mask: Option<&'a IrNode>,
    /// Shown through a mask with the layers beside it, in the box that holds them (see
    /// [`mask::group_rule`]): it takes clicks, which that box lets through.
    pub in_mask_group: bool,
    /// Where the browser lays out the parent's box, from the root's or from the nearest rotated,
    /// skewed or mirrored ancestor's (see [`layout::snap`]).
    pub origin: [f64; 2],
}

/// The `origin` of a node's children.
pub(crate) fn child_origin(n: &IrNode, ctx: Ctx) -> [f64; 2] {
    layout::child_origin(n, ctx)
}

/// Properties that place a node in its parent (kept for component references).
const PLACEMENT: &[&str] = &[
    "position",
    "z-index",
    "left",
    "right",
    "top",
    "bottom",
    "width",
    "height",
    "min-width",
    "max-width",
    "min-height",
    "max-height",
    "flex",
    "flex-shrink",
    "align-self",
    "justify-self",
    "grid-column",
    "grid-row",
    "margin",
    "margin-left",
    "margin-top",
    "margin-right",
    "margin-bottom",
    "transform",
    "transform-origin",
    // What the parent decides it shows: the mask below it, and a mask isn't drawn.
    "mask-image",
    "mask-position",
    "mask-size",
    "mask-repeat",
    "mask-clip",
    "mask-mode",
    "visibility",
    "pointer-events",
];

/// The CSS rule for `n`.
pub(crate) fn rule(n: &IrNode, ctx: Ctx, flavor: Flavor, opts: &Options) -> Rule {
    let mut r = full_rule(n, ctx, flavor, opts);
    if ctx.component_ref {
        r.comments.clear();
        r.decls.retain(|d| PLACEMENT.contains(&d.prop) && !(d.prop == "position" && d.value == "relative"));
    }
    r
}

fn full_rule(n: &IrNode, ctx: Ctx, flavor: Flavor, opts: &Options) -> Rule {
    let mut r = Rule::default();
    for note in &n.notes {
        r.note(note.message.clone());
    }
    let b = n.layout.bounds;
    let mut transforms = layout::declarations(&mut r, n, ctx, flavor, opts);
    // A mask isn't drawn: the layers above it show through it. In a flow it keeps its place.
    if n.mask.is_some() && ctx.parent.is_some() {
        r.add_tw("visibility", "hidden", vec!["invisible".into()]);
        return r;
    }
    if let Some(m) = ctx.mask {
        mask::declarations(&mut r, n, m);
        if let Some(note) = ctx.parent.and_then(|p| crate::emit::masked_apart(p, m, n)) {
            r.note(note);
        }
    }
    if ctx.in_mask_group {
        r.add("pointer-events", "auto");
    }

    // Look.
    let size = (b.width, b.height);
    let mut filters: Vec<String> = Vec::new();
    match n.kind {
        IrKind::Text => text::text_decls(&mut r, n, flavor, &mut filters),
        // Paints and shadows live in the <svg> (`elements::svg_paths`), drawn past its box.
        IrKind::Vector => r.add("overflow", "visible"),
        _ => {
            if n.kind != IrKind::Image {
                background(&mut r, &n.style.fills, size, flavor, opts);
            } else if let Some(img) = n.image.as_ref().filter(|_| overlay::overlaid(n)) {
                // A `<div>` (an `<img>` can't hold the stroke over it): the picture on top.
                let mut fills = n.style.fills.clone();
                fills.push(IrPaint::Image {
                    hash: img.hash.clone(),
                    width: img.width,
                    height: img.height,
                    scale_mode: img.scale_mode,
                    scale: 1.0,
                    opacity: 1.0,
                });
                background(&mut r, &fills, size, flavor, opts);
            } else if let Some(img) = &n.image {
                let fit = match img.scale_mode {
                    IrImageScale::Fit => "contain",
                    _ => "cover",
                };
                r.add("object-fit", fit);
                if img.scale_mode == IrImageScale::Crop {
                    r.note("Image crop approximated by object-fit: cover.");
                }
                background(&mut r, &n.style.fills, size, flavor, opts);
            }
            if n.shape == IrShape::Ellipse {
                r.add_tw("border-radius", "50%", vec!["rounded-[50%]".into()]);
            } else if let Some(radius) = &n.style.corner_radius {
                r.add("border-radius", len_value(radius, flavor));
            }
            stroke_decls(&mut r, n, flavor);
            let shadow = |inner: bool| -> String {
                let all = n.style.effects.iter().rev().filter_map(|e| match e {
                    IrEffect::DropShadow { color, x, y, blur, spread, .. } if !inner => {
                        Some((color, x, y, blur, spread))
                    }
                    IrEffect::InnerShadow { color, x, y, blur, spread } if inner => Some((color, x, y, blur, spread)),
                    _ => None,
                });
                let inset = if inner { "inset " } else { "" };
                all.map(|(color, x, y, blur, spread)| {
                    let c = color_value(color, flavor);
                    format!("{inset}{} {} {} {} {c}", px(*x), px(*y), px(*blur), px(*spread))
                })
                .collect::<Vec<_>>()
                .join(", ")
            };
            let (mut drop, inner) = (shadow(false), shadow(true));
            let drops: Vec<&IrEffect> =
                n.style.effects.iter().filter(|e| matches!(e, IrEffect::DropShadow { .. })).collect();
            if let [IrEffect::DropShadow { color, x, y, blur, spread: 0.0, behind: true }] = drops[..]
                && !n.opaque()
            {
                // Shown under a see-through layer, the canvas's shadow is cast from what it
                // draws, as a drop-shadow filter is (σ = blur / 2); a box shadow is never under
                // its box.
                filters.push(format!(
                    "drop-shadow({} {} {} {})",
                    px(*x),
                    px(*y),
                    px(blur / 2.0),
                    color_value(color, flavor)
                ));
                drop.clear();
            } else if !drop.is_empty() && !n.opaque() && n.image.is_none() {
                r.note("This layer isn't opaque: its shadow is cast from its shape here, and on the canvas from what it draws.");
                if drops.iter().any(|e| matches!(e, IrEffect::DropShadow { behind: true, .. })) {
                    r.note("A box shadow isn't shown under its box: the canvas shows it there through this layer.");
                }
            }
            let rounded =
                n.shape == IrShape::Ellipse || n.style.corner_radius.as_ref().is_some_and(|c| c.value() > 0.0);
            if rounded
                && !drop.is_empty()
                && drops.iter().any(|e| matches!(e, IrEffect::DropShadow { spread, .. } if *spread != 0.0))
            {
                r.note("A spread shadow's corners grow round by the spread here; the canvas spreads with a square filter, which keeps their radius.");
            }
            // The canvas draws inner shadows over the layer's children and from its outer edge;
            // an element's own inset shadow is under its children and inside its border. When
            // either is there, the inner shadows are a box over the element.
            let border = overlay::border(n);
            let covered = n.children.iter().any(|c| c.mask.is_none()) || border.iter().any(|v| *v > 0.0);
            let over = !inner.is_empty() && covered && r.after.is_empty();
            if !inner.is_empty() && covered && !over {
                r.note(
                    "Inner shadows are drawn under the children and per-side strokes here; the canvas draws them over.",
                );
            }
            let own = match (drop.is_empty(), inner.is_empty() || over) {
                (true, true) => String::new(),
                (false, true) => drop,
                (true, false) => inner.clone(),
                (false, false) => format!("{drop}, {inner}"),
            };
            if !own.is_empty() {
                let tw = vec![format!("shadow-[{}]", tw_arb(&own))];
                r.add_tw("box-shadow", own, tw);
            }
            if over {
                inner_shadow_box(&mut r, n, border, inner);
            }
        }
    }
    for e in &n.style.effects {
        match e {
            IrEffect::LayerBlur { blur } => filters.push(format!("blur({})", px(blur / 2.0))),
            IrEffect::BackgroundBlur { blur } => {
                let v = format!("blur({})", px(blur / 2.0));
                let tw = vec![format!("backdrop-blur-[{}]", px(blur / 2.0))];
                r.add_tw("backdrop-filter", v, tw);
            }
            _ => {}
        }
    }
    if !filters.is_empty() {
        let v = filters.join(" ");
        let tw = match filters.as_slice() {
            [one] if one.starts_with("blur(") => vec![format!("blur-[{}]", &one[5..one.len() - 1])],
            _ => filters
                .iter()
                .map(|f| match f.strip_prefix("drop-shadow(") {
                    Some(inner) => format!("drop-shadow-[{}]", tw_arb(&inner[..inner.len() - 1])),
                    None => format!("blur-[{}]", &f[5..f.len() - 1]),
                })
                .collect(),
        };
        r.add_tw("filter", v, tw);
    }
    if let Some(o) = &n.style.opacity {
        r.add("opacity", css_value(o, flavor, num));
    }
    if let Some(bm) = n.style.blend_mode {
        let v = serde_json::to_value(bm).ok().and_then(|v| v.as_str().map(crate::names::kebab)).unwrap_or_default();
        r.add("mix-blend-mode", v);
    }
    if n.style.clips_content {
        r.add("overflow", "hidden");
    }
    // The canvas draws a variable font at its default optical size (only the axes the design
    // sets change); browsers set `opsz` to the font size unless told not to. Inherited, so once.
    if ctx.parent.is_none() && has_text(n) {
        r.add("font-optical-sizing", "none");
        // Small caps are the font's own (`smcp`), as on the canvas: none made up where it has none.
        if small_caps(n) {
            r.add("font-synthesis-small-caps", "none");
        }
    }

    // Transform (constraint centering, rotation, skew, mirroring), about the top-left corner.
    if n.layout.rotation != 0.0 {
        transforms.push(format!("rotate({}deg)", num(n.layout.rotation)));
    }
    if n.layout.skew != 0.0 {
        transforms.push(format!("skewX({}deg)", num(n.layout.skew)));
    }
    if n.layout.flip_x {
        transforms.push("scaleX(-1)".into());
    }
    if !transforms.is_empty() {
        let v = transforms.join(" ");
        let tw = vec![format!("[transform:{}]", tw_arb(&v))];
        r.add_tw("transform", v, tw);
        if n.layout.transformed() {
            // About the layer's top-left corner (a line's box is its stroke, centred on it).
            let (bx, by) = band(n);
            if bx == 0.0 && by == 0.0 {
                r.add("transform-origin", "top left");
            } else {
                let v = format!("{} {}", px(bx / 2.0), px(by / 2.0));
                let tw = vec![format!("origin-[{}]", tw_arb(&v))];
                r.add_tw("transform-origin", v, tw);
            }
        }
    }
    r
}

fn stroke_decls(r: &mut Rule, n: &IrNode, flavor: Flavor) {
    let Some(s) = &n.style.stroke else { return };
    let mut notes = Vec::new();
    let Some(color) = top_color(&s.paints, flavor, "stroke", &mut notes) else { return };
    r.comments.extend(notes);
    let w = s.weight.value();
    let in_layout = n.layout.auto_layout.as_ref().is_some_and(|al| al.strokes_in_layout);
    let width = |v: f64| match &s.weight {
        StyleValue::Token { .. } if v == w => len_value(&s.weight, flavor),
        _ => px(v),
    };
    let tw_color = tw_arb(&color);
    let border = |r: &mut Rule, v: f64| {
        let wv = width(v);
        let tw = vec![format!("border-[{}]", tw_arb(&wv)), format!("border-[color:{tw_color}]")];
        r.add_tw("border", format!("{wv} solid {color}"), tw);
    };
    let outline = |r: &mut Rule, v: f64, offset: f64| {
        let wv = width(v);
        let tw = vec!["outline".into(), format!("outline-[{}]", tw_arb(&wv)), format!("outline-[color:{tw_color}]")];
        r.add_tw("outline", format!("{wv} solid {color}"), tw);
        if offset != 0.0 {
            let o = px(offset);
            let tw = vec![format!("outline-offset-[{o}]")];
            r.add_tw("outline-offset", o, tw);
        }
    };
    // Dashes are drawn by an SVG over the element (`overlay::svg`), per-side weights by `::after`.
    if !s.dashes.is_empty() {
        overlay::element_decls(r, n, s);
        return;
    }
    if let Some(sides) = &s.weights {
        side_strokes(r, n, s, sides, &color, in_layout);
        return;
    }
    match (in_layout, s.align) {
        (true, IrStrokeAlign::Inside) => border(r, w),
        (true, IrStrokeAlign::Center) => {
            border(r, w / 2.0);
            outline(r, w / 2.0, 0.0);
        }
        (_, IrStrokeAlign::Outside) => outline(r, w, 0.0),
        (false, IrStrokeAlign::Inside) => outline(r, w, -w),
        (false, IrStrokeAlign::Center) => outline(r, w, -w / 2.0),
    }
}

/// Strokes with a weight per side. In a strokes-in-layout container the inside part is a border
/// (it insets the content); everything else is a box over the element (`::after`), like the
/// canvas, which draws a frame's strokes above its content.
fn side_strokes(r: &mut Rule, n: &IrNode, s: &IrStroke, w: &IrSides<f64>, color: &str, in_layout: bool) {
    let inside = |v: f64| match s.align {
        IrStrokeAlign::Inside => v,
        IrStrokeAlign::Center => v / 2.0,
        IrStrokeAlign::Outside => 0.0,
    };
    let all = [w.top, w.right, w.bottom, w.left];
    let inner = all.map(inside);
    let outer = [0, 1, 2, 3].map(|i| all[i] - inner[i]);
    let widths = |v: [f64; 4]| sides(px(v[0]), px(v[1]), px(v[2]), px(v[3]));
    // In layout: the inside part takes space, like a CSS border.
    let border = in_layout && inner.iter().any(|v| *v > 0.0);
    if border {
        r.add("border-width", widths(inner));
        r.add("border-style", "solid");
        r.add("border-color", color);
    }
    // Over the element: what's left (out of layout: all of it), from its outer edge inwards.
    let painted = if border { outer } else { all };
    if painted.iter().all(|v| *v <= 0.0) {
        return;
    }
    // Insets are from the padding box: a border in layout sits inside it.
    let reach = if border { all } else { outer };
    if !r.has("position") {
        r.add("position", "relative");
    }
    let a = &mut r.after;
    let mut add = |prop: &'static str, value: String| a.push(Decl { prop, value, tw: None });
    add("content", "\"\"".into());
    add("position", "absolute".into());
    add("inset", widths(reach.map(|v| -v)));
    add("border-width", widths(painted));
    add("border-style", "solid".into());
    add("border-color", color.into());
    let b = n.layout.bounds;
    let radius = n.style.corner_radius.as_ref().map_or(0.0, |c| c.value()).min(b.width / 2.0).min(b.height / 2.0);
    if radius > 0.0 {
        if outer.iter().all(|v| *v == 0.0) {
            add("border-radius", "inherit".into());
        } else {
            // The stroke's outer edge (`vangogh_schema::stroke_ring`): each way, the radius plus
            // how far that side reaches out. The border's inner edge then follows by itself.
            let [t, rt, bt, l] = outer.map(|v| px(radius + v));
            add("border-radius", format!("{l} {rt} {rt} {l} / {t} {t} {bt} {bt}"));
        }
    }
    add("box-sizing", "border-box".into());
    add("pointer-events", "none".into());
    if let Some(z) = overlay::over_children(n) {
        add("z-index", z.to_string());
    }
    if n.style.clips_content && outer.iter().any(|v| *v > 0.0) {
        r.note("The strokes' outer part is clipped with the content (overflow: hidden).");
    }
}

/// Inner shadows as a box over the element (`::after`), from its outer edge: it is placed from the
/// padding box, so a `border` is reached past.
fn inner_shadow_box(r: &mut Rule, n: &IrNode, border: [f64; 4], shadows: String) {
    if !r.has("position") {
        r.add("position", "relative");
    }
    let a = &mut r.after;
    let mut add = |prop: &'static str, value: String| a.push(Decl { prop, value, tw: None });
    add("content", "\"\"".into());
    add("position", "absolute".into());
    let [t, rt, b, l] = border.map(|v| px(0.0 - v));
    add("inset", sides(t, rt, b, l));
    add("border-radius", "inherit".into());
    add("box-shadow", shadows);
    add("pointer-events", "none".into());
    if let Some(z) = overlay::over_children(n) {
        add("z-index", z.to_string());
    }
}

fn has_text(n: &IrNode) -> bool {
    n.kind == IrKind::Text || n.children.iter().any(has_text)
}

fn small_caps(n: &IrNode) -> bool {
    let caps = |c: Option<IrTextCase>| c == Some(IrTextCase::SmallCaps);
    caps(n.style.text.as_ref().map(|t| t.case))
        || n.text.as_ref().is_some_and(|t| t.runs.iter().any(|r| caps(r.style.case)))
        || n.children.iter().any(small_caps)
}

/// How far a vector's box grows past a zero size so its stroke shows (a line: the stroke's
/// width, centred on it): browsers don't draw an `<svg>` 0 px tall. Rounded up to an even
/// number of pixels, so a line on a whole pixel keeps its box on whole pixels: Chrome places an
/// element's box on whole CSS pixels (a 3 px line's box at 53.5 px would draw at 54), while what
/// the SVG draws inside stays exact. `(x, y)`.
pub(crate) fn band(n: &IrNode) -> (f64, f64) {
    let sw = match (&n.style.stroke, n.kind) {
        (Some(s), IrKind::Vector) => 2.0 * (s.weight.value() / 2.0).ceil(),
        _ => return (0.0, 0.0),
    };
    let b = n.layout.bounds;
    (if b.width <= 0.0 { sw } else { 0.0 }, if b.height <= 0.0 { sw } else { 0.0 })
}

/// Format a rule's `::after` body (see [`rule_body`]).
pub(crate) fn after_body(r: &Rule, indent: usize) -> String {
    let pad = " ".repeat(indent);
    r.after.iter().map(|d| format!("{pad}{}: {};\n", d.prop, d.value)).collect()
}

/// Format a rule's body as CSS lines (no braces), `indent` spaces deep.
pub(crate) fn rule_body(r: &Rule, indent: usize) -> String {
    let pad = " ".repeat(indent);
    let mut out = String::new();
    for c in &r.comments {
        out.push_str(&format!("{pad}/* {} */\n", block_comment(c)));
    }
    for d in &r.decls {
        out.push_str(&format!("{pad}{}: {};\n", d.prop, d.value));
    }
    out
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use vangogh_schema::NodeId;

    fn stops() -> Vec<IrStop> {
        vec![IrStop { position: 0.0, color: Color::BLACK }, IrStop { position: 1.0, color: Color::WHITE }]
    }

    fn p(x: f64, y: f64) -> IrPoint {
        IrPoint { x, y }
    }

    #[test]
    fn linear_gradients_reproject_onto_the_css_line() {
        let mut n = Vec::new();
        let down = gradient_css(
            IrGradientKind::Linear,
            p(50.0, 0.0),
            p(50.0, 100.0),
            p(0.0, 0.0),
            &stops(),
            (100.0, 100.0),
            &mut n,
        );
        assert_eq!(down, "linear-gradient(180deg, #000000 0%, #FFFFFF 100%)");
        // Corner to corner of a 200×100 box: the CSS line has the same length, so 0% → 100%.
        let diag = gradient_css(
            IrGradientKind::Linear,
            p(0.0, 0.0),
            p(200.0, 100.0),
            p(0.0, 0.0),
            &stops(),
            (200.0, 100.0),
            &mut n,
        );
        assert_eq!(diag, "linear-gradient(116.57deg, #000000 0%, #FFFFFF 100%)");
        // A short gradient in the middle of the box.
        let mid = gradient_css(
            IrGradientKind::Linear,
            p(0.0, 25.0),
            p(0.0, 75.0),
            p(0.0, 0.0),
            &stops(),
            (10.0, 100.0),
            &mut n,
        );
        assert_eq!(mid, "linear-gradient(180deg, #000000 25%, #FFFFFF 75%)");
        assert!(n.is_empty());
    }

    #[test]
    fn radial_and_conic_gradients() {
        let mut n = Vec::new();
        let r = gradient_css(
            IrGradientKind::Radial,
            p(50.0, 25.0),
            p(100.0, 25.0),
            p(50.0, 50.0),
            &stops(),
            (100.0, 50.0),
            &mut n,
        );
        assert_eq!(r, "radial-gradient(50% 50% at 50% 50%, #000000 0%, #FFFFFF 100%)");
        let c = gradient_css(
            IrGradientKind::Angular,
            p(50.0, 50.0),
            p(100.0, 50.0),
            p(50.0, 100.0),
            &stops(),
            (100.0, 100.0),
            &mut n,
        );
        assert_eq!(c, "conic-gradient(from 90deg at 50% 50%, #000000 0%, #FFFFFF 100%)");
        assert!(n.is_empty());
        gradient_css(
            IrGradientKind::Diamond,
            p(50.0, 50.0),
            p(100.0, 50.0),
            p(50.0, 100.0),
            &stops(),
            (100.0, 100.0),
            &mut n,
        );
        gradient_css(
            IrGradientKind::Radial,
            p(0.0, 0.0),
            p(10.0, 10.0),
            p(-10.0, 10.0),
            &stops(),
            (100.0, 100.0),
            &mut n,
        );
        assert_eq!(n.len(), 2, "approximations are reported: {n:?}");
    }

    #[test]
    fn shorthand_sides() {
        let s = |a: &str, b: &str, c: &str, d: &str| sides(a.into(), b.into(), c.into(), d.into());
        assert_eq!(s("1px", "1px", "1px", "1px"), "1px");
        assert_eq!(s("1px", "2px", "1px", "2px"), "1px 2px");
        assert_eq!(s("1px", "2px", "3px", "2px"), "1px 2px 3px");
        assert_eq!(s("1px", "2px", "3px", "4px"), "1px 2px 3px 4px");
    }

    pub(crate) fn node(kind: IrKind, bounds: IrRect, position: IrPosition) -> IrNode {
        IrNode {
            source: NodeId::new(1, 1),
            kind,
            name: "n".into(),
            layout: IrLayout {
                bounds,
                width: None,
                height: None,
                position,
                sizing: IrAxes::splat(IrSizing::Fixed),
                min: IrAxes::splat(None),
                max: IrAxes::splat(None),
                constraints: IrAxes::splat(IrConstraint::Min),
                align_self: None,
                justify_self: None,
                grid: None,
                rotation: 0.0,
                flip_x: false,
                skew: 0.0,
                auto_layout: None,
                direction: None,
            },
            style: IrStyle::default(),
            shape: IrShape::Rectangle,
            semantics: None,
            text: None,
            vector: None,
            image: None,
            component: None,
            bind: None,
            mask: None,
            notes: vec![],
            children: vec![],
        }
    }

    fn decls(r: &Rule) -> Vec<String> {
        r.decls.iter().map(|d| format!("{}: {}", d.prop, d.value)).collect()
    }

    #[test]
    fn constraints_become_insets() {
        let parent = node(IrKind::Box, IrRect { x: 0.0, y: 0.0, width: 200.0, height: 100.0 }, IrPosition::Root);
        let ctx = Ctx {
            parent: Some(&parent),
            z_index: None,
            first_in_flow: false,
            inline_tag: false,
            component_ref: false,
            in_control: false,
            mask: None,
            in_mask_group: false,
            origin: [0.0; 2],
        };
        let o = Options::default();
        let mut c = node(IrKind::Box, IrRect { x: 20.0, y: 10.0, width: 50.0, height: 30.0 }, IrPosition::Absolute);
        let with = |c: &mut IrNode, x: IrConstraint, y: IrConstraint| {
            c.layout.constraints = IrAxes { x, y };
            decls(&rule(c, ctx, Flavor::Css, &o))
        };
        let d = with(&mut c, IrConstraint::Max, IrConstraint::Max);
        assert!(d.contains(&"right: 130px".into()) && d.contains(&"bottom: 60px".into()), "{d:?}");
        let d = with(&mut c, IrConstraint::MinMax, IrConstraint::Min);
        assert!(
            d.contains(&"left: 20px".into())
                && d.contains(&"right: 130px".into())
                && !d.iter().any(|x| x.starts_with("width")),
            "{d:?}"
        );
        let d = with(&mut c, IrConstraint::Center, IrConstraint::Center);
        assert!(d.contains(&"left: calc(50% - 80px)".into()) && d.contains(&"top: calc(50% - 40px)".into()), "{d:?}");
        let d = with(&mut c, IrConstraint::Scale, IrConstraint::Min);
        assert!(d.contains(&"left: 10%".into()) && d.contains(&"width: 25%".into()), "{d:?}");
        // Components referenced by code keep only their placement.
        c.style.fills = vec![IrPaint::Solid { color: StyleValue::raw(Color::BLACK) }];
        let r = rule(&c, Ctx { component_ref: true, ..ctx }, Flavor::Css, &o);
        assert!(r.decls.iter().all(|d| PLACEMENT.contains(&d.prop)), "{:?}", decls(&r));
    }

    #[test]
    fn a_component_reference_keeps_the_mask_it_shows_through() {
        // The component draws itself; what the parent decides stays on the reference: the mask
        // below it, and a mask reference isn't drawn.
        let parent = node(IrKind::Box, IrRect { x: 0.0, y: 0.0, width: 200.0, height: 100.0 }, IrPosition::Root);
        let mut m = node(IrKind::Box, IrRect { x: 10.0, y: 10.0, width: 80.0, height: 80.0 }, IrPosition::Absolute);
        m.mask = Some(IrMaskKind::Alpha);
        m.style.fills = vec![IrPaint::Solid { color: StyleValue::raw(Color::BLACK) }];
        let mut c =
            node(IrKind::ComponentRef, IrRect { x: 20.0, y: 20.0, width: 60.0, height: 30.0 }, IrPosition::Absolute);
        c.style.fills = vec![IrPaint::Solid { color: StyleValue::raw(Color::BLACK) }];
        let o = Options::default();
        let placed = Ctx { parent: Some(&parent), component_ref: true, ..crate::emit::markup::root_ctx() };
        let d = decls(&rule(&c, Ctx { mask: Some(&m), ..placed }, Flavor::Css, &o));
        assert!(d.iter().any(|d| d.starts_with("mask-image: url(")), "{d:?}");
        assert!(
            d.iter().any(|d| d.starts_with("mask-position: ")) && !d.iter().any(|d| d.starts_with("background")),
            "{d:?}"
        );
        m.kind = IrKind::ComponentRef;
        assert!(decls(&rule(&m, placed, Flavor::Css, &o)).contains(&"visibility: hidden".into()));
    }

    #[test]
    fn strokes_are_outlines_unless_in_layout() {
        let o = Options::default();
        let ctx = crate::emit::markup::root_ctx();
        let mut n = node(IrKind::Box, IrRect { x: 0.0, y: 0.0, width: 10.0, height: 10.0 }, IrPosition::Root);
        n.style.stroke = Some(IrStroke {
            paints: vec![IrPaint::Solid { color: StyleValue::raw(Color::BLACK) }],
            weight: StyleValue::raw(2.0),
            align: IrStrokeAlign::Center,
            dashes: vec![],
            join: IrStrokeJoin::Miter,
            cap: IrStrokeCap::None,
            weights: None,
        });
        let d = decls(&rule(&n, ctx, Flavor::Css, &o));
        assert!(
            d.contains(&"outline: 2px solid #000000".into()) && d.contains(&"outline-offset: -1px".into()),
            "{d:?}"
        );
        n.kind = IrKind::Stack;
        n.layout.auto_layout = Some(IrAutoLayout {
            mode: IrLayoutMode::Vertical,
            wrap: false,
            gap: IrGap::Auto,
            cross_gap: StyleValue::raw(0.0),
            padding: IrSides {
                top: StyleValue::raw(0.0),
                right: StyleValue::raw(0.0),
                bottom: StyleValue::raw(0.0),
                left: StyleValue::raw(0.0),
            },
            main_align: IrMainAlign::Start,
            cross_align: IrAlign::Start,
            wrap_content_align: IrMainAlign::Start,
            strokes_in_layout: true,
            reverse_z: false,
            grid: None,
        });
        let d = decls(&rule(&n, ctx, Flavor::Css, &o));
        // Half inside (a border that insets content), half outside (paint only).
        assert!(
            d.contains(&"border: 1px solid #000000".into()) && d.contains(&"outline: 1px solid #000000".into()),
            "{d:?}"
        );
        assert!(d.contains(&"justify-content: space-between".into()), "auto gap: {d:?}");
    }
}
