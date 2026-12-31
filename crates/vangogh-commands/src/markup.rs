//! `markup.apply` (docs/12 F3, TODO P2.1.5): create or update layers from JSX-like markup — the
//! same format `get_outline` reads out — in one undoable step. Elements without an `id` are
//! created (with their children); elements whose `id` exists update that layer (only the
//! attributes given) and may contain new children. Errors point at a line and column.
//!
//! ```text
//! <Frame name="Card" x=24 y=120 w=345 h=160 fill="#FFFFFF" radius=12>
//!   <Text x=16 y=16 size=20 weight=600>Welcome back</Text>
//!   <Rect name="Button" x=16 y=100 w=313 h=44 fill="#1473E6" radius=8/>
//! </Frame>
//! <Rect id="1:7" fill="#F2F3F5"/>
//! ```

use crate::helpers::*;
use crate::layout::{GeometryEdit, ParentLayout};
use crate::layout_markup as lm;
use crate::text::measure_text_size;
use crate::text_markup;
use crate::{CommandCtx, CommandError, CommandOutput, CommandResult, Registry};
use schemars::JsonSchema;
use serde::Deserialize;
use std::collections::BTreeMap;
use vangogh_doc::Op;
use vangogh_geometry::{Affine, Size, Vec2};
use vangogh_schema::{
    AutoLayout, BlendMode, Device, Effect, FractionalIndex, LayoutItem, LayoutMode, LineCap, LineData, MainAlign, Node,
    NodeId, NodeKind, Paint, ScreenMeta, Sizing, TextAlignV, TextData, TextLength, TextResize,
};

mod appearance;
mod attrs;
mod ds;
mod instances;
mod layout;
mod parser;
mod shapes;

use appearance::{common, text_data};
pub use attrs::takes;
use attrs::{Attrs, COMMON, echoed, quoted_num};
use parser::{Element, Pos, Value, err, parse};
use shapes::{boolean_op, line_caps, polygon_attrs, shape_attrs, vector_attrs};

