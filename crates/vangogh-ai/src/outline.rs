//! A compact, JSX-like text view of a design for model context (docs/12 F3).
//!
//! ```text
//! <Screen id="1:1" name="Login" device="phone" x=0 y=0 w=393 h=852 fill="#FFFFFF">
//!   <Text id="1:2" x=24 y=64 w=185 h=34 size=28 weight=600 fill="#000000">Welcome back</Text>
//! </Screen>
//! ```

mod focus;
mod pages;
pub use focus::inspect;
pub(crate) use focus::{focused, peers};

pub(crate) use pages::text_page;
pub use pages::{overview, read, read_node};
use std::fmt::Write;
use vangogh_commands::layout_markup::num;
use vangogh_doc::Doc;
use vangogh_schema::{Node, NodeId, NodeKind, Paint};

/// Longest vector path written inline; longer ones are summarized (vertex/segment counts).
const MAX_OUTLINE_PATH: usize = 1500;
/// Room for a compact layer or a continuation with a parent and next child offset.
pub(crate) const MIN_LAYER_BYTES: usize = 256;

fn quote(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n"))
}

fn paint(p: &[Paint]) -> Option<String> {
    vangogh_schema::paints_css(p)
}

fn tag(n: &Node) -> &'static str {
    match n.kind {
        NodeKind::Document => "Document",
        NodeKind::Page => "Page",
        NodeKind::Frame if n.screen.is_some() => "Screen",
        NodeKind::Frame => "Frame",
        NodeKind::Group => "Group",
        NodeKind::Rectangle => "Rect",
        NodeKind::Ellipse => "Ellipse",
        NodeKind::Text => "Text",
        NodeKind::Line => "Line",
        NodeKind::Polygon => "Polygon",
        NodeKind::Star => "Star",
        NodeKind::Vector => "Vector",
        NodeKind::BooleanOp => "Boolean",
        NodeKind::Section => "Section",
        NodeKind::Slice => "Slice",
        NodeKind::Component => "Component",
        NodeKind::ComponentSet => "ComponentSet",
        NodeKind::Instance => "Instance",
        // Not written by `outline` (the document lists its pages only); named for completeness.
        NodeKind::Definitions => "Definitions",
        NodeKind::VariableCollection => "VariableCollection",
        NodeKind::Variable => "Variable",
        NodeKind::Style => "Style",
    }
}

/// `startCap` / `endCap` for ends that have one.
fn caps_attrs(start: vangogh_schema::LineCap, end: vangogh_schema::LineCap) -> String {
    let mut a = String::new();
    for (name, c) in [("startCap", start), ("endCap", end)] {
        if c != vangogh_schema::LineCap::None
            && let Some(v) = serde_json::to_value(c).ok().and_then(|v| v.as_str().map(String::from))
        {
            let _ = write!(a, " {name}={}", quote(&v));
        }
    }
    a
}

/// A layer's attributes as the outline writes them: its own, with its design system showing
/// (bound values by variable name, styles by name; [`crate::ds::rewrite`]).
pub fn attrs(doc: &Doc, n: &Node) -> String {
    crate::ds::rewrite(doc, n, &raw_attrs(doc, n))
}

