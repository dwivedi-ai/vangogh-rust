//! SwiftUI (iOS 17 / macOS 14): `VStack`/`HStack`/`ZStack`/`Grid`, shapes, `Text`, modifier
//! chains. Absolute children are offset inside a top-leading `ZStack` (or an overlay of a stack);
//! vectors become `Shape` structs; color tokens are the theme's members (`Color.colorBgSurface`,
//! the names `vangogh_tokens::to_swiftui` exports).

use vangogh_geometry::path::{PathEl, parse_svg_path};
use vangogh_schema::Color;

use crate::emit::html::kind_word;
use crate::emit::native::{self, BoxStroke, Outline};
use crate::ir::*;
use crate::names::{Unique, line_comment, num, num_prec, rgba8, swift_ident, swift_member, swift_string, type_name};
use crate::{GeneratedFile, Options};

/// A modifier: one line, or a modifier taking a view builder (`.overlay { … }`).
enum Mod {
    Line(String),
    Block(String, Vec<View>),
}

/// A view expression: comments, a head (`VStack(spacing: 8)`, `Text("Hi")`), an optional
/// content block, and modifiers.
struct View {
    comments: Vec<String>,
    head: String,
    body: Option<Vec<View>>,
    mods: Vec<Mod>,
}

impl View {
    fn new(head: impl Into<String>) -> View {
        View { comments: Vec::new(), head: head.into(), body: None, mods: Vec::new() }
    }
    fn block(head: impl Into<String>, body: Vec<View>) -> View {
        View { comments: Vec::new(), head: head.into(), body: Some(body), mods: Vec::new() }
    }
    fn m(&mut self, s: impl Into<String>) {
        self.mods.push(Mod::Line(s.into()));
    }

    fn render(&self, depth: usize, out: &mut String) {
        let pad = "    ".repeat(depth);
        for c in &self.comments {
            out.push_str(&format!("{pad}// {}\n", line_comment(c)));
        }
        let head = self.head.replace('\n', &format!("\n{pad}"));
        match &self.body {
            None => out.push_str(&format!("{pad}{head}\n")),
            Some(body) => {
                out.push_str(&format!("{pad}{head} {{\n"));
                for v in body {
                    v.render(depth + 1, out);
                }
                out.push_str(&format!("{pad}}}\n"));
            }
        }
        // Modifiers line up with a closing brace, else they are indented under the view.
        let (mpad, mdepth) = if self.body.is_some() { (pad.clone(), depth) } else { (format!("{pad}    "), depth + 1) };
        for m in &self.mods {
            match m {
                Mod::Line(s) => out.push_str(&format!("{mpad}.{s}\n")),
                Mod::Block(head, body) => {
                    out.push_str(&format!("{mpad}.{head} {{\n"));
                    for v in body {
                        v.render(mdepth + 1, out);
                    }
                    out.push_str(&format!("{mpad}}}\n"));
                }
            }
        }
    }
}

fn color(c: Color) -> String {
    let [r, g, b, a] = rgba8(c);
    let ch = |v: u8| num_prec(v as f64 / 255.0, 3);
    let base = match (r, g, b) {
        (255, 255, 255) => "Color.white".to_string(),
        (0, 0, 0) => "Color.black".to_string(),
        _ => format!("Color(red: {}, green: {}, blue: {}", ch(r), ch(g), ch(b)),
    };
    match (base.starts_with("Color("), a) {
        (true, 255) => format!("{base})"),
        (true, _) => format!("{base}, opacity: {})", crate::names::alpha(c)),
        (false, 255) => base,
        (false, _) => format!("{base}.opacity({})", crate::names::alpha(c)),
    }
}

fn color_value(v: &StyleValue<Color>) -> String {
    match v {
        StyleValue::Raw { value } => color(*value),
        StyleValue::Token { name, code_syntax, .. } => format!("Color.{}", swift_member(name, code_syntax.as_ref())),
    }
}

fn number(v: &StyleValue<f64>) -> String {
    match v {
        StyleValue::Raw { value } => num(*value),
        StyleValue::Token { name, fallback, .. } => {
            format!("{} /* {} */", num(*fallback), crate::names::block_comment(name))
        }
    }
}

fn unit_point(x: f64, y: f64) -> String {
    let named = match (num(x).as_str(), num(y).as_str()) {
        ("0", "0") => Some(".topLeading"),
        ("0.5", "0") => Some(".top"),
        ("1", "0") => Some(".topTrailing"),
        ("0", "0.5") => Some(".leading"),
        ("0.5", "0.5") => Some(".center"),
        ("1", "0.5") => Some(".trailing"),
        ("0", "1") => Some(".bottomLeading"),
        ("0.5", "1") => Some(".bottom"),
        ("1", "1") => Some(".bottomTrailing"),
        _ => None,
    };
    named.map(String::from).unwrap_or_else(|| format!("UnitPoint(x: {}, y: {})", num_prec(x, 3), num_prec(y, 3)))
}

/// A `ShapeStyle` expression for a paint in a box of `size` (an image tiles: see
/// [`Emitter::fill_mod`] for the other image fills).
fn paint(p: &IrPaint, (w, h): (f64, f64), opts: &Options, notes: &mut Vec<String>) -> String {
    let unit = |pt: IrPoint| unit_point(if w > 0.0 { pt.x / w } else { 0.0 }, if h > 0.0 { pt.y / h } else { 0.0 });
    match p {
        IrPaint::Solid { color } => color_value(color),
        IrPaint::Gradient { kind, start, end, width, stops } => {
            let stops = stops
                .iter()
                .map(|s| format!(".init(color: {}, location: {})", color(s.color), num_prec(s.position, 3)))
                .collect::<Vec<_>>()
                .join(", ");
            let (ux, uy) = (end.x - start.x, end.y - start.y);
            match kind {
                IrGradientKind::Linear => {
                    format!("LinearGradient(stops: [{stops}], startPoint: {}, endPoint: {})", unit(*start), unit(*end))
                }
                IrGradientKind::Angular => format!(
                    "AngularGradient(stops: [{stops}], center: {}, angle: .degrees({}))",
                    unit(*start),
                    num(uy.atan2(ux).to_degrees())
                ),
                IrGradientKind::Radial | IrGradientKind::Diamond => {
                    if *kind == IrGradientKind::Diamond {
                        notes.push("Diamond gradient approximated by a radial gradient.".into());
                    }
                    let (vx, vy) = (width.x - start.x, width.y - start.y);
                    let (r, rv) = (ux.hypot(uy), vx.hypot(vy));
                    let aligned = (uy.abs() < 1e-6 && vx.abs() < 1e-6) || (ux.abs() < 1e-6 && vy.abs() < 1e-6);
                    let (rx, ry) = if uy.abs() < 1e-6 { (r, rv) } else { (rv, r) };
                    if (r - rv).abs() <= 1e-6 {
                        format!(
                            "RadialGradient(stops: [{stops}], center: {}, startRadius: 0, endRadius: {})",
                            unit(*start),
                            num(r)
                        )
                    } else if aligned && w > 0.0 && h > 0.0 && (rx / w - ry / h).abs() < 1e-6 {
                        // An ellipse with the frame's proportions.
                        format!(
                            "EllipticalGradient(stops: [{stops}], center: {}, startRadiusFraction: 0, endRadiusFraction: {})",
                            unit(*start),
                            num_prec(rx / w, 3)
                        )
                    } else {
                        notes.push("Elliptical gradient approximated by a circle.".into());
                        format!(
                            "RadialGradient(stops: [{stops}], center: {}, startRadius: 0, endRadius: {})",
                            unit(*start),
                            num(r)
                        )
                    }
                }
            }
        }
        IrPaint::Image { hash, scale, .. } => {
            notes.push(image_note(hash, opts));
            let scale = if *scale == 1.0 { String::new() } else { format!(", scale: {}", num_prec(*scale, 3)) };
            format!("ImagePaint(image: Image({}){scale})", swift_string(hash))
        }
    }
}

/// Where the download's picture goes.
fn image_note(hash: &str, opts: &Options) -> String {
    let file = crate::assets::image_path(crate::Target::SwiftUi, hash, opts);
    format!("Image asset: add the download's {file} to your asset catalog as \"{hash}\".")
}

/// Shapes the generated code defines when it uses them (ordered: the file stays stable).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Helper {
    Around,
    OvalOutline,
    RoundedOutline,
    Segment,
    StrokeRing,
    VariableFont,
}

impl Helper {
    fn source(self) -> &'static str {
        match self {
            Helper::Around => HELPER_AROUND,
            Helper::OvalOutline => HELPER_OVAL,
            Helper::RoundedOutline => HELPER_ROUNDED,
            Helper::Segment => HELPER_SEGMENT,
            Helper::StrokeRing => HELPER_RING,
            Helper::VariableFont => HELPER_VARIABLE_FONT,
        }
    }
}

struct Emitter<'a> {
    opts: &'a Options,
    /// Generated definitions after the view: `Shape`s, text builders.
    shapes: Vec<String>,
    /// Names of the generated definitions.
    shape_names: Unique,
    helpers: std::collections::BTreeSet<Helper>,
    /// The node being written is right to left (its own direction, else its ancestors'). Its
    /// `.environment(\.layoutDirection, …)` makes leading / trailing logical, while a design's
    /// text alignment and padding are physical, so those swap sides.
    rtl: bool,
}

fn shape_expr(n: &IrNode) -> String {
    match (n.shape, &n.style.corner_radius) {
        (IrShape::Ellipse, _) => "Ellipse()".into(),
        (_, Some(r)) => rounded(&number(r)),
        _ => "Rectangle()".into(),
    }
}

/// A rounded rectangle with the canvas's quarter-circle corners (SwiftUI's default is
/// `.continuous`, Apple's smoothed corner).
fn rounded(radius: &str) -> String {
    format!("RoundedRectangle(cornerRadius: {radius}, style: .circular)")
}