pub fn register(r: &mut Registry) {
    r.register(
        "markup.apply",
        "Apply markup",
        "Create or update layers from JSX-like markup, the format get_outline returns, in one step. Tags: Screen \
         (app/web UI on a page or in a section, device=\"phone|tablet|desktop\"), Frame (on a page: a plain top-level frame for a poster, slide or artwork), Group, Rect, Ellipse, Polygon (points=3–60), Star (points, inner=0–1), \
         Text (its content is the text), \
         Line (x1 y1 x2 y2, arrow=\"start|end|both\"), Vector (d = SVG path data in the layer's own coordinates, origin at x/y; \
         fillRule=\"evenodd\" for holes; w/h stretch it; radius rounds its corners; without fill/stroke it gets a 1 px black stroke). \
         Line and Vector ends: startCap / endCap (none|arrow|triangleArrow|reversedTriangle|circleArrow|diamondArrow|round|square). \
         Ellipse arcs: start and sweep (degrees, clockwise from 3 o'clock) and ratio (0–1 hole: a ring). Rect/Frame: smoothing (corner smoothing 0–1, \"60%\" = iOS). \
         Frames: layoutGrid (alignment guides shown only in the editor, never in exports, previews or code; comma-separated: \"columns 12 stretch gutter 20 margin 20\", \"rows auto start size 48\", \"grid 8\"). \
         A grid or pattern that should be seen (graph paper, a blueprint background) is artwork: draw it with layers, e.g. a Group of thin Lines or one Vector, inside the frame. \
         Section (on a page or in a section: a named area holding frames) and Slice (an export area, not drawn) take x y w h. \
         Design system: Instance places a component (component=\"Button\" — a component or set by name, \"Icon[Glyph=plus]\" \
         for one variant, or an id) with its properties as attributes (the property's name without spaces: Kind=\"primary\" \
         Label=\"Save\" LeadingIcon=\"Icon[Glyph=check]\" LeadingIconShown=true); a new instance holds no child elements \
         (its layers come from the main; fill its slots by id once it exists). Omit x and y for an Instance on a page or in a section to find room beside the main. Any bindable attribute takes a variable as \
         \"{name}\": fill, stroke, font, size, weight, lineHeight, letterSpacing, paragraphSpacing, paragraphIndent, \
         strokeWeight, radius, opacity, w, h, gap, crossGap, columnGap, rowGap and each side of padding (padding=\"{space/md} 16\"). Styles by \
         name: style (text), fillStyle, strokeStyle, effectStyle, gridStyle. Component (a new main component, like a Frame). \
         Attributes: name, x, y, w, h (parent coordinates, px), \
         rotation (degrees, counter-clockwise), fill and stroke (\"#RRGGBB\", \"#RRGGBBAA\", a CSS-like linear-/radial-/conic-/diamond-gradient(…), or \"none\"; \
         several are space-separated, bottom to top), strokeWeight, strokeWeights (\"top right bottom left\" px, rectangles/frames), strokeAlign (inside|center|outside), dash (\"4 2\"), \
         join (miter|round|bevel), cap (none|round|square), \
         radius, opacity (0–1), shadow / innerShadow (\"x y blur spread #RRGGBBAA\", comma-separated; a drop shadow ending in \"behind\" also shows behind translucent fills), blur and bgBlur \
         (px), blend (normal, multiply, screen, overlay, darken, lighten, colorBurn, colorDodge, softLight, \
         hardLight, difference, exclusion, hue, saturation, color, luminosity), clip (frames), hidden, locked, mask (this layer \
         masks the layers above it in its parent: mask, mask=\"vector\" or mask=\"luminance\"); Text also font, size, weight, italic, lineHeight (px like 24, a percentage of the font size like \"150%\", or \"auto\"), \
         letterSpacing (px like 1, or a percentage of the font size like \"-2%\" = -0.02 em), \
         align (left|center|right|justify), alignV (top|middle|bottom), decoration (underline|strikethrough), case (upper|lower|title|smallCaps), \
         paragraphSpacing, paragraphIndent, truncate, maxLines, features (\"tnum ss01\"), decorationStyle (solid|dotted|wavy), decorationOffset, \
         decorationThickness (px or %), variations (\"wdth=80\"), verticalTrim (standard|capHeight), resize (autoWidth|autoHeight|fixed). \
         Text content is rich: <b>, <i>, <u>, <s>, <a href=\"…\">, <span font size weight italic color letterSpacing decoration \
         decorationStyle decorationOffset decorationThickness case features variations>, <br/>, and \
         <li> / <li ordered indent=1> for list paragraphs (one per line); escape < as &lt;. Only a whole Text takes \"{variables}\", \
         not a <span>: text whose parts need different variable colors is several Text layers in a row. Elements without id are created under `parent` (or their enclosing element); \
         elements with an existing id update only the attributes given and may contain new children. Rect, Ellipse, \
         Polygon and Star need w and h; Text sizes itself unless w is given. \
         Parent and child are expressed only by nesting (there is no parent attribute; put new layers inside an \
         existing one with <Frame id=\"3:17\"><Rect …/></Frame> or the `parent` argument), e.g. with existing bindings: \
         <Frame layout=\"vertical\" w=hug gap=\"{space/row}\"><Text fill=\"{color/ink}\">Title</Text><Text>Details</Text></Frame>. \
         Auto layout (frames and screens): layout (horizontal | vertical | grid | none), gap (px, or \"auto\" = space between), \
         padding (CSS shorthand \"16\", \"12 24\" or \"8 16 12 16\"), mainAlign (start|center|end|spaceBetween), \
         crossAlign (start|center|end|baseline for horizontal stacks), wrap (enables crossGap, wrapAlign), strokesInLayout, reverseZ (first child on top); \
         grid: columns / rows (\"1fr 1fr 120 hug\", a count or \"none\" for implicit tracks), columnGap, rowGap, start|center|end alignment. A numeric gap sets both grid gaps before per-axis overrides. Children of auto layout are placed \
         by it (their x/y are ignored unless absolute). Sizing of any layer: w / h may be \"fill\" (take the free \
         space; only inside auto layout) or \"hug\" (fit the content; auto-layout frames and text), or use sizingH / \
         sizingV (fixed|hug|fill) with a number; a new auto-layout Frame without w/h hugs. Also minW, maxW, minH, maxH \
         (or \"none\"). Sizing words, gap=auto and min/max limits of none may be unquoted. Also absolute \
         (ignores the auto layout, keeps x/y), alignSelf, justifySelf, gridColumn / gridRow \
         (CSS-like and 1-based: \"2\", \"1 / span 2\", \"span 2\"), constraints (\"<left|right|leftRight|center|scale> \
         <top|bottom|topBottom|center|scale>\": how a layer follows its frame when the frame is resized, e.g. when a \
         screen switches device). New free layers keep left/top by default. Only a phone, tablet or desktop \
         screen without auto layout infers stretch, center or bottom pins for its direct children. Override \
         with constraints=\"left top\" or node.setConstraints.",
        apply,
    );
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Apply {
    /// Where new top-level elements go (a page, frame or group). Defaults to the first page.
    parent: Option<NodeId>,
    /// The markup.
    markup: String,
}

/// Markup patches layers where they are; it doesn't move them (`into`: the existing element
/// it was nested in, `None` for a new one).
fn moving(pos: Pos, id: NodeId, into: Option<NodeId>) -> CommandError {
    let how = match into {
        Some(p) => format!("node.translate {{\"ids\": [\"{id}\"], \"parent\": \"{p}\"}}"),
        None => format!("node.translate with ids [\"{id}\"] and the new layer as parent, after creating it"),
    };
    err(pos, format!("{id} is an existing layer elsewhere: markup doesn't move layers; to move it here, use {how}"))
}

struct Builder<'c, 'd> {
    ctx: &'c mut CommandCtx<'d>,
    ops: Vec<Op>,
    select: Vec<NodeId>,
    warnings: Vec<String>,
    /// Existing layers patched so far (each may appear once: patches read the document, not
    /// each other; H1 R21).
    patched: BTreeMap<NodeId, Pos>,
    frames: BTreeMap<NodeId, ParentLayout>,
    detached: BTreeMap<NodeId, Option<LayoutItem>>,
    filled: BTreeMap<NodeId, bool>,
    geometry: BTreeMap<NodeId, GeometryEdit>,
    /// Create ops without explicit pins. A later element may resize their parent.
    unpinned: Vec<(NodeId, usize)>,
    placements: BTreeMap<NodeId, vangogh_doc::Placement>,
    source: &'c str,
}

impl Builder<'_, '_> {
    /// `parent=` on an element must agree with where nesting puts it (top-level elements are
    /// placed by it in `apply`).
    fn check_parent_attr(&self, a: &Attrs, parent: Option<NodeId>) -> Result<(), CommandError> {
        let Some(raw) = a.str("parent")? else { return Ok(()) };
        let pos = a.pos_of("parent");
        let p: NodeId = raw.parse().map_err(|_| err(pos, format!("parent {raw:?} is not a layer id like \"3:17\"")))?;
        if Some(p) != parent {
            return Err(err(
                pos,
                "parent= doesn't match where this element is: nest it inside its parent element instead \
                 (to move an existing layer, use node.translate with parent)",
            ));
        }
        Ok(())
    }

    fn create(
        &mut self,
        el: &Element,
        parent: NodeId,
        index: FractionalIndex,
        parent_kind: NodeKind,
    ) -> Result<NodeId, CommandError> {
        let kind = self.check_attrs(el)?;
        let a = Attrs { el };
        self.check_parent_attr(&a, Some(parent))?;
        if a.has("id") {
            let pos = a.pos_of("id");
            let raw = a.str("id")?.unwrap_or_default();
            if let Some(id) = raw.parse::<NodeId>().ok().filter(|id| self.ctx.doc.get(*id).is_some()) {
                return Err(moving(pos, id, None));
            }
            return Err(err(pos, format!("no layer has id {raw:?}; leave id out to create a new one")));
        }
        if !parent_kind.accepts_child(kind) {
            return Err(err(el.pos, format!("a {parent_kind:?} can't contain a {kind:?}")));
        }
        if el.tag == "Screen" && !parent_kind.is_screen_parent() {
            return Err(err(el.pos, "Place <Screen> on a page or section. Use <Frame> inside other layers."));
        }
        let id = self.ctx.ids.next_id();
        let default_name = match el.tag.as_str() {
            "Rect" | "Rectangle" => "Rectangle",
            t => t,
        };
        let mut n = Node::new(id, kind, Some(parent), index.clone(), default_name);
        if a.has("slot") {
            return Err(err(a.pos_of("slot"), "slots are made in a main component (component.convertToSlot)"));
        }
        let mut bare_instance = None;
        match kind {
            NodeKind::Rectangle | NodeKind::Ellipse | NodeKind::Polygon | NodeKind::Star => {
                if !a.has("w") || !a.has("h") {
                    return Err(err(el.pos, format!("<{}> needs w and h", el.tag)));
                }
                n.fills = default_fills(kind, false);
                if matches!(kind, NodeKind::Polygon | NodeKind::Star) {
                    n.polygon = Some(polygon_attrs(&a, kind, None)?);
                }
            }
            NodeKind::Instance => {
                if let Some(c) = el.children.first() {
                    return Err(err(
                        c.pos,
                        "a new instance's layers come from its main: set its properties (Label=\"…\"), then edit \
                         its layers or fill its slots by id once it exists",
                    ));
                }
                n = self.new_instance(el, &a, id, parent, index)?;
                if parent_kind.is_screen_parent() && !a.has("x") && !a.has("y") {
                    let source = n.instance.as_ref().expect("new instance").component_id;
                    self.placements.insert(id, vangogh_doc::Placement::beside(source, crate::components::INSTANCE_GAP));
                }
                bare_instance = Some(n.clone());
            }
            NodeKind::ComponentSet => {
                return Err(err(
                    el.pos,
                    "a component set is made by combining components (componentSet.combineAsVariants)",
                ));
            }
            NodeKind::Frame | NodeKind::Component => {
                if kind == NodeKind::Component {
                    n.component = Some(Default::default());
                }
                n.clips_content = true;
                n.size = Size::new(400.0, 300.0);
                if el.tag == "Screen" {
                    let device = a.keyword("device", "phone, tablet, desktop or custom")?;
                    let preset = crate::screen::resolve_preset(device, a.str("preset")?.as_deref())
                        .map_err(|e| err(a.pos_of("preset"), e.message))?;
                    if let Some(p) = preset {
                        n.size = Size::new(p.w, p.h);
                        n.name = p.name.to_string();
                    }
                    n.fills = default_fills(kind, true);
                    n.screen = Some(ScreenMeta {
                        device: preset.map(|p| p.device).or(device).unwrap_or(Device::Custom),
                        preset_id: preset.map(|p| p.id.to_string()),
                        variant_of: None,
                        route: None,
                    });
                }
                // A <Frame> on a page is a plain top-level frame (a poster, a slide…); screens are
                // <Screen> (Figma's model: frames, with device screens as a vanGogh addition).
            }
            NodeKind::Text | NodeKind::Section => n.fills = default_fills(kind, false),
            NodeKind::Slice => {
                n.exports = Some(vec![vangogh_schema::ExportSetting {
                    scale: 1.0,
                    format: vangogh_schema::ExportFormat::Png,
                    suffix: String::new(),
                }]);
            }
            NodeKind::Line => {
                let (x1, y1) = (a.num("x1")?.unwrap_or(0.0), a.num("y1")?.unwrap_or(0.0));
                let (x2, y2) = (a.num("x2")?.unwrap_or(x1 + 100.0), a.num("y2")?.unwrap_or(y1));
                let (transform, len) = crate::line::line_geometry(x1, y1, x2, y2);
                (n.transform, n.size) = (transform, Size::new(len, 0.0));
                n.strokes = vec![default_stroke()];
                n.stroke_weight = 1.0;
                n.line = Some(line_caps(&a)?.unwrap_or_default());
            }
            _ => {}
        }
        common(&a, &mut n)?;
        if kind == NodeKind::BooleanOp {
            n.boolean = Some(vangogh_schema::BooleanData { op: boolean_op(&a)?.unwrap_or_default() });
            if n.fills.is_empty() && !a.has("fill") {
                n.fills = default_fills(kind, false);
            }
        }
        if kind == NodeKind::Vector {
            if !a.has("d") {
                return Err(err(el.pos, "<Vector> needs d (SVG path data)"));
            }
            vector_attrs(&a, &mut n, self.source)?;
            if n.fills.is_empty() && n.strokes.is_empty() {
                n.strokes = vec![default_stroke()];
                n.stroke_weight = n.stroke_weight.max(1.0);
            }
        }
        shape_attrs(&a, &mut n)?;
        if kind == NodeKind::Text {
            let mut t = text_data(&a, crate::create::new_text(self.ctx), el.text.as_deref())?;
            if n.name == "Text" && !t.characters.is_empty() {
                n.name = crate::create::text_layer_name(&t.characters);
            }
            let (w, h) = (a.dim("w")?.0, a.dim("h")?.0);
            if !a.has("resize") {
                t.resize = crate::create::initial_text_resize(w, h);
            }
            n.size = match (t.resize, w, h) {
                (TextResize::Fixed, Some(w), Some(h)) => Size::new(w, h),
                (TextResize::Fixed, ..) => {
                    let m = measure_text_size(&t, w.unwrap_or(0.0));
                    Size::new(w.unwrap_or(m.w), h.unwrap_or(m.h))
                }
                _ => measure_text_size(&t, w.unwrap_or(0.0)),
            };
            n.text = Some(t);
        }
        self.layout_attrs(&a, &mut n, Some(parent), el.children.len(), true)?;
        let sets = self.design(&n, el)?;
        n = crate::overrides::edited(&n, sets.iter());
        if let Some(bare) = bare_instance {
            // What the markup gave it beyond its main's look is its own: overrides.
            let units = crate::overrides::root_units(&bare, &n);
            if !units.is_empty() {
                let data = n.instance.as_mut().expect("an instance");
                data.overrides.insert(String::new(), units);
            }
        }
        if !a.has("constraints") && parent_kind == NodeKind::Frame {
            self.unpinned.push((parent, self.ops.len()));
        }
        self.ops.push(Op::create(n));
        // (A group's box is fitted to what it holds when the ops are applied.)
        let kids = FractionalIndex::n_between(None, None, el.children.len());
        for (child, idx) in el.children.iter().zip(kids) {
            self.create(child, id, idx, kind)?;
        }
        Ok(id)
    }

    fn patch(&mut self, el: &Element, id: NodeId) -> Result<(), CommandError> {
        let kind = self.check_attrs(el)?;
        let current = node(self.ctx.doc, id)?.clone();
        if current.kind != kind {
            return Err(err(el.pos, format!("{id} is a {:?}, not a <{}>", current.kind, el.tag)));
        }
        let a = Attrs { el };
        self.check_parent_attr(&a, current.parent)?;
        // The outline writes a screen's device and preset: the same values are fine.
        let same_screen = {
            let device = current.screen.as_ref().map(|s| format!("{:?}", s.device).to_lowercase());
            let preset = current.screen.as_ref().and_then(|s| s.preset_id.clone());
            a.str("device")?.is_none_or(|d| Some(d) == device) && a.str("preset")?.is_none_or(|p| Some(p) == preset)
        };
        if !same_screen {
            return Err(err(el.pos, "to change a screen's device, use screen.setDevice"));
        }
        let mut n = current.clone();
        if let Some(layout) = self.detached.remove(&id) {
            n.layout = layout;
        }
        common(&a, &mut n)?;
        if kind == NodeKind::Line {
            // Ends as the outline writes them (to 0.01 px): unchanged ones change nothing.
            let t = current.transform;
            let (s, e) = (Vec2::new(t.e, t.f), t.apply(Vec2::new(current.size.w, 0.0)));
            let ends = [("x1", s.x), ("y1", s.y), ("x2", e.x), ("y2", e.y)];
            let mut v = [0.0; 4];
            for (slot, (name, cur)) in v.iter_mut().zip(ends) {
                *slot = a.num(name)?.unwrap_or(cur);
            }
            if v.iter().zip(ends).any(|(v, (_, cur))| (v - cur).abs() > 0.005) {
                let (transform, len) = crate::line::line_geometry(v[0], v[1], v[2], v[3]);
                (n.transform, n.size) = (transform, Size::new(len, 0.0));
            }
            if let Some(caps) = line_caps(&a)? {
                n.line = Some(caps);
            }
        }
        if matches!(kind, NodeKind::Polygon | NodeKind::Star) && (a.has("points") || a.has("inner")) {
            n.polygon = Some(polygon_attrs(&a, kind, current.polygon)?);
        }
        if kind == NodeKind::Vector {
            vector_attrs(&a, &mut n, self.source)?;
        }
        shape_attrs(&a, &mut n)?;
        if kind == NodeKind::BooleanOp
            && let Some(op) = boolean_op(&a)?
        {
            n.boolean = Some(vangogh_schema::BooleanData { op });
        }
        if kind == NodeKind::Text {
            let t = text_data(&a, n.text.take().expect("text layer"), el.text.as_deref())?;
            if n.name == crate::create::text_layer_name(&current.text.as_ref().unwrap().characters)
                && !a.has("name")
                && !t.characters.is_empty()
            {
                n.name = crate::create::text_layer_name(&t.characters);
            }
            n.text = Some(t);
        }
        let child_count = self.ctx.doc.children(id).len() + el.children.len();
        self.layout_attrs(&a, &mut n, current.parent, child_count, false)?;
        let mut changes = Changes { id, ops: &mut self.ops };
        changes.set("name", &current.name, &n.name);
        changes.set("fills", &current.fills, &n.fills);
        changes.set("strokes", &current.strokes, &n.strokes);
        changes.set("strokeWeight", &current.stroke_weight, &n.stroke_weight);
        changes.set("cornerRadius", &current.corner_radius, &n.corner_radius);
        changes.set("opacity", &current.opacity, &n.opacity);
        changes.set("blendMode", &current.blend_mode, &n.blend_mode);
        changes.set("effects", &current.effects, &n.effects);
        changes.set("strokeStyle", &current.stroke_style, &n.stroke_style);
        changes.set("visible", &current.visible, &n.visible);
        changes.set("locked", &current.locked, &n.locked);
        changes.set("clipsContent", &current.clips_content, &n.clips_content);
        changes.set("text", &current.text, &n.text);
        changes.set("line", &current.line, &n.line);
        changes.set("polygon", &current.polygon, &n.polygon);
        changes.set("cornerSmoothing", &current.corner_smoothing, &n.corner_smoothing);
        changes.set("arc", &current.arc, &n.arc);
        changes.set("layoutGrids", &current.layout_grids, &n.layout_grids);
        changes.set("vector", &current.vector, &n.vector);
        changes.set("boolean", &current.boolean, &n.boolean);
        changes.set("mask", &current.mask, &n.mask);
        changes.set("autoLayout", &current.auto_layout, &n.auto_layout);
        changes.set("layout", &current.layout, &n.layout);
        changes.set("constraints", &current.constraints, &n.constraints);
        if kind == NodeKind::Instance {
            self.instance_values(el, &a, &current, &n)?;
        }
        // A binding operation writes the complete map. Carry only bindings
        // that survived literal edits in this same element into that map.
        if (!el.ds.bindings.is_empty() || !el.ds.links.is_empty())
            && let Some(bound) = &current.bound_variables
        {
            let before = serde_json::to_value(&current).expect("nodes serialize");
            let after = serde_json::to_value(&n).expect("nodes serialize");
            let kept = crate::bindings::carry(bound, &before, &after);
            n.bound_variables = (!kept.is_empty()).then_some(kept);
        }
        // A stack made a grid here hands its gaps' variables to the grid, as autoLayout.set does.
        if let Some(kept) = crate::layout::grid_gap_bindings(&current, &n) {
            if el.ds.bindings.is_empty() {
                self.ops.push(Op::set(id, "boundVariables", (!kept.is_empty()).then_some(kept.clone())));
            }
            n.bound_variables = (!kept.is_empty()).then_some(kept);
        }
        let design = self.design(&n, el)?;
        self.ops.extend(design);
        self.record_geometry(&a, &current, n);
        // New children go on top of the layer's existing ones.
        let last = self.ctx.doc.children(id).last().and_then(|c| self.ctx.doc.get(*c)).map(|c| c.index.clone());
        let idx = FractionalIndex::n_between(last.as_ref(), None, el.children.len());
        for (child, i) in el.children.iter().zip(idx) {
            let ca = Attrs { el: child };
            let existing = ca.str("id")?.and_then(|s| s.parse::<NodeId>().ok()).and_then(|c| self.ctx.doc.get(c));
            // An instance's outline lists the layers it overrides (and its slots) directly in it.
            let inside = |c: &Node| kind == NodeKind::Instance && self.ctx.doc.is_ancestor(id, c.id);
            if let Some(c) = existing.filter(|c| c.parent != Some(id) && !inside(c)) {
                return Err(moving(ca.pos_of("id"), c.id, Some(id)));
            }
            self.element(child, id, Some(i), kind)?;
        }
        Ok(())
    }

    /// Create or patch one element under `parent`.
    fn element(
        &mut self,
        el: &Element,
        parent: NodeId,
        index: Option<FractionalIndex>,
        parent_kind: NodeKind,
    ) -> Result<NodeId, CommandError> {
        let a = Attrs { el };
        if let Some(raw) = a.str("id")? {
            let pos = a.pos_of("id");
            let id: NodeId =
                raw.parse().map_err(|_| err(pos, format!("id {raw:?} is not a layer id like \"3:17\"")))?;
            if self.ctx.doc.get(id).is_some() {
                if let Some(first) = self.patched.insert(id, pos) {
                    return Err(err(
                        pos,
                        format!("{id} appears twice in the markup. First at {first}. Give each layer one element."),
                    ));
                }
                self.patch(el, id)?;
                return Ok(id);
            }
        }
        let index = index.unwrap_or_else(|| self.ctx.doc.index_for_append(parent));
        self.create(el, parent, index, parent_kind)
    }
}

fn apply(ctx: &mut CommandCtx, a: Apply) -> CommandResult {
    let mut els = parse(&a.markup)?;
    let parent = match a.parent {
        Some(p) => p,
        None => first_page(ctx.doc),
    };
    ds::prepare(ctx.doc, &mut els, parent)?;
    let pn = node(ctx.doc, parent)?;
    let parent_kind = pn.kind;
    if !parent_kind.is_container() || parent_kind == NodeKind::Document {
        return Err(CommandError::invalid(format!("{parent} is a {parent_kind:?} and can't contain layers")));
    }
    let mut b = Builder {
        ctx,
        ops: vec![],
        select: vec![],
        warnings: vec![],
        patched: BTreeMap::new(),
        frames: BTreeMap::new(),
        detached: BTreeMap::new(),
        filled: BTreeMap::new(),
        geometry: BTreeMap::new(),
        unpinned: vec![],
        placements: BTreeMap::new(),
        source: &a.markup,
    };
    // Existing children can be patched before their parents in the same request.
    let new_count = b.prepare_parents(&els);
    let last = b.ctx.doc.children(parent).last().and_then(|c| b.ctx.doc.get(*c)).map(|c| c.index.clone());
    let mut indexes = FractionalIndex::n_between(last.as_ref(), None, new_count).into_iter();
    // Top-level elements may name their parent with parent="<id>" (models write it often; nesting
    // is the markup's way): they go on top of that layer's children, in markup order.
    let mut placed_in: BTreeMap<NodeId, FractionalIndex> = BTreeMap::new();
    for el in &els {
        let ea = Attrs { el };
        let existing = ea.str("id")?.and_then(|s| s.parse::<NodeId>().ok()).filter(|id| b.ctx.doc.get(*id).is_some());
        let alias = match (existing, ea.str("parent")?) {
            (None, Some(raw)) => {
                let pos = ea.pos_of("parent");
                let p: NodeId =
                    raw.parse().map_err(|_| err(pos, format!("parent {raw:?} is not a layer id like \"3:17\"")))?;
                (p != parent).then_some((p, pos))
            }
            _ => None,
        };
        let id = match (existing, alias) {
            (Some(_), _) => b.element(el, parent, None, parent_kind)?,
            (None, Some((p, pos))) => {
                let pk = b.ctx.doc.get(p).map(|n| n.kind).ok_or_else(|| err(pos, format!("no layer has id {p}")))?;
                if !pk.is_container() || pk == NodeKind::Document {
                    return Err(err(pos, format!("{p} is a {pk:?} and can't contain layers")));
                }
                let prev = placed_in
                    .get(&p)
                    .cloned()
                    .or_else(|| b.ctx.doc.children(p).last().and_then(|c| b.ctx.doc.get(*c)).map(|c| c.index.clone()));
                let index = FractionalIndex::between(prev.as_ref(), None);
                placed_in.insert(p, index.clone());
                b.warnings.push(format!(
                    "line {}: <{}> was created inside {p} as parent=\"{p}\" asked, but markup has no parent \
                     attribute: nest elements inside their parent element (or pass the parent argument)",
                    el.pos.line, el.tag
                ));
                b.element(el, p, Some(index), pk)?
            }
            (None, None) => b.element(el, parent, indexes.next(), parent_kind)?,
        };
        b.select.push(id);
    }
    b.fix_hugging_parents();
    let mut inferred = vec![];
    for &(parent, i) in &b.unpinned {
        let layout = b.parent_layout(parent);
        let Op::Create { node } = &mut b.ops[i] else { unreachable!() };
        let node = std::sync::Arc::make_mut(node);
        inferred.extend(layout.infer(node).map(|c| (node.id, c)));
    }
    b.warnings.extend(crate::layout::inferred_note(&inferred));
    b.ops.extend(b.detached.into_iter().map(|(id, layout)| Op::set(id, "layout", layout)));
    crate::layout::resize_edits(b.ctx.doc, b.geometry, false, &mut b.ops);
    if b.ops.is_empty() {
        return Err(CommandError::new("no_op", "the markup matches the layers as they are; nothing to change"));
    }
    let mut out = CommandOutput::ops(b.ops).select(b.select);
    out.warnings = b.warnings;
    out.placements = b.placements;
    Ok(out)
}

#[cfg(test)]
mod tests;