/// A layer's attributes with their values as they are.
fn raw_attrs(doc: &Doc, n: &Node) -> String {
    let mut a = format!("id={} name={}", quote(&n.id.to_string()), quote(&n.name));
    if let Some(s) = &n.screen {
        let device = format!("{:?}", s.device).to_lowercase();
        let _ = write!(a, " device={}", quote(&device));
        if let Some(p) = &s.preset_id {
            let _ = write!(a, " preset={}", quote(p));
        }
    }
    if n.kind == NodeKind::Line {
        // Lines read best as their two end points (parent coordinates).
        let t = &n.transform;
        let end = t.apply(vangogh_schema::Vec2::new(n.size.w, 0.0));
        let _ = write!(a, " x1={} y1={} x2={} y2={}", num(t.e), num(t.f), num(end.x), num(end.y));
        if let Some(l) = &n.line {
            use vangogh_schema::LineCap::{Arrow, None as No};
            let caps = match (l.start_cap, l.end_cap) {
                (No, No) => Some(None),
                (No, Arrow) => Some(Some("end")),
                (Arrow, No) => Some(Some("start")),
                (Arrow, Arrow) => Some(Some("both")),
                _ => None,
            };
            match caps {
                Some(Some(c)) => {
                    let _ = write!(a, " arrow={}", quote(c));
                }
                Some(None) => {}
                // Other end points (triangles, circles…) by name.
                None => a.push_str(&caps_attrs(l.start_cap, l.end_cap)),
            }
        }
    } else if n.kind.is_scene() {
        let t = &n.transform;
        let _ = write!(a, " x={} y={} w={} h={}", num(t.e), num(t.f), num(n.size.w), num(n.size.h));
        // Counter-clockwise positive, like Figma and `node.setRotation`.
        let rot = -t.rotation().to_degrees();
        if rot.abs() > 0.01 {
            let _ = write!(a, " rotation={}", num(rot));
        }
        a.push_str(&vangogh_commands::layout_markup::outline_attrs(doc, n));
    }
    if let Some(p) = &n.polygon {
        let _ = write!(a, " points={}", p.point_count);
        if let Some(r) = p.inner_radius {
            let _ = write!(a, " inner={}", num(r));
        }
    }
    if let Some(b) = &n.boolean {
        let op = serde_json::to_value(b.op).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default();
        let _ = write!(a, " op={}", quote(&op));
    }
    if let Some(v) = &n.vector {
        // The path in the layer's own coordinates (0,0 = its top-left), as drawn at its size.
        let fitted = v.fitted(n.size);
        let d = fitted.to_svg_d();
        if d.len() <= MAX_OUTLINE_PATH {
            let _ = write!(a, " d={}", quote(&d));
        } else {
            let _ = write!(a, " vertices={} segments={}", v.vertices.len(), v.segments.len());
        }
        if v.regions.iter().any(|r| r.winding_rule == vangogh_schema::WindingRule::Evenodd) {
            a.push_str(" fillRule=\"evenodd\"");
        }
        // Corner radius when every point has the same one.
        if let Some(r) = v.vertices.first().and_then(|p| p.corner_radius)
            && v.vertices.iter().all(|p| p.corner_radius == Some(r))
        {
            let _ = write!(a, " radius={}", num(r));
        }
        let cap = |p: Option<&vangogh_schema::VectorVertex>| p.and_then(|p| p.cap).unwrap_or_default();
        a.push_str(&caps_attrs(cap(v.vertices.first()), cap(v.vertices.last())));
    }
    if let Some(g) = n.layout_grids.as_ref().filter(|g| !g.is_empty()) {
        let _ = write!(a, " layoutGrid={}", quote(&vangogh_schema::grids_css(g)));
    }
    if let Some(s) = n.corner_smoothing.filter(|_| n.corner_radius > 0.0) {
        let _ = write!(a, " smoothing={}", num(s));
    }
    if let Some(arc) = &n.arc {
        let _ = write!(
            a,
            " start={} sweep={}",
            num(arc.starting_angle.to_degrees()),
            num((arc.ending_angle - arc.starting_angle).to_degrees())
        );
        if arc.inner_radius > 0.0 {
            let _ = write!(a, " ratio={}", num(arc.inner_radius));
        }
    }
    if let Some(f) = paint(&n.fills) {
        let _ = write!(a, " fill={}", quote(&f));
    }
    if let Some(s) = paint(&n.strokes) {
        let _ = write!(a, " stroke={} strokeWeight={}", quote(&s), num(n.stroke_weight));
    }
    if let Some(st) = &n.stroke_style {
        if let Some(al) = st.align {
            let _ = write!(a, " strokeAlign={}", quote(&format!("{al:?}").to_lowercase()));
        }
        if let Some(w) = st.weights {
            let _ = write!(a, " strokeWeights=\"{} {} {} {}\"", num(w.top), num(w.right), num(w.bottom), num(w.left));
        }
        if !st.dashes.is_empty() {
            let _ = write!(a, " dash={}", quote(&st.dashes.iter().map(|d| num(*d)).collect::<Vec<_>>().join(" ")));
        }
        if st.join != vangogh_schema::StrokeJoin::Miter {
            let _ = write!(a, " join={}", quote(&format!("{:?}", st.join).to_lowercase()));
        }
        if st.cap != vangogh_schema::StrokeCap::None {
            let _ = write!(a, " cap={}", quote(&format!("{:?}", st.cap).to_lowercase()));
        }
    }
    if n.corner_radius > 0.0 {
        let _ = write!(a, " radius={}", num(n.corner_radius));
    }
    if let Some(fx) = &n.effects {
        let shadow = |inner: bool| {
            fx.iter()
                .filter_map(|e| match e {
                    vangogh_schema::Effect::DropShadow {
                        color,
                        x,
                        y,
                        blur,
                        spread,
                        visible: true,
                        show_shadow_behind_node,
                    } if !inner => Some((color, x, y, blur, spread, show_shadow_behind_node.unwrap_or(false))),
                    vangogh_schema::Effect::InnerShadow { color, x, y, blur, spread, visible: true } if inner => {
                        Some((color, x, y, blur, spread, false))
                    }
                    _ => None,
                })
                .map(|(c, x, y, b, s, behind)| {
                    let tail = if behind { " behind" } else { "" };
                    format!("{} {} {} {} {}{tail}", num(*x), num(*y), num(*b), num(*s), c.to_hex())
                })
                .collect::<Vec<_>>()
                .join(", ")
        };
        for (name, v) in [("shadow", shadow(false)), ("innerShadow", shadow(true))] {
            if !v.is_empty() {
                let _ = write!(a, " {name}={}", quote(&v));
            }
        }
        for e in fx {
            match e {
                vangogh_schema::Effect::LayerBlur { blur, visible: true } => {
                    let _ = write!(a, " blur={}", num(*blur));
                }
                vangogh_schema::Effect::BackgroundBlur { blur, visible: true } => {
                    let _ = write!(a, " bgBlur={}", num(*blur));
                }
                _ => {}
            }
        }
    }
    if let Some(b) = n.blend_mode {
        let _ = write!(
            a,
            " blend=\"{}\"",
            serde_json::to_value(b).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default()
        );
    }
    if n.opacity < 1.0 {
        let _ = write!(a, " opacity={}", num(n.opacity as f64));
    }
    if !n.visible {
        a.push_str(" hidden");
    }
    if n.locked {
        a.push_str(" locked");
    }
    match n.mask {
        None => {}
        Some(vangogh_schema::MaskType::Alpha) => a.push_str(" mask"),
        Some(vangogh_schema::MaskType::Vector) => a.push_str(" mask=\"vector\""),
        Some(vangogh_schema::MaskType::Luminance) => a.push_str(" mask=\"luminance\""),
    }
    if let Some(t) = &n.text {
        let _ = write!(a, " font={} size={} weight={}", quote(&t.font_family), num(t.font_size), t.font_weight);
        if let Some(lh) = t.line_height {
            let _ = write!(a, " lineHeight={}", vangogh_commands::text_markup::length_text(lh));
        }
        if t.align != vangogh_schema::TextAlign::Left {
            let _ = write!(a, " align={}", quote(&format!("{:?}", t.align).to_lowercase()));
        }
        a.push_str(&vangogh_commands::text_markup::base_attrs(t));
    }
    a
}