/// SwiftUI's `CGSize` for an offset or a corner's radii.
fn size(x: f64, y: f64) -> String {
    if x == 0.0 && y == 0.0 { ".zero".into() } else { format!("CGSize(width: {}, height: {})", num(x), num(y)) }
}

/// `StrokeStyle` of plain dashes (side lines: butt-ended, like the canvas's).
fn dash_style(width: f64, dashes: &[f64]) -> String {
    let d = dashes.iter().map(|d| num(*d)).collect::<Vec<_>>().join(", ");
    format!("style: StrokeStyle(lineWidth: {}, dash: [{d}])", num(width))
}

fn alignment(h: IrAlign, v: IrAlign) -> &'static str {
    match (v, h) {
        (IrAlign::Center, IrAlign::Center) => ".center",
        (IrAlign::Center, IrAlign::End) => ".trailing",
        (IrAlign::Center, _) => ".leading",
        (IrAlign::End, IrAlign::Center) => ".bottom",
        (IrAlign::End, IrAlign::End) => ".bottomTrailing",
        (IrAlign::End, _) => ".bottomLeading",
        (_, IrAlign::Center) => ".top",
        (_, IrAlign::End) => ".topTrailing",
        _ => ".topLeading",
    }
}

fn main_as_align(m: IrMainAlign) -> IrAlign {
    match m {
        IrMainAlign::Start | IrMainAlign::SpaceBetween => IrAlign::Start,
        IrMainAlign::Center => IrAlign::Center,
        IrMainAlign::End => IrAlign::End,
    }
}

impl Emitter<'_> {
    fn view(&mut self, n: &IrNode, parent: Option<&IrNode>) -> View {
        let outer_rtl = self.rtl;
        if let Some(d) = n.layout.direction {
            self.rtl = d == IrDirection::Rtl;
        }
        let v = self.view_in_direction(n, parent);
        self.rtl = outer_rtl;
        v
    }

    fn view_in_direction(&mut self, n: &IrNode, parent: Option<&IrNode>) -> View {
        if n.mask.is_some() {
            // In a flow a mask keeps its place, drawing nothing.
            let mut v = View::new("Color.clear");
            v.m(format!("frame(width: {}, height: {})", num(n.layout.bounds.width), num(n.layout.bounds.height)));
            v.comments.push("A mask: the layers above it show through it.".into());
            return v;
        }
        let size = (n.layout.bounds.width, n.layout.bounds.height);
        let linked = n.component.as_ref().filter(|c| c.import.is_some());
        let mut notes = super::native_notes(n, linked.is_some());
        let mut v = if let Some(c) = linked {
            self.component(c)
        } else {
            match n.kind {
                IrKind::Text => self.text(n, &mut notes),
                IrKind::Image => {
                    let img = n.image.as_ref();
                    let hash = img.map(|i| i.hash.as_str()).unwrap_or("");
                    notes.push(image_note(hash, self.opts));
                    let decorative = n.semantics.as_ref().and_then(|s| s.label.as_ref()).is_none();
                    let mut v = View::new(if decorative {
                        format!("Image(decorative: {})", swift_string(hash))
                    } else {
                        format!("Image({})", swift_string(hash))
                    });
                    v.m("resizable()");
                    v.m(if img.is_some_and(|i| i.scale_mode == IrImageScale::Fit) {
                        "scaledToFit()"
                    } else {
                        "scaledToFill()"
                    });
                    v
                }
                IrKind::Vector => self.vector(n, &mut notes),
                IrKind::Stack | IrKind::Grid if n.layout.auto_layout.is_some() => self.container(n, &mut notes),
                _ if n.children.is_empty() => self.shape(n, &mut notes),
                _ => {
                    let kids = self.free_children(n);
                    View::block("ZStack(alignment: .topLeading)", kids)
                }
            }
        };

        // Own size, look and semantics.
        if (n.kind == IrKind::Stack
            || n.kind == IrKind::Grid
            || (n.kind == IrKind::ComponentRef && linked.is_none() && n.layout.auto_layout.is_some()))
            && let Some(al) = &n.layout.auto_layout
        {
            let room = if al.strokes_in_layout { native::stroke_room(n, true) } else { [0.0; 4] };
            padding(&mut v, al, room, self.rtl);
        }
        // Cross-axis Fill children of a hugging stack stretch to the tallest / widest sibling.
        if let Some(al) = n.layout.auto_layout.as_ref().filter(|al| al.mode != IrLayoutMode::Grid && linked.is_none()) {
            let row = al.mode == IrLayoutMode::Horizontal;
            let hugs = if row { n.layout.sizing.y } else { n.layout.sizing.x } == IrSizing::Hug;
            let stretch = n.children.iter().any(|c| {
                c.layout.position == IrPosition::Flow
                    && (if row { c.layout.sizing.y } else { c.layout.sizing.x }) == IrSizing::Fill
            });
            if hugs && stretch {
                v.m(if row {
                    "fixedSize(horizontal: false, vertical: true)"
                } else {
                    "fixedSize(horizontal: true, vertical: false)"
                });
            }
        }
        self.frame(&mut v, n);
        // Absolute children of auto-layout containers float above the flow (a mask out of the
        // flow draws nothing and takes no place), under the clip and the stroke, as the canvas
        // draws them.
        let floating: Vec<&IrNode> =
            n.children.iter().filter(|c| c.layout.position == IrPosition::Absolute && c.mask.is_none()).collect();
        if n.layout.auto_layout.is_some() && !floating.is_empty() && linked.is_none() {
            let kids: Vec<View> = floating.into_iter().map(|c| self.view(c, Some(n))).collect();
            v.mods.push(Mod::Block("overlay(alignment: .topLeading)".into(), kids));
        }
        let boxy = matches!(n.kind, IrKind::Stack | IrKind::Grid | IrKind::ComponentRef)
            || (n.kind == IrKind::Box && !n.children.is_empty());
        if boxy && linked.is_none() {
            let shape = n
                .style
                .corner_radius
                .as_ref()
                .map(|_| shape_expr(n))
                .or((n.shape == IrShape::Ellipse).then(|| "Ellipse()".into()));
            for p in n.style.fills.iter().rev() {
                let m = self.fill_mod(p, shape.as_deref(), size, &mut notes);
                v.mods.push(m);
            }
            if n.style.clips_content {
                v.m(match &shape {
                    Some(s) => format!("clipShape({s})"),
                    None => "clipped()".into(),
                });
            }
            self.stroke_overlay(&mut v, n, &mut notes);
        }
        if n.kind == IrKind::Image {
            if let Some(r) = &n.style.corner_radius {
                v.m(format!("clipShape({})", rounded(&number(r))));
            } else if n.shape == IrShape::Ellipse {
                v.m("clipShape(Ellipse())");
            } else {
                v.m("clipped()");
            }
            self.stroke_overlay(&mut v, n, &mut notes);
        }
        // As the canvas merges them (vangogh-render `image_filter`): inner shadows over the layer
        // and its children, drop shadows under it, then the layer blur over all of it.
        for e in &n.style.effects {
            if let IrEffect::InnerShadow { color, x, y, blur, spread } = e {
                match n.kind {
                    IrKind::Text => notes.push("Inner shadows on text are not exported to SwiftUI.".into()),
                    // Drawn by `vector`, inside its area.
                    IrKind::Vector => {}
                    _ => self.inner_shadow(&mut v, &shape_expr(n), true, (color, *x, *y, *blur, *spread)),
                }
            }
        }
        // A shadow is cast from the whole layer, as one picture (unflattened, SwiftUI casts one
        // from each part it draws); spread shadows grow the shape and are drawn behind it.
        let shapes = !matches!(n.kind, IrKind::Text | IrKind::Vector);
        let drops: Vec<_> = n
            .style
            .effects
            .iter()
            .filter_map(|e| match e {
                IrEffect::DropShadow { color, x, y, blur, spread, .. } => Some((color, *x, *y, *blur, *spread)),
                _ => None,
            })
            .collect();
        let (spread, cast): (Vec<_>, Vec<_>) = drops.iter().partition(|d| d.4 != 0.0 && shapes);
        if !cast.is_empty() && n.kind != IrKind::Text {
            v.m("compositingGroup()");
        }
        for (color, x, y, blur, s) in &cast {
            if *s != 0.0 {
                notes.push("Shadow spread is not exported for text and vectors in SwiftUI.".into());
            }
            v.m(format!(
                "shadow(color: {}, radius: {}, x: {}, y: {})",
                color_value(color),
                num(blur / 2.0),
                num(*x),
                num(*y)
            ));
        }
        if cast.len() > 1 {
            notes.push("SwiftUI casts each of these shadows after the first from the ones before it too.".into());
        }
        for (color, x, y, blur, s) in &spread {
            let mut sh = View::new(format!("{}.inset(by: {})", shape_expr(n), num(-s)));
            sh.m(format!("fill({})", color_value(color)));
            if *blur > 0.0 {
                sh.m(format!("blur(radius: {})", num(blur / 2.0)));
            }
            if *x != 0.0 || *y != 0.0 {
                sh.m(format!("offset(x: {}, y: {})", num(*x), num(*y)));
            }
            v.mods.push(Mod::Block("background".into(), vec![sh]));
        }
        let filled = shapes || n.vector.as_ref().is_some_and(|v| v.fill_path.is_some());
        if !drops.is_empty() && filled && !n.opaque() && n.image.is_none() {
            notes.push(if spread.is_empty() {
                "This layer isn't opaque: its shadow shows under it here; the canvas leaves it out there.".into()
            } else {
                "This layer isn't opaque: its spread shadow is cast from its shape here, and on the canvas from what it draws.".into()
            });
        }
        for e in &n.style.effects {
            match e {
                IrEffect::LayerBlur { blur } => v.m(format!("blur(radius: {})", num(blur / 2.0))),
                IrEffect::BackgroundBlur { .. } => {
                    notes.push("Background blur approximated by a material.".into());
                    v.m("background(.ultraThinMaterial)");
                }
                IrEffect::DropShadow { .. } | IrEffect::InnerShadow { .. } => {}
            }
        }
        // Opacity and blending apply to the layer as a whole (vangogh-render: a layer of its own);
        // unflattened, SwiftUI applies them to each part it draws.
        let parts =
            !drops.is_empty() || !n.children.is_empty() || n.style.fills.len() + n.style.stroke.iter().count() > 1;
        let flat = v.mods.last().is_some_and(|m| matches!(m, Mod::Line(p) if p == "compositingGroup()"));
        if (n.style.opacity.is_some() || n.style.blend_mode.is_some()) && n.kind != IrKind::Text && parts && !flat {
            v.m("compositingGroup()");
        }
        if let Some(o) = &n.style.opacity {
            v.m(format!("opacity({})", number(o)));
        }
        if let Some(b) = n.style.blend_mode {
            let name = serde_json::to_value(b).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default();
            v.m(format!("blendMode(.{name})"));
        }
        let sem = n.semantics.clone().unwrap_or_default();
        if sem.role == Some(IrRole::Presentation) {
            v.m("accessibilityHidden(true)");
        } else {
            // A widget drawn from layers is one element: its parts' text and images merged.
            if sem.role.is_some_and(IrRole::is_widget) {
                v.m("accessibilityElement(children: .combine)");
            }
            if sem.role == Some(IrRole::Heading) {
                v.m("accessibilityAddTraits(.isHeader)");
            }
            if let Some(l) = sem.label.as_ref().filter(|_| n.kind != IrKind::Image) {
                v.m(format!("accessibilityLabel({})", swift_string(l)));
            }
            match sem.role {
                Some(IrRole::Checkbox | IrRole::Switch) => v.m("accessibilityAddTraits(.isToggle)"),
                Some(IrRole::Radio | IrRole::Tab | IrRole::MenuItem) => v.m("accessibilityAddTraits(.isButton)"),
                Some(IrRole::Slider) => v.m("accessibilityAdjustableAction { _ in }"),
                Some(IrRole::Dialog) => v.m("accessibilityAddTraits(.isModal)"),
                _ => {}
            }
        }
        if matches!(sem.role, Some(IrRole::Button) | Some(IrRole::Link)) {
            let is_link = sem.role == Some(IrRole::Link);
            let label = std::mem::replace(&mut v, View::new(""));
            v = View::block("Button(action: {})", vec![label]);
            v.m("buttonStyle(.plain)");
            if is_link {
                v.m("accessibilityAddTraits(.isLink)");
            }
        }

        // In an auto layout each layer above a mask is masked on its own (out of one, they are
        // grouped: `free_children`).
        if let Some(p) = parent.filter(|p| p.layout.auto_layout.is_some())
            && let Some(m) = p.mask_for(n)
        {
            self.mask(&mut v, (n.layout.bounds.x, n.layout.bounds.y), m);
            if n.layout.transformed() {
                notes.push("The mask is placed as if this layer were upright.".into());
            }
            notes.extend(super::masked_apart(p, m, n));
        }
        match n.layout.direction {
            Some(IrDirection::Rtl) => v.m("environment(\\.layoutDirection, .rightToLeft)"),
            Some(IrDirection::Ltr) => v.m("environment(\\.layoutDirection, .leftToRight)"),
            None => {}
        }

        // Outside the layer's own direction (written only where it differs): the parent's.
        let outer_rtl = if n.layout.direction.is_some() { !self.rtl } else { self.rtl };
        // A stroke outside the box pushes its neighbours in a strokes-in-layout parent.
        if n.layout.position == IrPosition::Flow
            && parent.and_then(|p| p.layout.auto_layout.as_ref()).is_some_and(|al| al.strokes_in_layout)
        {
            let [t, r, b, l] = native::stroke_room(n, false);
            if [t, r, b, l].iter().any(|v| *v > 0.0) {
                let (l, r) = if outer_rtl { (r, l) } else { (l, r) };
                v.m(format!(
                    "padding(EdgeInsets(top: {}, leading: {}, bottom: {}, trailing: {}))",
                    num(t),
                    num(l),
                    num(b),
                    num(r)
                ));
            }
        }

        // Placement in the parent.
        if n.layout.flip_x {
            v.m("scaleEffect(x: -1, y: 1, anchor: .topLeading)");
        }
        if n.layout.skew != 0.0 {
            // About the top-left corner: x moves by tan(skew) × y.
            v.m(format!(
                "transformEffect(CGAffineTransform(a: 1, b: 0, c: {}, d: 1, tx: 0, ty: 0))",
                num_prec(n.layout.skew.to_radians().tan(), 4)
            ));
        }
        if n.layout.rotation != 0.0 {
            v.m(format!("rotationEffect(.degrees({}), anchor: .topLeading)", num(n.layout.rotation)));
        }
        // A rotated, skewed or mirrored layer takes the room of its bounding box in a stack.
        let [t, r, b, l] = n.layout.turned_room();
        if [t, r, b, l] != [0.0; 4] {
            let (l, r) = if outer_rtl { (r, l) } else { (l, r) };
            v.m(format!(
                "padding(EdgeInsets(top: {}, leading: {}, bottom: {}, trailing: {}))",
                num(t),
                num(l),
                num(b),
                num(r)
            ));
        }
        if n.layout.position == IrPosition::Absolute && parent.is_some() {
            let b = n.layout.bounds;
            if b.x != 0.0 || b.y != 0.0 {
                v.m(format!("offset(x: {}, y: {})", num(b.x), num(b.y)));
            }
            if n.layout.constraints != IrAxes::splat(IrConstraint::Min) {
                notes.push("Constraints are not exported to SwiftUI; positioned from the top-left.".into());
            }
        }
        if n.layout.position == IrPosition::Flow
            && let Some(al) = parent.and_then(|p| p.layout.auto_layout.as_ref())
            && al.mode != IrLayoutMode::Grid
            && n.layout.align_self.is_some_and(|a| a != al.cross_align)
        {
            notes.push("Per-item alignment is not exported; wrap the item in a frame with an alignment.".into());
        }
        v.comments.extend(notes);
        v
    }

    fn component(&mut self, c: &IrComponent) -> View {
        let args: Vec<String> = c
            .props
            .iter()
            .map(|(k, v)| {
                let val = match v {
                    IrPropValue::Text { value } => swift_string(value),
                    IrPropValue::Number { value } => num_prec(*value, 6),
                    IrPropValue::Boolean { value } => value.to_string(),
                    IrPropValue::Variant { value } => format!(".{}", swift_ident(value)),
                };
                format!("{}: {val}", swift_ident(k))
            })
            .collect();
        View::new(format!("{}({})", type_name(&c.name, "Component"), args.join(", ")))
    }

    fn text(&mut self, n: &IrNode, notes: &mut Vec<String>) -> View {
        let empty = IrText { content: String::new(), runs: Vec::new(), paragraphs: Vec::new() };
        let text = n.text.as_ref().unwrap_or(&empty);
        let Some(t) = &n.style.text else {
            return View::new(format!("Text(verbatim: {})", swift_string(&text.content)));
        };
        let blocks = !text.paragraphs.is_empty() || (t.paragraph_spacing > 0.0 && text.content.contains('\n'));
        // Ranges styled differently are an `AttributedString` in which every range has its font.
        let attributed = !text.runs.is_empty();
        let mut v = if blocks {
            self.paragraph_stack(n, t, text, notes)
        } else {
            self.styled_text(n, t, &text.pieces(), attributed, notes)
        };
        if t.paragraph_indent != 0.0 && !text.paragraphs.iter().any(|p| p.marker.is_some()) {
            notes.push("First-line indent is not exported to SwiftUI.".into());
        }
        let tnum = t.features.get("tnum").is_some_and(|v| *v > 0);
        // Styled ranges take the view's font, weight and slant from its font alone.
        let variable = (!attributed)
            .then(|| self.variable_font(&t.font_family, &number(&t.font_size), t.font_weight, t.italic, &t.variations))
            .flatten();
        let mut font = if attributed {
            self.run_font(t, &IrRunStyle::default())
        } else {
            variable
                .clone()
                .unwrap_or_else(|| format!(".custom({}, size: {})", swift_string(&t.font_family), number(&t.font_size)))
        };
        if !attributed && t.case == IrTextCase::SmallCaps {
            font.push_str(".smallCaps()");
        }
        if !attributed && tnum {
            font.push_str(".monospacedDigit()");
        }
        v.m(format!("font({font})"));
        // A variable font holds its weight and slant.
        let w = weight_name(t.font_weight);
        if w != "regular" && !attributed && variable.is_none() {
            v.m(format!("fontWeight(.{w})"));
        }
        if t.italic && !attributed && variable.is_none() {
            v.m("italic()");
        }
        if let Some(ls) = &t.letter_spacing {
            v.m(format!("kerning({})", number(ls)));
        }
        if let Some(lh) = &t.line_height {
            let extra = lh.value() - crate::ir::AUTO_LINE_HEIGHT * t.font_size.value();
            if extra.abs() >= 0.5 {
                notes.push(format!("Line height {} approximated with line spacing.", num(lh.value())));
                v.m(format!("lineSpacing({})", num(extra.max(0.0))));
            }
        }
        match (t.align, self.rtl) {
            (IrTextAlign::Center, _) => v.m("multilineTextAlignment(.center)"),
            (IrTextAlign::Right, false) | (IrTextAlign::Left, true) => v.m("multilineTextAlignment(.trailing)"),
            _ => {}
        }
        match n.style.fills.last() {
            Some(p) => v.m(format!(
                "foregroundStyle({})",
                paint(p, (n.layout.bounds.width, n.layout.bounds.height), self.opts, notes)
            )),
            None => v.m("foregroundStyle(.clear)"),
        }
        if n.style.fills.len() > 1 {
            notes.push("Only the top text paint is exported.".into());
        }
        if let Some(d) = t.decoration.filter(|d| d.line != IrDecorationLine::None && !attributed) {
            let pattern = line_pattern(&d, notes);
            let what = if d.line == IrDecorationLine::Underline { "underline" } else { "strikethrough" };
            v.m(if pattern == ".solid" { format!("{what}()") } else { format!("{what}(pattern: {pattern})") });
        }
        if t.features.keys().any(|k| k != "tnum")
            || text.runs.iter().any(|r| r.style.features.as_ref().is_some_and(|f| f.keys().any(|k| k != "tnum")))
        {
            notes.push("OpenType features other than tabular figures (tnum) are not exported to SwiftUI.".into());
        }
        if let Some(lines) = t.max_lines {
            if blocks {
                // One `Text` per paragraph: a limit would apply to each of them.
                notes.push("Truncation across paragraphs is not exported to SwiftUI.".into());
            } else {
                v.m(format!("lineLimit({lines})"));
                notes.push(
                    "Truncated: SwiftUI may end the last line inside a word, the canvas after a whole word.".into(),
                );
            }
        }
        if t.resize == IrTextResize::AutoWidth {
            v.m("fixedSize()");
        } else if t.resize == IrTextResize::AutoHeight {
            v.m("fixedSize(horizontal: false, vertical: true)");
        }
        v
    }

    /// The content as one block per paragraph, `paragraphSpacing` apart, list items with their
    /// marker right-aligned `0.5` em before content indented `(indent + 1) × 1.5` em (the canvas's
    /// list layout).
    fn paragraph_stack(&mut self, n: &IrNode, t: &IrTextStyle, text: &IrText, notes: &mut Vec<String>) -> View {
        let size = t.font_size.value();
        let gap = size * LIST_GAP_EM;
        let attributed = !text.runs.is_empty();
        let mut rows = Vec::new();
        for (i, pieces) in text.paragraph_pieces().iter().enumerate() {
            let content = if pieces.is_empty() {
                View::new("Text(verbatim: \" \")")
            } else {
                self.styled_text(n, t, pieces, attributed, notes)
            };
            let para = text.paragraphs.get(i);
            let Some(marker) = para.and_then(|p| p.marker.as_deref()) else {
                rows.push(content);
                continue;
            };
            let left = (f64::from(para.map_or(0, |p| p.indent)) + 1.0) * size * LIST_INDENT_EM;
            // The marker takes the style of the paragraph's first character, in its own case.
            let mut m = View::new(format!("Text(verbatim: {})", swift_string(marker)));
            if let Some(r) = text.marker_style(i) {
                if font_changes(r) {
                    m.m(format!("font({})", self.run_font(t, r)));
                }
                match r.fills.as_deref() {
                    // No visible paint: it isn't seen, as on the canvas.
                    Some([]) => m.m("foregroundStyle(.clear)"),
                    Some([.., p]) => m.m(format!(
                        "foregroundStyle({})",
                        paint(p, (n.layout.bounds.width, n.layout.bounds.height), self.opts, notes)
                    )),
                    None => {}
                }
            }
            m.m(format!("frame(width: {}, alignment: .trailing)", num((left - gap).max(1.0))));
            rows.push(View::block(
                format!("HStack(alignment: .firstTextBaseline, spacing: {})", num(gap)),
                vec![m, content],
            ));
        }
        let align = match (t.align, self.rtl) {
            (IrTextAlign::Center, _) => ".center",
            (IrTextAlign::Right, false) | (IrTextAlign::Left, true) => ".trailing",
            _ => ".leading",
        };
        View::block(format!("VStack(alignment: {align}, spacing: {})", num(t.paragraph_spacing)), rows)
    }

    /// Text of one style, or (`attributed`) an `AttributedString` built by a function after the
    /// view, every range with its font, so the view's own font modifiers can't override a range's.
    fn styled_text(
        &mut self,
        n: &IrNode,
        t: &IrTextStyle,
        pieces: &[(&str, Option<&IrRunStyle>)],
        attributed: bool,
        notes: &mut Vec<String>,
    ) -> View {
        let mut prev: Option<char> = None;
        let mut shown = Vec::with_capacity(pieces.len());
        for (text, style) in pieces {
            let case = style.and_then(|r| r.case).unwrap_or(t.case);
            shown.push(case.apply(text, prev));
            prev = text.chars().last().or(prev);
        }
        if !attributed {
            return View::new(format!("Text(verbatim: {})", swift_string(&shown.concat())));
        }
        let own = pieces.iter().any(|(_, r)| r.is_some_and(|r| r.decoration.is_some()));
        let mut body = String::from("    var text = AttributedString()\n");
        let mut k = 0;
        for ((_, style), chars) in pieces.iter().zip(&shown) {
            let run = IrRunStyle::default();
            let r = style.unwrap_or(&run);
            let mut attrs: Vec<String> = Vec::new();
            if font_changes(r) {
                attrs.push(format!("swiftUI.font = {}", self.run_font(t, r)));
            }
            if let Some(ls) = r.letter_spacing {
                attrs.push(format!("swiftUI.kern = {}", num(ls)));
            }
            if r.fills.as_ref().is_some_and(|f| f.is_empty()) {
                // No visible paint: it isn't seen, as on the canvas.
                attrs.push("swiftUI.foregroundColor = .clear".into());
            }
            if let Some(p) = r.fills.as_ref().and_then(|f| f.last()) {
                let color = match p {
                    IrPaint::Solid { color } => Some(color_value(color)),
                    IrPaint::Gradient { stops, .. } => {
                        notes.push("A gradient on part of a text is exported as its first color.".into());
                        stops.first().map(|s| color(s.color))
                    }
                    IrPaint::Image { .. } => {
                        notes.push("An image on part of a text is not exported.".into());
                        None
                    }
                };
                if let Some(c) = color {
                    attrs.push(format!("swiftUI.foregroundColor = {c}"));
                }
            }
            let decoration = if own { r.decoration.or(t.decoration) } else { t.decoration };
            if let Some(d) = decoration.filter(|d| d.line != IrDecorationLine::None) {
                let key = if d.line == IrDecorationLine::Underline { "underlineStyle" } else { "strikethroughStyle" };
                let pattern = line_pattern(&d, notes);
                attrs.push(format!("swiftUI.{key} = Text.LineStyle(pattern: {pattern})"));
            }
            match r.link.as_deref() {
                Some(l) if l.starts_with('#') => notes.push("Links to layers are not exported to SwiftUI.".into()),
                Some(l) => attrs.push(format!("link = URL(string: {})", swift_string(l))),
                None => {}
            }
            if attrs.is_empty() {
                body.push_str(&format!("    text += AttributedString({})\n", swift_string(chars)));
                continue;
            }
            k += 1;
            body.push_str(&format!("    var run{k} = AttributedString({})\n", swift_string(chars)));
            for a in attrs {
                body.push_str(&format!("    run{k}.{a}\n"));
            }
            body.push_str(&format!("    text += run{k}\n"));
        }
        let base = type_name(&n.name, "Text");
        let mut chars = base.chars();
        let lower: String = chars.next().map(|c| c.to_lowercase().chain(chars).collect()).unwrap_or_default();
        let name = self.shape_names.get(&format!("{lower}Text"));
        self.shapes.push(format!(
            "/// The styled text of \"{}\".\nprivate func {name}() -> AttributedString {{\n{body}    return text\n}}\n",
            line_comment(&n.name)
        ));
        View::new(format!("Text({name}())"))
    }

    fn shape(&mut self, n: &IrNode, notes: &mut Vec<String>) -> View {
        let size = (n.layout.bounds.width, n.layout.bounds.height);
        let shape = shape_expr(n);
        // A picture (an image fill that doesn't tile) is a view behind the shape.
        if n.style
            .fills
            .iter()
            .any(|p| matches!(p, IrPaint::Image { scale_mode, .. } if *scale_mode != IrImageScale::Tile))
        {
            let mut v = View::new("Color.clear");
            for p in n.style.fills.iter().rev() {
                let m = self.fill_mod(p, Some(&shape), size, notes);
                v.mods.push(m);
            }
            self.stroke_overlay(&mut v, n, notes);
            return v;
        }
        let fills: Vec<String> = n.style.fills.iter().map(|p| paint(p, size, self.opts, notes)).collect();
        let mut v = match fills.first() {
            Some(first) => {
                let mut v = View::new(shape.clone());
                v.m(format!("fill({first})"));
                for f in &fills[1..] {
                    v.m(format!("overlay({shape}.fill({f}))"));
                }
                v
            }
            None => View::new("Color.clear"),
        };
        if fills.is_empty() && n.style.stroke.is_some() {
            // The stroke is the shape.
            if let Some(s) = self.stroke_view(n, notes) {
                v = s;
            }
        } else {
            self.stroke_overlay(&mut v, n, notes);
        }
        v
    }

    /// One fill of a box, behind it: a `ShapeStyle` background, or a picture (an image fill
    /// that doesn't tile) scaled as designed and clipped to the shape.
    fn fill_mod(&mut self, p: &IrPaint, shape: Option<&str>, size: (f64, f64), notes: &mut Vec<String>) -> Mod {
        if let IrPaint::Image { hash, scale_mode, opacity, .. } = p
            && *scale_mode != IrImageScale::Tile
        {
            notes.push(image_note(hash, self.opts));
            let mut img = View::new(format!("Image({})", swift_string(hash)));
            img.m("resizable()");
            img.m(if *scale_mode == IrImageScale::Fit { "scaledToFit()" } else { "scaledToFill()" });
            if *opacity < 1.0 {
                img.m(format!("opacity({})", num_prec(*opacity, 3)));
            }
            let mut v = View::new("Color.clear");
            v.mods.push(Mod::Block("overlay".into(), vec![img]));
            v.m(match shape {
                Some(s) => format!("clipShape({s})"),
                None => "clipped()".into(),
            });
            return Mod::Block("background".into(), vec![v]);
        }
        let ps = paint(p, size, self.opts, notes);
        Mod::Line(match shape {
            Some(s) => format!("background({ps}, in: {s})"),
            None => format!("background({ps})"),
        })
    }

    /// `strokeBorder` (inside), `stroke` (center) or an outset stroke, as a view; per-side and
    /// dashed strokes as the canvas draws them ([`Self::box_stroke`]).
    fn stroke_view(&mut self, n: &IrNode, notes: &mut Vec<String>) -> Option<View> {
        let s = n.style.stroke.as_ref()?;
        let size = (n.layout.bounds.width, n.layout.bounds.height);
        let p = paint(s.paints.last()?, size, self.opts, notes);
        if let Some(b) = native::box_stroke(n, false) {
            return Some(self.box_stroke(&b, s, &p));
        }
        let w = number(&s.weight);
        let style = stroke_style(s, &w);
        let shape = shape_expr(n);
        Some(match s.align {
            IrStrokeAlign::Inside => View::new(format!("{shape}.strokeBorder({p}, {style})")),
            IrStrokeAlign::Center => View::new(format!("{shape}.stroke({p}, {style})")),
            IrStrokeAlign::Outside => {
                let half = num(s.weight.value() / 2.0);
                let outer = match (n.shape, &n.style.corner_radius) {
                    (IrShape::Ellipse, _) => "Ellipse()".to_string(),
                    (_, Some(r)) => rounded(&num(r.value() + s.weight.value() / 2.0)),
                    _ => "Rectangle()".into(),
                };
                let mut v = View::new(format!("{outer}.stroke({p}, {style})"));
                v.m(format!("padding(-{half})"));
                v
            }
        })
    }

    /// A stroke `strokeBorder` can't draw as the canvas does, from explicit outlines over the box
    /// ([`native::box_stroke`]).
    fn box_stroke(&mut self, b: &BoxStroke, s: &IrStroke, p: &str) -> View {
        match b {
            BoxStroke::Ring { outer, inner: Some(inner) } => {
                self.helpers.insert(Helper::StrokeRing);
                let (o, i) = (self.outline(outer), self.outline(inner));
                let one = format!("StrokeRing(outer: {o}, inner: {i})");
                let mut v = View::new(if one.len() <= 80 {
                    one
                } else {
                    format!("StrokeRing(\n    outer: {o},\n    inner: {i}\n)")
                });
                v.m(format!("fill({p}, style: FillStyle(eoFill: true))"));
                v
            }
            BoxStroke::Ring { outer, inner: None } => {
                let mut v = View::new(self.outline(outer));
                v.m(format!("fill({p})"));
                v
            }
            BoxStroke::Sides { outer, lines } => {
                self.helpers.insert(Helper::Segment);
                let kids = lines
                    .iter()
                    .map(|l| {
                        let mut v = View::new(format!(
                            "Segment(\n    from: {}, fromOffset: {},\n    to: {}, toOffset: {}\n)",
                            unit_point(l.from.unit[0], l.from.unit[1]),
                            size(l.from.offset[0], l.from.offset[1]),
                            unit_point(l.to.unit[0], l.to.unit[1]),
                            size(l.to.offset[0], l.to.offset[1]),
                        ));
                        v.m(format!("stroke({p}, {})", dash_style(l.weight, &s.dashes)));
                        v
                    })
                    .collect();
                let mut v = View::block("ZStack", kids);
                v.m(format!("clipShape({})", self.outline(outer)));
                v
            }
            BoxStroke::Traced { path, width, align } => {
                let shape = match path {
                    native::Path::Oval => {
                        self.helpers.insert(Helper::OvalOutline);
                        "OvalOutline()".to_string()
                    }
                    native::Path::Rounded(o) => self.outline(o),
                };
                let mut v = View::new(shape.clone());
                v.m(format!("stroke({p}, {})", stroke_style(s, &num(*width))));
                match align {
                    IrStrokeAlign::Inside => v.m(format!("clipShape({shape})")),
                    IrStrokeAlign::Outside => {
                        self.helpers.insert(Helper::Around);
                        let around = format!(
                            "Around(shape: {shape}, margin: {}).fill(style: FillStyle(eoFill: true))",
                            num(*width)
                        );
                        v.mods.push(Mod::Block("mask".into(), vec![View::new(around)]));
                    }
                    IrStrokeAlign::Center => {}
                }
                v
            }
        }
    }

    fn outline(&mut self, o: &Outline) -> String {
        self.helpers.insert(Helper::RoundedOutline);
        let mut args = Vec::new();
        if o.insets != [0.0; 4] {
            args.push(format!("insets: [{}]", o.insets.iter().map(|v| num(*v)).collect::<Vec<_>>().join(", ")));
        }
        let [r, _] = o.radii[0];
        if o.radii.iter().all(|c| *c == [r, r]) {
            args.push(format!("radius: {}", num(r)));
        } else {
            args.push(format!("radii: [{}]", o.radii.iter().map(|[x, y]| size(*x, *y)).collect::<Vec<_>>().join(", ")));
        }
        format!("RoundedOutline({})", args.join(", "))
    }

    /// The children of `n`, placed freely: a mask isn't drawn, and the layers above it (up to the
    /// next mask) show through it as one picture, as the canvas draws them.
    fn free_children(&mut self, n: &IrNode) -> Vec<View> {
        let mut out = Vec::new();
        let mut i = 0;
        while i < n.children.len() {
            let c = &n.children[i];
            if c.mask.is_none() {
                out.push(self.view(c, Some(n)));
                i += 1;
                continue;
            }
            let end = (i + 1..n.children.len()).find(|&k| n.children[k].mask.is_some()).unwrap_or(n.children.len());
            let kids: Vec<View> = n.children[i + 1..end].iter().map(|k| self.view(k, Some(n))).collect();
            i = end;
            if kids.is_empty() {
                continue;
            }
            let mut group = View::block("ZStack(alignment: .topLeading)", kids);
            group.comments.push("Masked: these layers show through the mask as one picture.".into());
            self.mask(&mut group, (0.0, 0.0), c);
            out.push(group);
        }
        out
    }

    /// `v`, placed at `at` in the parent of mask `m`, shown through it (vangogh-render
    /// `draw_mask`), the mask placed in `v`'s upright frame.
    fn mask(&mut self, v: &mut View, at: (f64, f64), m: &IrNode) {
        let mut mv = self.view(&native::mask_drawing(m), None);
        if m.mask == Some(IrMaskKind::Luminance) {
            // Over opaque black, as one picture, a soft or see-through part of the mask is as dark
            // as it is faint: its opacity × brightness, as the canvas, however the filter treats opacity.
            let b = m.layout.bounds;
            let [l, t, r, bottom] = m.layout.turned_box(b.width, b.height);
            let turned = (-l).max(-t).max(r - b.width).max(bottom - b.height).max(0.0);
            let reach = (native::reach(m) + turned).ceil();
            mv.m(if reach > 0.0 {
                format!("background(Color.black.padding({}))", num(-reach))
            } else {
                "background(Color.black)".into()
            });
            mv.m("compositingGroup()");
            mv.m("luminanceToAlpha()");
        }
        let (dx, dy) = (m.layout.bounds.x - at.0, m.layout.bounds.y - at.1);
        if dx != 0.0 || dy != 0.0 {
            mv.m(format!("offset(x: {}, y: {})", num(dx), num(dy)));
        }
        v.mods.push(Mod::Block("mask(alignment: .topLeading)".into(), vec![mv]));
    }

    /// An inner shadow as the canvas draws it: everything outside `shape` (inset by the spread),
    /// blurred, offset and kept inside the shape, over the layer. `insettable`: `shape` is a
    /// built-in shape that can be inset.
    fn inner_shadow(
        &mut self,
        v: &mut View,
        shape: &str,
        insettable: bool,
        e: (&StyleValue<Color>, f64, f64, f64, f64),
    ) {
        let (color, x, y, blur, spread) = e;
        self.helpers.insert(Helper::Around);
        let hole =
            if spread != 0.0 && insettable { format!("{shape}.inset(by: {})", num(spread)) } else { shape.into() };
        // Far enough out that the blur of the outer edge stays outside the shape.
        let margin = (x.abs().max(y.abs()) + 1.5 * blur + spread.abs()).ceil() + 1.0;
        let mut s = View::new(format!("Around(shape: {hole}, margin: {})", num(margin)));
        s.m(format!("fill({}, style: FillStyle(eoFill: true))", color_value(color)));
        if blur > 0.0 {
            s.m(format!("blur(radius: {})", num(blur / 2.0)));
        }
        if x != 0.0 || y != 0.0 {
            s.m(format!("offset(x: {}, y: {})", num(x), num(y)));
        }
        s.m(format!("clipShape({shape})"));
        v.mods.push(Mod::Block("overlay".into(), vec![s]));
    }

    fn stroke_overlay(&mut self, v: &mut View, n: &IrNode, notes: &mut Vec<String>) {
        if let Some(s) = self.stroke_view(n, notes) {
            v.mods.push(Mod::Block("overlay".into(), vec![s]));
        }
    }

    fn frame(&mut self, v: &mut View, n: &IrNode) {
        let l = &n.layout;
        let b = l.bounds;
        let text_hug = |s: IrSizing| s == IrSizing::Hug && n.kind == IrKind::Text && !self.opts.pin_text_size;
        let align = match (&l.auto_layout, n.kind) {
            (Some(al), _) if al.mode == IrLayoutMode::Vertical => {
                alignment(al.cross_align, main_as_align(al.main_align))
            }
            (Some(al), _) if al.mode == IrLayoutMode::Horizontal => {
                alignment(main_as_align(al.main_align), al.cross_align)
            }
            (Some(_), _) => ".topLeading",
            (None, IrKind::Text) => {
                let t = n.style.text.as_ref();
                let h = match (t.map(|t| t.align), self.rtl) {
                    (Some(IrTextAlign::Center), _) => IrAlign::Center,
                    (Some(IrTextAlign::Right), false) | (Some(IrTextAlign::Left), true) => IrAlign::End,
                    _ => IrAlign::Start,
                };
                let v = match t.filter(|t| t.resize == IrTextResize::Fixed).map(|t| t.align_v) {
                    Some(IrTextAlignV::Middle) => IrAlign::Center,
                    Some(IrTextAlignV::Bottom) => IrAlign::End,
                    _ => IrAlign::Start,
                };
                alignment(h, v)
            }
            (None, IrKind::Box) if !n.children.is_empty() => ".topLeading",
            _ => ".center",
        };
        let width = l.width.as_ref().filter(|_| l.sizing.x == IrSizing::Fixed).map_or_else(|| num(b.width), number);
        let height = l.height.as_ref().filter(|_| l.sizing.y == IrSizing::Fixed).map_or_else(|| num(b.height), number);
        let flexible = l.sizing.x == IrSizing::Fill
            || l.sizing.y == IrSizing::Fill
            || l.min.x.is_some()
            || l.min.y.is_some()
            || l.max.x.is_some()
            || l.max.y.is_some();
        let mut args: Vec<String> = Vec::new();
        if flexible {
            let mut axis = |name: &str, s: IrSizing, size: &str, min: Option<f64>, max: Option<f64>| match s {
                IrSizing::Fixed => args.push(format!("min{name}: {size}, max{name}: {size}")),
                IrSizing::Fill => {
                    if let Some(m) = min {
                        args.push(format!("min{name}: {}", num(m)));
                    }
                    args.push(format!("max{name}: {}", max.map(num).unwrap_or_else(|| ".infinity".into())));
                }
                IrSizing::Hug => {
                    if let Some(m) = min {
                        args.push(format!("min{name}: {}", num(m)));
                    }
                    if let Some(m) = max {
                        args.push(format!("max{name}: {}", num(m)));
                    }
                }
            };
            axis("Width", if text_hug(l.sizing.x) { IrSizing::Hug } else { l.sizing.x }, &width, l.min.x, l.max.x);
            axis("Height", if text_hug(l.sizing.y) { IrSizing::Hug } else { l.sizing.y }, &height, l.min.y, l.max.y);
        } else {
            let fixed_x = l.sizing.x == IrSizing::Fixed
                || (l.sizing.x == IrSizing::Hug && n.kind == IrKind::Text && self.opts.pin_text_size);
            let fixed_y = l.sizing.y == IrSizing::Fixed
                || (l.sizing.y == IrSizing::Hug && n.kind == IrKind::Text && self.opts.pin_text_size);
            if fixed_x {
                args.push(format!("width: {width}"));
            }
            if fixed_y {
                args.push(format!("height: {height}"));
            }
        }
        if args.is_empty() {
            return;
        }
        if align != ".center" {
            args.push(format!("alignment: {align}"));
        }
        v.m(format!("frame({})", args.join(", ")));
    }

    fn container(&mut self, n: &IrNode, notes: &mut Vec<String>) -> View {
        let al = n.layout.auto_layout.as_ref().expect("container");
        let flow: Vec<&IrNode> = n.children.iter().filter(|c| c.layout.position == IrPosition::Flow).collect();
        if al.reverse_z && (al.mode == IrLayoutMode::Grid || n.has_absolute_children()) {
            notes.push("Canvas stacking is reversed (first item on top); use zIndex if items overlap.".into());
        }
        match al.mode {
            IrLayoutMode::Horizontal | IrLayoutMode::Vertical => {
                let row = al.mode == IrLayoutMode::Horizontal;
                if al.wrap {
                    notes.push("Wrapping is not exported; use a flow Layout for wrapping rows.".into());
                }
                let cross = match (row, al.cross_align) {
                    (true, IrAlign::Start) => ".top",
                    (true, IrAlign::Center) => ".center",
                    (true, IrAlign::End) => ".bottom",
                    (true, IrAlign::Baseline) => ".firstTextBaseline",
                    (false, IrAlign::Center) => ".center",
                    (false, IrAlign::End) => ".trailing",
                    (false, _) => ".leading",
                };
                let between = matches!(al.gap, IrGap::Auto) || al.main_align == IrMainAlign::SpaceBetween;
                let gap = match &al.gap {
                    IrGap::Fixed { value } => number(value),
                    IrGap::Auto => "0".into(),
                };
                let (gap, spacer) =
                    if between { ("0".to_string(), format!("Spacer(minLength: {gap})")) } else { (gap, String::new()) };
                let mut kids = Vec::new();
                for (i, c) in flow.iter().enumerate() {
                    if between && i > 0 {
                        kids.push(View::new(spacer.clone()));
                    }
                    let mut child = self.view(c, Some(n));
                    if al.reverse_z && flow.len() > 1 {
                        child.m(format!("zIndex({})", flow.len() - i));
                    }
                    kids.push(child);
                }
                let head = format!("{}(alignment: {cross}, spacing: {gap})", if row { "HStack" } else { "VStack" });
                View::block(head, kids)
            }
            IrLayoutMode::Grid => {
                let g = al.grid.clone();
                let (cg, rg) =
                    g.as_ref().map(|g| (number(&g.column_gap), number(&g.row_gap))).unwrap_or(("0".into(), "0".into()));
                let cols = g.as_ref().map(|g| g.columns.clone()).unwrap_or_default();
                let mut rows: std::collections::BTreeMap<u32, Vec<&IrNode>> = Default::default();
                for c in &flow {
                    let r = c.layout.grid.map(|g| g.resolved_row).unwrap_or(0);
                    rows.entry(r).or_default().push(c);
                }
                let mut row_views = Vec::new();
                for (_, mut cells) in rows {
                    cells.sort_by_key(|c| c.layout.grid.map(|g| g.resolved_column).unwrap_or(0));
                    let mut next = 0u32;
                    let mut kids = Vec::new();
                    for c in cells {
                        let gi = c.layout.grid.expect("grid children are placed");
                        for _ in next..gi.resolved_column {
                            let mut hole = View::new("Color.clear");
                            hole.m("gridCellUnsizedAxes([.horizontal, .vertical])");
                            kids.push(hole);
                        }
                        let mut v = self.view(c, Some(n));
                        match cols.get(gi.resolved_column as usize) {
                            Some(IrTrack::Fixed { value }) if gi.column.span == 1 => {
                                v.m(format!("frame(width: {}, alignment: .topLeading)", num(*value)))
                            }
                            Some(IrTrack::Fr { .. }) => v.m("frame(maxWidth: .infinity, alignment: .topLeading)"),
                            _ => {}
                        }
                        // Cell modifiers go last: the grid reads them from the row's direct children.
                        if gi.column.span > 1 {
                            v.m(format!("gridCellColumns({})", gi.column.span));
                        }
                        if c.layout.justify_self.is_some() || c.layout.align_self.is_some_and(|a| a != al.cross_align) {
                            let h = c.layout.justify_self.unwrap_or(IrAlign::Start);
                            let vv = c.layout.align_self.unwrap_or(al.cross_align);
                            let f = |a: IrAlign| match a {
                                IrAlign::Center => "0.5",
                                IrAlign::End => "1",
                                _ => "0",
                            };
                            v.m(format!("gridCellAnchor(UnitPoint(x: {}, y: {}))", f(h), f(vv)));
                        }
                        if gi.row.span > 1 {
                            v.comments.push("Row spans are not supported by SwiftUI Grid.".into());
                        }
                        next = gi.resolved_column + gi.column.span;
                        kids.push(v);
                    }
                    row_views.push(View::block("GridRow", kids));
                }
                if g.as_ref().is_some_and(|g| g.rows.iter().any(|t| !matches!(t, IrTrack::Hug))) {
                    notes.push("Grid row sizes follow their content in SwiftUI.".into());
                }
                View::block(
                    format!("Grid(alignment: .topLeading, horizontalSpacing: {cg}, verticalSpacing: {rg})"),
                    row_views,
                )
            }
        }
    }

    fn vector(&mut self, n: &IrNode, notes: &mut Vec<String>) -> View {
        let Some(vec) = &n.vector else { return View::new("Color.clear") };
        let size = (n.layout.bounds.width, n.layout.bounds.height);
        let base = type_name(&n.name, kind_word(n.kind));
        let fill_shape = vec.fill_path.as_ref().map(|d| self.shape_struct(&base, d, vec.width, vec.height));
        let stroke_shape = match (&vec.stroke_path, &vec.fill_path, &fill_shape) {
            (Some(s), Some(f), Some(fs)) if s == f => Some(fs.clone()),
            (Some(s), _, _) => Some(self.shape_struct(&base, s, vec.width, vec.height)),
            _ => None,
        };
        let fill = n.style.fills.last().map(|p| paint(p, size, self.opts, notes));
        let eo = vec.fill_rule == IrFillRule::Evenodd;
        let fill_style = if eo { ", style: FillStyle(eoFill: true)" } else { "" };
        // Inside / outside strokes (vangogh-render `stroke_shape`): twice the weight, clipped to
        // the fill area or masked to everything outside it. Without an area they are centred.
        let aligned = n
            .style
            .stroke
            .as_ref()
            .map(|s| s.align)
            .filter(|a| *a != IrStrokeAlign::Center && vec.source != IrVectorSource::Line)
            .and_then(|a| Some((a, fill_shape.clone()?)));
        let stroke = n.style.stroke.as_ref().and_then(|s| {
            let p = paint(s.paints.last()?, size, self.opts, notes);
            let w = if aligned.is_some() { num(s.weight.value() * 2.0) } else { number(&s.weight) };
            let style = stroke_style(s, &w);
            // SwiftUI's miter limit is 10, the canvas's (Skia's) 4: sharp points are beveled.
            // (A line has no corners.)
            let corners = s.join == IrStrokeJoin::Miter && vec.source != IrVectorSource::Line;
            let style = match style.strip_suffix(')') {
                Some(open) if corners && style.starts_with("style: ") => format!("{open}, miterLimit: 4)"),
                _ if corners => format!("style: StrokeStyle(lineWidth: {w}, miterLimit: 4)"),
                _ => style,
            };
            Some((format!("stroke({p}, {style})"), p, s))
        });
        let stroke_view = |this: &mut Self, ss: &str, st: &str| {
            let mut v = View::new(format!("{ss}().{st}"));
            match &aligned {
                Some((IrStrokeAlign::Inside, area)) => v.m(format!("clipShape({area}(){fill_style})")),
                Some((_, area)) => {
                    this.helpers.insert(Helper::Around);
                    let margin = n.style.stroke.as_ref().map_or(0.0, |s| s.weight.value() * 2.0);
                    let around = format!(
                        "Around(shape: {area}(), margin: {}).fill(style: FillStyle(eoFill: true))",
                        num(margin)
                    );
                    v.mods.push(Mod::Block("mask".into(), vec![View::new(around)]));
                }
                None => {}
            }
            v
        };
        let mut v = match (&fill_shape, &fill, &stroke_shape, &stroke) {
            (Some(fs), Some(f), ss, st) => {
                let mut v = View::new(format!("{fs}()"));
                v.m(format!("fill({f}{fill_style})"));
                if let (Some(ss), Some((st, _, _))) = (ss, st) {
                    let s = stroke_view(self, ss, st);
                    v.mods.push(Mod::Block("overlay".into(), vec![s]));
                }
                v
            }
            (_, _, Some(ss), Some((st, _, _))) => stroke_view(self, ss, st),
            _ => {
                notes.push("TODO: vector placeholder (no drawable geometry).".into());
                return View::new("Color.clear");
            }
        };
        // End caps: filled with the stroke's paint, or (line arrows) stroked round.
        if let Some((_, p, s)) = &stroke {
            for cap in &vec.caps {
                let cs = self.shape_struct(&format!("{base}Cap"), &cap.path, vec.width, vec.height);
                let c = if cap.filled {
                    View::new(format!("{cs}().fill({p})"))
                } else {
                    View::new(format!(
                        "{cs}().stroke({p}, style: StrokeStyle(lineWidth: {}, lineCap: .round, lineJoin: .round))",
                        number(&s.weight)
                    ))
                };
                v.mods.push(Mod::Block("overlay".into(), vec![c]));
            }
        }
        for e in &n.style.effects {
            if let IrEffect::InnerShadow { color, x, y, blur, spread } = e {
                match fill_shape.as_ref().filter(|_| fill.is_some()) {
                    Some(fs) => {
                        if *spread != 0.0 {
                            notes.push("Inner shadow spread is not exported for vectors in SwiftUI.".into());
                        }
                        self.inner_shadow(&mut v, &format!("{fs}()"), false, (color, *x, *y, *blur, *spread));
                    }
                    None => notes.push("Inner shadows on unfilled vectors are not exported to SwiftUI.".into()),
                }
            }
        }
        v
    }

    /// A `Shape` struct drawing SVG path data `d` designed at `w × h`, stretched to its frame.
    fn shape_struct(&mut self, base: &str, d: &str, w: f64, h: f64) -> String {
        let name = self.shape_names.get(&format!("{base}Shape"));
        let mut body = String::new();
        let pt = |p: vangogh_schema::Vec2| format!("CGPoint(x: {}, y: {})", num(p.x), num(p.y));
        for el in parse_svg_path(d).unwrap_or_default() {
            body.push_str(&match el {
                PathEl::MoveTo(p) => format!("        path.move(to: {})\n", pt(p)),
                PathEl::LineTo(p) => format!("        path.addLine(to: {})\n", pt(p)),
                PathEl::CubicTo(a, b, p) => {
                    format!("        path.addCurve(to: {}, control1: {}, control2: {})\n", pt(p), pt(a), pt(b))
                }
                PathEl::Close => "        path.closeSubpath()\n".into(),
            });
        }
        let sx = if w > 0.0 { format!("rect.width / {}", num(w)) } else { "1".into() };
        let sy = if h > 0.0 { format!("rect.height / {}", num(h)) } else { "1".into() };
        self.shapes.push(format!(
            "private struct {name}: Shape {{\n    func path(in rect: CGRect) -> Path {{\n        var path = Path()\n{body}        return path.applying(\n            CGAffineTransform(translationX: rect.minX, y: rect.minY).scaledBy(x: {sx}, y: {sy})\n        )\n    }}\n}}\n"
        ));
        name
    }
}