/// Serialize `root` and up to `depth` levels of descendants (`None` = unlimited).
/// Truncated subtrees are marked with a `… N more` comment.
pub fn outline(doc: &Doc, root: NodeId, depth: Option<usize>) -> String {
    excerpt(doc, root, depth, 0, usize::MAX)
}

#[derive(Clone, Copy)]
struct Window {
    /// Levels of branching to show: a layer with a single child (an imported page's
    /// html › body › div chain) doesn't use one, so `depth` reaches the content it names instead
    /// of stopping inside wrappers and costing the model a call per level (2026-12-15).
    depth: Option<usize>,
    /// Single-child levels passed on the way here, not counted against `depth`.
    wrappers: usize,
    offset: usize,
    end: usize,
}

pub(crate) fn excerpt(doc: &Doc, root: NodeId, depth: Option<usize>, offset: usize, end: usize) -> String {
    let mut out = String::new();
    if !write_node(doc, root, 0, Window { depth, wrappers: 0, offset, end }, &mut out) {
        abbreviated(doc, root, 0, end, &mut out);
    }
    out
}

/// Said inside a frame that has layout grids, so a model reads them as guides, not artwork (a
/// run once drew a "blueprint grid" as a layout grid, and later runs recoloured it).
pub const LAYOUT_GRID_NOTE: &str =
    "{/* layoutGrid: an editor guide, not drawn in exports, previews or code; draw a visible grid as layers */}";