/// SwiftUI's name for a font weight.
fn weight_name(w: u16) -> &'static str {
    match w {
        0..=149 => "ultraLight",
        150..=249 => "thin",
        250..=349 => "light",
        350..=449 => "regular",
        450..=549 => "medium",
        550..=649 => "semibold",
        650..=749 => "bold",
        750..=849 => "heavy",
        _ => "black",
    }
}

/// A range changes the font.
fn font_changes(r: &IrRunStyle) -> bool {
    r.font_family.is_some()
        || r.font_size.is_some()
        || r.font_weight.is_some()
        || r.italic.is_some()
        || r.case.is_some()
        || r.features.is_some()
}

impl Emitter<'_> {
    /// The whole font of a range: the layer's with the range's changes.
    fn run_font(&mut self, t: &IrTextStyle, r: &IrRunStyle) -> String {
        let family = r.font_family.as_deref().unwrap_or(&t.font_family);
        let size = r.font_size.map_or_else(|| number(&t.font_size), num);
        let w = r.font_weight.unwrap_or(t.font_weight);
        let italic = r.italic.unwrap_or(t.italic);
        let axes = r.variations.as_ref().unwrap_or(&t.variations);
        let mut f = match self.variable_font(family, &size, w, italic, axes) {
            Some(f) => f,
            None => {
                let mut f = format!(".custom({}, size: {size})", swift_string(family));
                if w != 400 {
                    f.push_str(&format!(".weight(.{})", weight_name(w)));
                }
                if italic {
                    f.push_str(".italic()");
                }
                f
            }
        };
        if r.case.unwrap_or(t.case) == IrTextCase::SmallCaps {
            f.push_str(".smallCaps()");
        }
        if r.features.as_ref().unwrap_or(&t.features).get("tnum").is_some_and(|v| *v > 0) {
            f.push_str(".monospacedDigit()");
        }
        f
    }

    /// A font set by its variable axes, holding its weight and slant: when the download ships the
    /// family as a variable font, or the design sets axes. `.custom` would round the weight to a
    /// named one and leave the optical size to the system, which follows the text's size; the
    /// canvas keeps it at the font's default.
    fn variable_font(
        &mut self,
        family: &str,
        size: &str,
        weight: u16,
        italic: bool,
        variations: &std::collections::BTreeMap<String, f64>,
    ) -> Option<String> {
        let files: Vec<_> = self.opts.fonts.iter().filter(|f| f.family == family).collect();
        let file = files.iter().find(|f| f.italic == italic).or(files.first());
        let variable = file.is_some_and(|f| f.weight[0] != f.weight[1] || f.optical_size.is_some());
        if !variable && variations.is_empty() {
            return None;
        }
        let mut axes: std::collections::BTreeMap<String, f64> = variations.clone();
        let weight = file.map_or(weight, |f| weight.clamp(f.weight[0], f.weight[1]));
        axes.entry("wght".into()).or_insert(f64::from(weight));
        if let Some(o) = file.and_then(|f| f.optical_size) {
            axes.entry("opsz".into()).or_insert(o);
        }
        self.helpers.insert(Helper::VariableFont);
        let axes: Vec<String> = axes.iter().map(|(t, v)| format!("{}: {}", swift_string(t), num(*v))).collect();
        let italic = if italic { ", italic: true" } else { "" };
        Some(format!("variableFont({}, size: {size}{italic}, axes: [{}])", swift_string(family), axes.join(", ")))
    }
}

/// A decoration's `Text.LineStyle.Pattern`.
fn line_pattern(d: &IrDecoration, notes: &mut Vec<String>) -> &'static str {
    if d.offset.is_some() || d.thickness.is_some() {
        notes.push("Underline offset and thickness are not exported to SwiftUI.".into());
    }
    match d.style {
        IrDecorationStyle::Solid => ".solid",
        IrDecorationStyle::Dotted => ".dot",
        IrDecorationStyle::Wavy => {
            notes.push("Wavy lines are drawn solid in SwiftUI.".into());
            ".solid"
        }
    }
}

fn stroke_style(s: &IrStroke, width: &str) -> String {
    let mut parts = vec![format!("lineWidth: {width}")];
    match s.cap {
        IrStrokeCap::None => {}
        IrStrokeCap::Round => parts.push("lineCap: .round".into()),
        IrStrokeCap::Square => parts.push("lineCap: .square".into()),
    }
    match s.join {
        IrStrokeJoin::Miter => {}
        IrStrokeJoin::Round => parts.push("lineJoin: .round".into()),
        IrStrokeJoin::Bevel => parts.push("lineJoin: .bevel".into()),
    }
    if !s.dashes.is_empty() {
        parts.push(format!("dash: [{}]", s.dashes.iter().map(|d| num(*d)).collect::<Vec<_>>().join(", ")));
    }
    if parts.len() == 1 { parts.remove(0) } else { format!("style: StrokeStyle({})", parts.join(", ")) }
}