/// A single attribute or text layer can exceed a whole page. Still show its id and a UTF-8
/// preview, and keep pagination moving past it.
fn abbreviated(doc: &Doc, id: NodeId, level: usize, end: usize, out: &mut String) {
    let Some(n) = doc.get(id) else { return };
    let pad = "  ".repeat(level);
    let name = tag(n);
    let content = n.text.as_ref().map_or(n.name.as_str(), |t| t.characters.as_str());
    let length = end.saturating_sub(out.len() + pad.len() + 160) / 2;
    let text = quote(&content[..content.floor_char_boundary(length.min(content.len()))]);
    let _ = writeln!(out, "{pad}<{name} id=\"{id}\">{{/* {text} … read this layer with get_node */}}</{name}>");
}

fn write_node(doc: &Doc, id: NodeId, level: usize, window: Window, out: &mut String) -> bool {
    let start = out.len();
    if doc.get(id).and_then(|n| n.text.as_ref()).is_some_and(|t| t.characters.len() > window.end.saturating_sub(start))
    {
        return false;
    }
    write_layer(doc, id, level, window, out);
    if out.len() <= window.end {
        return true;
    }
    out.truncate(start);
    false
}

fn write_layer(doc: &Doc, id: NodeId, level: usize, window: Window, out: &mut String) {
    let Some(n) = doc.get(id) else { return };
    let pad = "  ".repeat(level);
    let name = tag(n);
    if n.kind == NodeKind::Instance && doc.main_component(id).is_some() && window.offset == 0 {
        let start = out.len();
        write_instance(doc, id, level, window, out);
        if out.len() <= window.end {
            return;
        }
        // Many overridden or slotted layers: page the instance's materialized children.
        out.truncate(start);
    }
    // A main component inside what is outlined: the design-system digest describes it.
    let main = n.kind == NodeKind::ComponentSet || (n.kind == NodeKind::Component && crate::ds::owner(doc, id) == id);
    if main && level > 0 {
        let variants = doc.children(id).iter().filter(|c| doc.get(**c).is_some_and(|c| c.kind == NodeKind::Component));
        let what = match variants.count() {
            0 => "main component".to_string(),
            v => format!("component set of {v} variants"),
        };
        let _ =
            writeln!(out, "{pad}<{name} {}>{{/* {what}; get_outline it to read or edit */}}</{name}>", attrs(doc, n));
        return;
    }
    // The document's children: its pages (design-system definitions get their own digest).
    let pages;
    let kids = if n.kind == NodeKind::Document {
        pages = doc.pages();
        pages.as_slice()
    } else {
        doc.children(id)
    };
    let text = n.text.as_ref().map(vangogh_commands::text_markup::to_inline);
    let note = if n.layout_grids.as_ref().is_some_and(|g| !g.is_empty()) { LAYOUT_GRID_NOTE } else { "" };
    if let Some(text) = text {
        let _ = writeln!(out, "{pad}<{name} {}>{text}</{name}>", attrs(doc, n));
    } else if kids.is_empty() && note.is_empty() {
        let _ = writeln!(out, "{pad}<{name} {}/>", attrs(doc, n));
    } else if kids.is_empty() {
        let _ = writeln!(out, "{pad}<{name} {}>{note}</{name}>", attrs(doc, n));
    } else if window.depth.is_some_and(|d| level - window.wrappers >= d) {
        // Bounded outlines don't walk an entire hidden subtree just to count descendants.
        let more = if window.end == usize::MAX {
            format!("{} more layers", doc.subtree(id).len() - 1)
        } else {
            format!("{} direct children", kids.len())
        };
        let _ = writeln!(out, "{pad}<{name} {}>{note}{{/* … {more} */}}</{name}>", attrs(doc, n));
    } else {
        // Reserve room for a continuation and the closing tag before descending.
        let end = if window.end == usize::MAX { usize::MAX } else { window.end.saturating_sub(160 + 2 * pad.len()) };
        let header = attrs(doc, n);
        // A page rooted at this layer must advance past at least one child. Long paint
        // stacks can fill the entire page, even after jumping straight to the parent.
        if level == 0 && header.len() + name.len() + note.len() + MIN_LAYER_BYTES + 8 > end {
            let _ = writeln!(out, "<{name} id=\"{id}\">{{/* … read attributes with get_node */}}");
        } else {
            let _ = writeln!(out, "{pad}<{name} {header}>");
        }
        if !note.is_empty() {
            let _ = writeln!(out, "{pad}  {note}");
        }
        for (i, k) in kids.iter().enumerate().skip(window.offset) {
            let room = end.saturating_sub(out.len()) >= MIN_LAYER_BYTES + pad.len();
            if room
                && write_node(
                    doc,
                    *k,
                    level + 1,
                    Window { offset: 0, end, wrappers: window.wrappers + usize::from(kids.len() == 1), ..window },
                    out,
                )
            {
                continue;
            }
            if room && window.offset == i {
                abbreviated(doc, *k, level + 1, end, out);
                continue;
            }
            let _ = writeln!(
                out,
                "{pad}  {{/* … more lines not shown: the outline is longer. Continue with get_outline {{\"root\":\"{id}\",\"offset\":{i}}} */}}"
            );
            break;
        }
        let _ = writeln!(out, "{pad}</{name}>");
    }
}