/// The stack's padding; `rtl`: leading is the right side.
/// The auto layout's padding, with the room its own stroke takes (top, right, bottom, left).
fn padding(v: &mut View, al: &IrAutoLayout, room: [f64; 4], rtl: bool) {
    let p = &al.padding;
    let side = |v: &StyleValue<f64>, extra: f64| if extra == 0.0 { number(v) } else { num(v.value() + extra) };
    let [t, r, b, l] =
        [side(&p.top, room[0]), side(&p.right, room[1]), side(&p.bottom, room[2]), side(&p.left, room[3])];
    let (l, r) = if rtl { (r, l) } else { (l, r) };
    if [&t, &r, &b, &l].iter().all(|x| x.as_str() == "0") {
        return;
    }
    if t == r && r == b && b == l {
        v.m(format!("padding({t})"));
    } else if t == b && l == r {
        if l != "0" {
            v.m(format!("padding(.horizontal, {l})"));
        }
        if t != "0" {
            v.m(format!("padding(.vertical, {t})"));
        }
    } else {
        v.m(format!("padding(EdgeInsets(top: {t}, leading: {l}, bottom: {b}, trailing: {r}))"));
    }
}

pub(crate) fn emit(ir: &IrDocument, opts: &Options) -> Vec<GeneratedFile> {
    let name = crate::emit::component_name(ir, opts);
    let view_name = if name.ends_with("View") { name.clone() } else { format!("{name}View") };
    let mut shape_names = Unique::new("");
    shape_names.reserve(&view_name);
    for h in ["RoundedOutline", "OvalOutline", "StrokeRing", "Around", "Segment", "variableFont"] {
        shape_names.reserve(h);
    }
    let mut e = Emitter { opts, shapes: Vec::new(), shape_names, helpers: Default::default(), rtl: false };
    let root = e.view(&ir.root, None);
    let mut body = String::new();
    root.render(2, &mut body);
    let mut fonts: Vec<String> = opts.unshared_fonts.iter().map(crate::assets::notice).collect();
    if !opts.fonts.is_empty() {
        let files: Vec<String> =
            opts.fonts.iter().map(|f| crate::assets::font_path(crate::Target::SwiftUi, f)).collect();
        fonts.push(format!(
            "Fonts: add {} to the app target and list {} under \"Fonts provided by application\" (UIAppFonts) in Info.plist.",
            files.join(", "),
            if files.len() == 1 { "it" } else { "them" }
        ));
    }
    let fonts: String = fonts.iter().map(|n| format!("// {}\n", line_comment(n))).collect();
    let fonts = if fonts.is_empty() { fonts } else { format!("{fonts}\n") };
    let imports =
        if e.helpers.contains(&Helper::VariableFont) { "import CoreText\nimport SwiftUI" } else { "import SwiftUI" };
    let mut out =
        format!("{imports}\n\n{fonts}struct {view_name}: View {{\n    var body: some View {{\n{body}    }}\n}}\n");
    for s in &e.shapes {
        out.push('\n');
        out.push_str(s);
    }
    for h in &e.helpers {
        out.push('\n');
        out.push_str(h.source());
    }
    out.push_str(&format!("\n#Preview {{\n    {view_name}()\n}}\n"));
    vec![GeneratedFile { path: format!("{view_name}.swift"), contents: out }]
}

const HELPER_VARIABLE_FONT: &str =
    "/// A font set to its variable axes (tag → value), as vanGogh draws it, at a fixed size:
/// `.custom` would round the weight to a named one and let the optical size follow the size.
private func variableFont(_ family: String, size: CGFloat, italic: Bool = false, axes: [String: CGFloat]) -> Font {
    var variation: [NSNumber: CGFloat] = [:]
    for (tag, value) in axes {
        variation[NSNumber(value: tag.utf8.reduce(UInt32(0)) { $0 << 8 | UInt32($1) })] = value
    }
    var descriptor = CTFontDescriptorCreateWithAttributes([
        kCTFontFamilyNameAttribute as String: family,
        kCTFontVariationAttribute as String: variation,
    ] as CFDictionary)
    if italic, let slanted = CTFontDescriptorCreateCopyWithSymbolicTraits(descriptor, .traitItalic, .traitItalic) {
        descriptor = slanted
    }
    return Font(CTFontCreateWithFontDescriptor(descriptor, size, nil))
}
";

const HELPER_ROUNDED: &str =
    "/// A rounded rectangle `insets` (top, right, bottom, left) in from its frame, each corner with its
/// own horizontal and vertical radius (top-left, top-right, bottom-right, bottom-left), drawn
/// clockwise from the end of the top-left corner, where vanGogh starts dashes.
private struct RoundedOutline: Shape {
    var insets: [CGFloat] = [0, 0, 0, 0]
    var radii: [CGSize]