/// Attributes that place a layer: always written for an instance, never compared with its main.
const PLACEMENT: &[&str] = &["x", "y", "w", "h", "rotation", "x1", "y1", "x2", "y2"];

/// An instance, compactly: its component and property values, its own place and what it
/// overrides on itself (attributes that differ from its main's); inside it, only the layers it
/// overrides (with just what differs from the main's layer) and its slots with their content.
fn write_instance(doc: &Doc, id: NodeId, level: usize, window: Window, out: &mut String) {
    let n = doc.get(id).expect("written");
    let pad = "  ".repeat(level);
    let data = n.instance.as_deref().expect("an instance");
    let main = doc.main_component(id).expect("checked");
    let mut kids = String::new();
    // Overridden layers, by their path; slots.
    let overridden: std::collections::BTreeMap<_, _> = data
        .overrides
        .iter()
        .filter_map(|(k, units)| vangogh_schema::parse_override_key(k).filter(|p| !p.is_empty()).map(|p| (p, units)))
        .collect();
    let end = window.end.saturating_sub(out.len());
    for layer in doc.subtree(id).into_iter().skip(1) {
        if kids.len() > end {
            break;
        }
        let Some(l) = doc.get(layer) else { continue };
        let Some(path) = &l.instance_source else { continue };
        if let Some(units) = overridden.get(path) {
            write_overridden(doc, l, units, level + 1, &mut kids);
        }
        if l.component_property_references.as_ref().is_some_and(|r| r.slot.is_some()) {
            let own: Vec<NodeId> = doc
                .children(layer)
                .iter()
                .copied()
                .filter(|c| doc.get(*c).is_some_and(|c| c.instance_source.is_none()))
                .collect();
            let p2 = "  ".repeat(level + 1);
            let head = format!("{p2}<{} id={} name={} slot", tag(l), quote(&l.id.to_string()), quote(&l.name));
            if own.is_empty() {
                let _ = writeln!(kids, "{head}/>");
            } else {
                let _ = writeln!(kids, "{head}>");
                for c in own {
                    write_layer(doc, c, level + 2, Window { end, ..window }, &mut kids);
                    if kids.len() > end {
                        break;
                    }
                }
                let _ = writeln!(kids, "{p2}</{}>", tag(l));
            }
        }
    }
    let head = instance_head(doc, n, main);
    if kids.is_empty() {
        let _ = writeln!(out, "{pad}<Instance {head}/>");
    } else {
        let _ = writeln!(out, "{pad}<Instance {head}>");
        out.push_str(&kids);
        let _ = writeln!(out, "{pad}</Instance>");
    }
}

/// `id name component props…` and the instance's own attributes: its place, and what differs
/// from its main.
fn instance_head(doc: &Doc, n: &Node, main: NodeId) -> String {
    let data = n.instance.as_deref().expect("an instance");
    let mut a = format!(
        "id={} name={} component={}",
        quote(&n.id.to_string()),
        quote(&n.name),
        quote(&crate::ds::component_label(doc, crate::ds::owner(doc, main)))
    );
    let variant = doc.get(main).and_then(|m| vangogh_schema::variant_values(&m.name)).unwrap_or_default();
    for p in crate::ds::props(doc, crate::ds::owner(doc, main)) {
        use vangogh_schema::ComponentPropertyType as T;
        let value = match p.def.kind {
            T::Slot => continue,
            T::Variant => match variant.get(&p.key) {
                Some(v) => quote(v),
                None => continue,
            },
            kind => {
                let set = data.component_properties.get(&p.key);
                match set.or(p.def.default_value.as_ref()) {
                    // Texts always (what the instance says); the rest when not the default.
                    Some(v) if kind == T::Text || set.is_some_and(|s| Some(s) != p.def.default_value.as_ref()) => {
                        crate::ds::value_text(doc, &p.def, v)
                    }
                    _ => continue,
                }
            }
        };
        let _ = write!(a, " {}={value}", p.attr);
    }
    let main_attrs = doc.get(main).map(|m| attrs(doc, m)).unwrap_or_default();
    let theirs: Vec<&str> = crate::ds::split_attrs(&main_attrs);
    let own = attrs(doc, n);
    for tok in crate::ds::split_attrs(&own).into_iter().skip(2) {
        if PLACEMENT.contains(&crate::ds::attr_key(tok)) || !theirs.contains(&tok) {
            a.push(' ');
            a.push_str(tok);
        }
    }
    a
}

/// A layer an instance overrides: what differs from the layer it copies (its place excepted,
/// its size only when overridden).
fn write_overridden(doc: &Doc, l: &Node, units: &[String], level: usize, out: &mut String) {
    let pad = "  ".repeat(level);
    if l.kind == NodeKind::Instance
        && let Some(main) = doc.main_component(l.id)
    {
        let _ = writeln!(out, "{pad}<Instance {}/>", instance_head(doc, l, main));
        return;
    }
    let source = l.instance_source.as_ref().and_then(|p| p.last()).and_then(|s| doc.get(*s));
    let theirs = source.map(|s| attrs(doc, s)).unwrap_or_default();
    let theirs: Vec<&str> = crate::ds::split_attrs(&theirs);
    let sized = units.iter().any(|u| u == "size");
    let own = attrs(doc, l);
    let mut a = format!("id={} name={}", quote(&l.id.to_string()), quote(&l.name));
    for tok in crate::ds::split_attrs(&own).into_iter().skip(2) {
        let k = crate::ds::attr_key(tok);
        let place = PLACEMENT.contains(&k) && !(sized && matches!(k, "w" | "h"));
        if !place && !theirs.contains(&tok) {
            a.push(' ');
            a.push_str(tok);
        }
    }
    let text = l.text.as_ref().filter(|_| units.iter().any(|u| u == "text.characters"));
    match text {
        Some(t) => {
            let _ = writeln!(out, "{pad}<{} {a}>{}</{}>", tag(l), vangogh_commands::text_markup::to_inline(t), tag(l));
        }
        None => {
            let _ = writeln!(out, "{pad}<{} {a}/>", tag(l));
        }
    }
}