    init(insets: [CGFloat] = [0, 0, 0, 0], radii: [CGSize]) {
        self.insets = insets
        self.radii = radii
    }

    init(insets: [CGFloat] = [0, 0, 0, 0], radius: CGFloat) {
        self.init(insets: insets, radii: Array(repeating: CGSize(width: radius, height: radius), count: 4))
    }

    func path(in frame: CGRect) -> Path {
        let r = CGRect(
            x: frame.minX + insets[3],
            y: frame.minY + insets[0],
            width: frame.width - insets[1] - insets[3],
            height: frame.height - insets[0] - insets[2]
        )
        // A quarter ellipse's control points sit this far back from its ends.
        let k: CGFloat = 1 - 0.5522847498
        let (tl, tr, br, bl) = (radii[0], radii[1], radii[2], radii[3])
        var p = Path()
        p.move(to: CGPoint(x: r.minX + tl.width, y: r.minY))
        p.addLine(to: CGPoint(x: r.maxX - tr.width, y: r.minY))
        p.addCurve(
            to: CGPoint(x: r.maxX, y: r.minY + tr.height),
            control1: CGPoint(x: r.maxX - tr.width * k, y: r.minY),
            control2: CGPoint(x: r.maxX, y: r.minY + tr.height * k)
        )
        p.addLine(to: CGPoint(x: r.maxX, y: r.maxY - br.height))
        p.addCurve(
            to: CGPoint(x: r.maxX - br.width, y: r.maxY),
            control1: CGPoint(x: r.maxX, y: r.maxY - br.height * k),
            control2: CGPoint(x: r.maxX - br.width * k, y: r.maxY)
        )
        p.addLine(to: CGPoint(x: r.minX + bl.width, y: r.maxY))
        p.addCurve(
            to: CGPoint(x: r.minX, y: r.maxY - bl.height),
            control1: CGPoint(x: r.minX + bl.width * k, y: r.maxY),
            control2: CGPoint(x: r.minX, y: r.maxY - bl.height * k)
        )
        p.addLine(to: CGPoint(x: r.minX, y: r.minY + tl.height))
        p.addCurve(
            to: CGPoint(x: r.minX + tl.width, y: r.minY),
            control1: CGPoint(x: r.minX, y: r.minY + tl.height * k),
            control2: CGPoint(x: r.minX + tl.width * k, y: r.minY)
        )
        p.closeSubpath()
        return p
    }
}
";

const HELPER_OVAL: &str =
    "/// An ellipse filling its frame, drawn clockwise from its right end, where vanGogh starts dashes.
private struct OvalOutline: Shape {
    func path(in r: CGRect) -> Path {
        let k: CGFloat = 0.5522847498
        let (cx, cy, rx, ry) = (r.midX, r.midY, r.width / 2, r.height / 2)
        var p = Path()
        p.move(to: CGPoint(x: r.maxX, y: cy))
        p.addCurve(
            to: CGPoint(x: cx, y: r.maxY),
            control1: CGPoint(x: r.maxX, y: cy + ry * k),
            control2: CGPoint(x: cx + rx * k, y: r.maxY)
        )
        p.addCurve(
            to: CGPoint(x: r.minX, y: cy),
            control1: CGPoint(x: cx - rx * k, y: r.maxY),
            control2: CGPoint(x: r.minX, y: cy + ry * k)
        )
        p.addCurve(
            to: CGPoint(x: cx, y: r.minY),
            control1: CGPoint(x: r.minX, y: cy - ry * k),
            control2: CGPoint(x: cx - rx * k, y: r.minY)
        )
        p.addCurve(
            to: CGPoint(x: r.maxX, y: cy),
            control1: CGPoint(x: cx + rx * k, y: r.minY),
            control2: CGPoint(x: r.maxX, y: cy - ry * k)
        )
        p.closeSubpath()
        return p
    }
}
";

const HELPER_RING: &str = "/// Strokes on chosen sides: the area inside `outer` and outside `inner` (fill it with the
/// even-odd rule).
private struct StrokeRing: Shape {
    var outer: RoundedOutline
    var inner: RoundedOutline

    func path(in rect: CGRect) -> Path {
        var p = outer.path(in: rect)
        p.addPath(inner.path(in: rect))
        return p
    }
}
";

const HELPER_AROUND: &str =
    "/// Everything around a shape, out to `margin` past its frame (fill it with the even-odd rule):
/// an outside stroke's mask, an inner shadow's source.
private struct Around<S: Shape>: Shape {
    var shape: S
    var margin: CGFloat

    func path(in rect: CGRect) -> Path {
        var p = Path(rect.insetBy(dx: -margin, dy: -margin))
        p.addPath(shape.path(in: rect))
        return p
    }
}
";

const HELPER_SEGMENT: &str = "/// A straight line between two points of its frame, each a unit point plus an offset.
private struct Segment: Shape {
    var from: UnitPoint
    var fromOffset: CGSize
    var to: UnitPoint
    var toOffset: CGSize

    func path(in r: CGRect) -> Path {
        func at(_ u: UnitPoint, _ o: CGSize) -> CGPoint {
            CGPoint(x: r.minX + u.x * r.width + o.width, y: r.minY + u.y * r.height + o.height)
        }
        var p = Path()
        p.move(to: at(from, fromOffset))
        p.addLine(to: at(to, toOffset))
        return p
    }
}
";
