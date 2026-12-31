//! Document → IR lowering.
//!
//! Walks the subtree under the requested node, asks the [`Provider`] how it is laid out, reads
//! the design system from the document (variables bound to properties, semantics, instances and
//! their components, content direction), lays the subtree out with `vangogh-layout` so every IR node
//! carries its computed box, and normalizes sizing so emitters can map it literally. The main
//! components the tree's instances show are lowered too, as the document's component definitions.

mod vectors;

use std::cell::{OnceCell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap};

use vangogh_layout::{
    Align, AutoLayout, Axis, Constraint, Gap, LayoutMode, LayoutNode, LayoutStyle, LayoutTree, MainAlign, Measure,
    Measured, Sizing, Track,
};
use vangogh_schema::{
    BlendMode, ComponentPropertyType, ComponentPropertyValue, Document, Effect, GradientKind, ImageScaleMode,
    LayoutDirection, LineCap, MaskType, Node, NodeId, NodeKind, Paint, Role, StrokeAlign, StrokeCap, StrokeJoin,
    TextAlign, TextAlignV, TextCase, TextData, TextDecoration, TextDecorationStyle, TextResize, TextStyle, Vec2,
    split_property_key, variant_values,
};

use crate::CodegenError;
use crate::ir::*;
use crate::provider::{Prop, Provider, Side, stored_style};

/// Deepest layer tree lowering accepts (documents are far shallower; this guards the recursion).
pub const MAX_DEPTH: usize = 128;

/// Lower the subtree rooted at `root` (a screen, frame or any layer) to IR.
///
/// The root is placed at (0, 0) and its own rotation is dropped. Hidden layers are skipped
/// (a hidden root is still lowered). Errors: unknown id, a document or page id, a tree deeper
/// than [`MAX_DEPTH`].
pub fn lower(doc: &Document, root: NodeId, provider: &dyn Provider) -> Result<IrDocument, CodegenError> {
    let node = doc.nodes.get(&root).ok_or(CodegenError::NodeNotFound(root))?;
    if !node.kind.is_scene() {
        return Err(CodegenError::NotRenderable { id: root, kind: node.kind });
    }
    let mut children: BTreeMap<NodeId, Vec<&Node>> = BTreeMap::new();
    for n in doc.nodes.values() {
        if let Some(p) = n.parent {
            children.entry(p).or_default().push(n);
        }
    }
    for list in children.values_mut() {
        list.sort_by(|a, b| (&a.index, a.id).cmp(&(&b.index, b.id)));
    }
    let lw =
        Lowerer { doc, provider, children, definition: false, wanted: RefCell::default(), tokens: OnceCell::new() };
    let ir = lw.tree(node)?;
    // The components the instances show, and those their mains' instances show.
    let mut components: Vec<IrComponentDef> = Vec::new();
    let mut done: BTreeSet<NodeId> = BTreeSet::new();
    let def = Lowerer { definition: true, ..lw };
    loop {
        let next = def.wanted.borrow().iter().copied().find(|s| !done.contains(s));
        let Some(source) = next else { break };
        done.insert(source);
        if let Some(d) = def.definition(source)? {
            components.push(d);
        }
    }
    Ok(IrDocument { format: IR_FORMAT.into(), root: ir, components })
}

/// The content direction at `n`: its own, else the nearest ancestor's, else left to right.
fn direction_at(doc: &Document, n: &Node) -> LayoutDirection {
    let mut at = Some(n);
    while let Some(x) = at {
        if let Some(d) = x.layout_direction {
            return d;
        }
        at = x.parent.and_then(|p| doc.nodes.get(&p)).map(|p| &**p);
    }
    LayoutDirection::Ltr
}

/// Only a move: no rotation, skew or mirroring.
fn is_move(t: &vangogh_geometry::Affine) -> bool {
    t.a == 1.0 && t.b == 0.0 && t.c == 0.0 && t.d == 1.0
}

/// Layout-tree id of a document node.
fn lid(id: NodeId) -> u64 {
    ((id.session as u64) << 32) | id.counter as u64
}

fn apply_bounds(ir: &mut IrNode, tree: &LayoutTree) {
    if let Some(l) = tree.layout(vangogh_layout::NodeId(lid(ir.source))) {
        ir.layout.bounds = if ir.layout.transformed() {
            // Laid out as its bounding box (see `Lowerer::one`): its own box, from its corner.
            // Rotated or skewed it keeps its size; mirrored only, layout may resize it.
            let keep = ir.layout.rotation != 0.0 || ir.layout.skew != 0.0;
            let (w, h) = if keep { (ir.layout.bounds.width, ir.layout.bounds.height) } else { (l.width, l.height) };
            let [left, top, ..] = ir.layout.turned_box(w, h);
            IrRect { x: l.x - left, y: l.y - top, width: w, height: h }
        } else {
            IrRect { x: l.x, y: l.y, width: l.width, height: l.height }
        };
    }
    for c in &mut ir.children {
        apply_bounds(c, tree);
    }
}

/// What a child needs to know about its parent.
struct Parent<'s> {
    style: &'s LayoutStyle,
    /// The parent's effective sizing (after normalization).
    sizing: IrAxes<IrSizing>,
    direction: LayoutDirection,
}

struct Lowerer<'a> {
    doc: &'a Document,
    provider: &'a dyn Provider,
    children: BTreeMap<NodeId, Vec<&'a Node>>,
    /// Lowering a component definition: layers a boolean property shows are kept even when the
    /// main hides them, and layers carry their property wiring.
    definition: bool,
    /// Components (mains or sets) the lowered instances refer to, to define.
    wanted: RefCell<BTreeSet<NodeId>>,
    /// One index for names and units, both derived from the actual theme export.
    tokens: OnceCell<HashMap<String, (String, vangogh_tokens::Kind)>>,
}

fn fin(v: f64) -> f64 {
    if v.is_finite() { v } else { 0.0 }
}

/// A dash pattern as the canvas draws it (vangogh-render `dash_effect`): an odd list repeats
/// (`[4]` is 4 on, 4 off), so every format gets pairs; none when nothing is drawn.
fn dashes(d: &[f64]) -> Vec<f64> {
    if !d.iter().any(|v| *v > 0.0) {
        return Vec::new();
    }
    let d: Vec<f64> = d.iter().map(|v| nonneg(*v)).collect();
    if d.len() % 2 == 1 { [d.clone(), d].concat() } else { d }
}

fn nonneg(v: f64) -> f64 {
    if v.is_finite() && v > 0.0 { v } else { 0.0 }
}

impl<'a> Lowerer<'a> {
    /// The variable bound to `prop` of `n`: directly, or through the style linked to it.
    fn bound<T>(&self, n: &Node, prop: Prop, fallback: T) -> Option<StyleValue<T>> {
        let direct = n.bound_variables.as_ref().and_then(|b| b.get(&prop.path()).copied());
        let styled = || {
            let s = n.styles.as_deref()?;
            let style = match prop {
                Prop::Fill(_) => s.fill,
                Prop::Stroke(_) => s.stroke,
                Prop::EffectColor(_) => s.effect,
                Prop::FontSize | Prop::LineHeight | Prop::LetterSpacing => s.text,
                _ => None,
            }?;
            self.doc.nodes.get(&style)?.bound_variables.as_ref()?.get(&prop.style_path()?).copied()
        };
        let var = self.doc.nodes.get(&direct.or_else(styled)?)?;
        let code = var.variable.as_ref().map(|v| &v.code_syntax).filter(|c| !c.is_empty()).map(|c| IrCodeSyntax {
            web: c.web.clone(),
            ios: c.ios.clone(),
            android: c.android.clone(),
        });
        let tokens = self.tokens.get_or_init(|| {
            let set = vangogh_doc::token_set::export_token_set(self.doc).set;
            let platform = match vangogh_tokens::platform_view(&set) {
                std::borrow::Cow::Borrowed(_) => set,
                std::borrow::Cow::Owned(view) => view,
            };
            platform.collections.into_iter().flat_map(|c| c.variables).map(|v| (v.id, (v.name, v.kind))).collect()
        });
        let entry = tokens.get(&var.id.to_string());
        let name = entry.map_or(&var.name, |(name, _)| name).clone();
        let unitless = entry
            .is_some_and(|(_, kind)| matches!(kind, vangogh_tokens::Kind::Number | vangogh_tokens::Kind::FontWeight));
        Some(StyleValue::Token { name, fallback, code_syntax: code, unitless })
    }

    fn value<T: Copy>(&self, n: &Node, prop: Prop, v: T) -> StyleValue<T> {
        self.bound(n, prop, v).unwrap_or_else(|| StyleValue::raw(v))
    }

    /// Lower `n` as the root of a tree: lowered, laid out, its boxes applied.
    fn tree(&self, n: &'a Node) -> Result<IrNode, CodegenError> {
        let mut out = Vec::with_capacity(1);
        self.node(n, None, 0, &mut out)?;
        let (mut ir, lnode) = out.pop().expect("the root was lowered");
        let mut tree = LayoutTree::new(lnode).map_err(|e| CodegenError::Layout(e.to_string()))?;
        tree.compute();
        apply_bounds(&mut ir, &tree);
        Ok(ir)
    }

    /// Role, name and heading level from the layer's semantics.
    fn semantics(&self, n: &Node) -> Option<IrSemantics> {
        let s = n.semantics.as_deref()?;
        let role = s.role.and_then(|r| {
            Some(match r {
                Role::Button => IrRole::Button,
                Role::Link => IrRole::Link,
                Role::Heading => IrRole::Heading,
                Role::Image => IrRole::Image,
                Role::TextField => IrRole::TextField,
                Role::List => IrRole::List,
                Role::ListItem => IrRole::ListItem,
                Role::Navigation => IrRole::Navigation,
                Role::Header => IrRole::Header,
                Role::Footer => IrRole::Footer,
                Role::Main => IrRole::Main,
                Role::Section => IrRole::Section,
                Role::Checkbox => IrRole::Checkbox,
                Role::Radio => IrRole::Radio,
                Role::Switch => IrRole::Switch,
                Role::Tab => IrRole::Tab,
                Role::MenuItem => IrRole::MenuItem,
                Role::Slider => IrRole::Slider,
                Role::Dialog => IrRole::Dialog,
                Role::Presentation => IrRole::Presentation,
                // An icon's or a card's look says enough; a label still names it.
                Role::Icon | Role::Card => return None,
            })
        });
        let named = |t: &Option<String>| t.clone().filter(|t| !t.trim().is_empty());
        let label = if s.role == Some(Role::Image) { named(&s.alt).or(named(&s.label)) } else { named(&s.label) };
        (role.is_some() || label.is_some()).then_some(IrSemantics { role, label, level: s.level })
    }

    /// An instance as a component reference: the component's name, its code link, the variant
    /// and the property values it sets. It refers to a definition the document generates when
    /// there is no code link and the instance is what its properties say (no other overrides).
    fn component(&self, n: &Node) -> Option<IrComponent> {
        let inst = n.instance.as_deref()?;
        let main = self.doc.nodes.get(&inst.component_id).filter(|m| m.kind == NodeKind::Component)?;
        let set = main.parent.and_then(|p| self.doc.nodes.get(&p)).filter(|p| p.kind == NodeKind::ComponentSet);
        let owner = set.unwrap_or(main);
        let link = |x: &Node| x.semantics.as_ref().and_then(|s| s.code_link.clone()).filter(|l| !l.trim().is_empty());
        let import = link(owner).or_else(|| link(main));
        let mut props: BTreeMap<String, IrPropValue> = BTreeMap::new();
        if set.is_some() {
            for (k, v) in variant_values(&main.name).unwrap_or_default() {
                props.insert(k, IrPropValue::Variant { value: v });
            }
        }
        let defs = owner.component.as_ref().map(|c| &c.component_property_definitions);
        let mut expressible = inst.overrides.is_empty();
        for (key, value) in &inst.component_properties {
            let kind = defs.and_then(|d| d.get(key)).map(|d| d.kind);
            let name = split_property_key(key).0.to_string();
            match (kind, value) {
                (Some(ComponentPropertyType::Text), ComponentPropertyValue::String(t)) => {
                    props.insert(name, IrPropValue::Text { value: t.clone() });
                }
                (Some(ComponentPropertyType::Boolean), ComponentPropertyValue::Boolean(b)) => {
                    props.insert(name, IrPropValue::Boolean { value: *b });
                }
                // Variants come from the main; swaps and slots aren't props in code (yet).
                (Some(ComponentPropertyType::Variant), _) => {}
                _ => expressible = false,
            }
        }
        // Slot content is the instance's own: a reference can't carry it (yet).
        let expressible = expressible && !self.has_own_content(n.id);
        let source = (import.is_none() && expressible).then_some(owner.id);
        if let Some(s) = source {
            self.wanted.borrow_mut().insert(s);
        }
        Some(IrComponent { name: owner.name.clone(), import, source, props })
    }

    /// Whether an instance holds layers of its own (slot content): any not copied from a main.
    fn has_own_content(&self, instance: NodeId) -> bool {
        self.children
            .get(&instance)
            .into_iter()
            .flatten()
            .any(|c| c.instance_source.is_none() || self.has_own_content(c.id))
    }

    /// The definition of a main component or set: its properties and each variant, lowered.
    fn definition(&self, source: NodeId) -> Result<Option<IrComponentDef>, CodegenError> {
        let Some(owner) = self.doc.nodes.get(&source) else { return Ok(None) };
        let mains: Vec<&Node> = match owner.kind {
            NodeKind::ComponentSet => self
                .children
                .get(&source)
                .into_iter()
                .flatten()
                .copied()
                .filter(|c| c.kind == NodeKind::Component)
                .collect(),
            NodeKind::Component => vec![&**owner],
            _ => return Ok(None),
        };
        let data = owner.component.as_deref();
        let mut props = Vec::new();
        for (key, d) in data.map(|c| &c.component_property_definitions).into_iter().flatten() {
            let name = split_property_key(key).0.to_string();
            let (kind, default) = match (d.kind, &d.default_value) {
                (ComponentPropertyType::Text, Some(ComponentPropertyValue::String(t))) => {
                    (IrPropKind::Text, IrPropValue::Text { value: t.clone() })
                }
                (ComponentPropertyType::Boolean, Some(ComponentPropertyValue::Boolean(b))) => {
                    (IrPropKind::Boolean, IrPropValue::Boolean { value: *b })
                }
                (ComponentPropertyType::Variant, v) => {
                    let first = d.variant_options.first().cloned().unwrap_or_default();
                    let value = match v {
                        Some(ComponentPropertyValue::String(s)) => s.clone(),
                        _ => first,
                    };
                    (IrPropKind::Variant, IrPropValue::Variant { value })
                }
                _ => continue,
            };
            props.push(IrPropDef { name, kind, default, options: d.variant_options.clone() });
        }
        let mut variants = Vec::with_capacity(mains.len());
        for m in &mains {
            let values = if owner.kind == NodeKind::ComponentSet {
                variant_values(&m.name).unwrap_or_default()
            } else {
                BTreeMap::new()
            };
            variants.push(IrVariant { values, root: self.tree(m)? });
        }
        // The default variant (every variant property at its default) first.
        let is_default = |v: &IrVariant| {
            props.iter().filter(|p| p.kind == IrPropKind::Variant).all(|p| match &p.default {
                IrPropValue::Variant { value } => v.values.get(&p.name) == Some(value),
                _ => true,
            })
        };
        if let Some(k) = variants.iter().position(is_default) {
            let d = variants.remove(k);
            variants.insert(0, d);
        }
        Ok(Some(IrComponentDef {
            source,
            name: owner.name.clone(),
            description: data.map(|c| c.description.clone()).unwrap_or_default(),
            props,
            variants,
        }))
    }

    /// The component properties wired to a main's layer (definitions only).
    fn bind(&self, n: &Node) -> Option<IrBind> {
        let r = n.component_property_references.as_deref().filter(|_| self.definition)?;
        let name = |k: &Option<String>| k.as_deref().map(|k| split_property_key(k).0.to_string());
        let b = IrBind { text: name(&r.characters).filter(|_| n.kind == NodeKind::Text), visible: name(&r.visible) };
        (b.text.is_some() || b.visible.is_some()).then_some(b)
    }

    /// Lower `n` and its subtree, appending to `out`. This is the recursion: its frame is kept
    /// small (the node itself is built by [`Self::one`] and boxed) so deep trees fit the stack.
    fn node(
        &self,
        n: &'a Node,
        parent: Option<&Parent>,
        depth: usize,
        out: &mut Vec<(IrNode, LayoutNode)>,
    ) -> Result<(), CodegenError> {
        if depth > MAX_DEPTH {
            return Err(CodegenError::TooDeep(n.id));
        }
        let mut this = self.one(n, parent, depth)?;
        if n.kind.is_container() && n.kind != NodeKind::BooleanOp {
            let mut kids = Vec::new();
            {
                let me = Parent { style: &this.1.style, sizing: this.2, direction: this.3 };
                for c in self.visible_children(n) {
                    self.node(c, Some(&me), depth + 1, &mut kids)?;
                }
            }
            let (mut irs, lkids): (Vec<IrNode>, Vec<LayoutNode>) = kids.into_iter().unzip();
            if let Some(l) = this.1.style.layout.as_ref().filter(|l| l.mode == LayoutMode::Grid) {
                place_grid(&mut irs, &lkids, l.grid.columns.len());
            }
            this.0.children = irs;
            this.1.children = lkids;
        }
        let (ir, lnode, _, _) = *this;
        out.push((ir, lnode));
        Ok(())
    }

    /// Lower `n` alone (no children): its IR node, its layout node, its effective sizing and its
    /// content direction.
    #[inline(never)]
    #[allow(clippy::type_complexity)]
    fn one(
        &self,
        n: &'a Node,
        parent: Option<&Parent>,
        depth: usize,
    ) -> Result<Box<(IrNode, LayoutNode, IrAxes<IrSizing>, LayoutDirection)>, CodegenError> {
        let mut style = self.provider.layout(n).unwrap_or_else(|| stored_style(n));
        style.visible = true;
        if !n.kind.is_frame_like() {
            style.layout = None; // only frames (and components, instances) can have auto layout
        }
        let direction = match parent {
            None => direction_at(self.doc, n),
            Some(p) => n.layout_direction.unwrap_or(p.direction),
        };
        style.direction = match direction {
            LayoutDirection::Ltr => vangogh_layout::Direction::Ltr,
            LayoutDirection::Rtl => vangogh_layout::Direction::Rtl,
        };
        let shown_direction = match parent {
            None => (direction == LayoutDirection::Rtl).then_some(IrDirection::Rtl),
            Some(p) => (direction != p.direction).then_some(match direction {
                LayoutDirection::Ltr => IrDirection::Ltr,
                LayoutDirection::Rtl => IrDirection::Rtl,
            }),
        };
        if parent.is_none() {
            style.position = vangogh_layout::Point::default();
            style.absolute = false;
        } else if !is_move(&n.transform) {
            // A rotated, skewed or mirrored layer takes its bounding box in layout, as on the
            // canvas (vangogh-doc `layout_style`); `apply_bounds` finds its own box again.
            let bx = n.transform.bounds_of(n.size);
            style.position = vangogh_layout::Point::new(bx.x, bx.y);
            if !vangogh_doc::layout::resizable(n) {
                style.size = vangogh_layout::Size::new(bx.w, bx.h);
                style.sizing = vangogh_layout::Axes::splat(Sizing::Fixed);
            }
        }
        let position = match parent {
            None => IrPosition::Root,
            Some(p) if p.style.layout.is_some() && !style.absolute => IrPosition::Flow,
            Some(_) => IrPosition::Absolute,
        };

        let component = self.component(n);
        let (paints, image) = self.fills(n);
        let kind = match n.kind {
            _ if component.is_some() => IrKind::ComponentRef,
            NodeKind::Text => IrKind::Text,
            NodeKind::Line | NodeKind::Polygon | NodeKind::Star | NodeKind::Vector | NodeKind::BooleanOp => {
                IrKind::Vector
            }
            // A pie or ring is a path.
            NodeKind::Ellipse if n.arc.is_some_and(|a| !a.is_full()) => IrKind::Vector,
            NodeKind::Rectangle | NodeKind::Ellipse if image.is_some() => IrKind::Image,
            _ => match style.layout.as_ref().map(|l| l.mode) {
                Some(LayoutMode::Grid) => IrKind::Grid,
                Some(_) => IrKind::Stack,
                None => IrKind::Box,
            },
        };
        let (fills, image) = match (kind, image) {
            (IrKind::Image, Some((img, rest))) => (rest, Some(img)),
            (_, Some(_)) | (_, None) => (paints, None),
        };

        let sizing = effective_sizing(n, &style, parent, position);
        let mut notes = Vec::new();
        let (rotation, flip_x, skew) = if parent.is_some() { rotation(n) } else { (0.0, false, 0.0) };
        let auto_layout = style.layout.as_ref().map(|al| self.auto_layout(n, al));
        if n.kind.is_frame_like() && auto_layout.is_none() && self.visible_children(n).next().is_some() {
            notes.push(IrNote {
                code: IrNoteCode::AbsoluteLayout,
                message: "Absolute layout: add auto layout to this frame in vanGogh for responsive code.".into(),
            });
        }
        if (n.kind.is_frame_like() || n.kind == NodeKind::Rectangle)
            && n.corner_radius > 0.0
            && n.corner_smoothing.is_some_and(|s| s > 0.0)
        {
            notes.push(IrNote {
                code: IrNoteCode::Approximation,
                message: "Corner smoothing is exported as a plain corner radius (CSS has no smoothed corners).".into(),
            });
        }
        if n.fills.iter().any(|p| {
            matches!(p, Paint::Image { rotation, filters, .. }
                if rotation.is_some_and(|r| r != 0.0) || filters.is_some_and(|f| !f.is_neutral()))
        }) {
            notes.push(IrNote {
                code: IrNoteCode::Approximation,
                message: "Image rotation and adjustments are not exported; export the edited image instead.".into(),
            });
        }
        let vector = match kind {
            IrKind::Vector if n.kind == NodeKind::BooleanOp => Some(self.boolean(n, &mut notes, depth)?),
            IrKind::Vector => Some(vectors::vector(n, &mut notes)),
            _ => None,
        };
        // A shape outline (vangogh-render `shape_path`): boxes, frames, ellipses, polygons and
        // stars, closed vector paths, booleans; not groups, texts or lines.
        let outlined = match n.kind {
            NodeKind::Group | NodeKind::Text | NodeKind::Line | NodeKind::Slice => false,
            NodeKind::Vector => vector.as_ref().is_some_and(|v| v.fill_path.is_some()),
            _ => true,
        };

        let layout = IrLayout {
            // Its own size until laid out (a rotated or skewed layer keeps it, see `apply_bounds`).
            bounds: IrRect { x: 0.0, y: 0.0, width: n.size.w, height: n.size.h },
            width: self.bound(n, Prop::Width, nonneg(n.size.w)),
            height: self.bound(n, Prop::Height, nonneg(n.size.h)),
            position,
            sizing,
            min: IrAxes { x: style.min.x.map(nonneg), y: style.min.y.map(nonneg) },
            max: IrAxes { x: style.max.x.map(nonneg), y: style.max.y.map(nonneg) },
            constraints: IrAxes { x: constraint(style.constraints.x), y: constraint(style.constraints.y) },
            align_self: (position == IrPosition::Flow).then_some(style.align_self).flatten().map(align),
            justify_self: (position == IrPosition::Flow).then_some(style.justify_self).flatten().map(align),
            grid: None,
            rotation,
            flip_x,
            skew,
            auto_layout,
            direction: shown_direction,
        };

        let ir = IrNode {
            source: n.id,
            kind,
            name: n.name.clone(),
            layout,
            style: self.style(n, fills),
            shape: if n.kind == NodeKind::Ellipse { IrShape::Ellipse } else { IrShape::Rectangle },
            semantics: self.semantics(n),
            text: n.text.as_ref().map(|t| self.text(n, t)),
            vector,
            image,
            component,
            bind: self.bind(n),
            // Exported on its own, a mask is drawn as it is (vangogh-render `draw_node`): it
            // masks only the layers above it.
            mask: n.mask.filter(|_| parent.is_some()).map(|m| match m {
                MaskType::Alpha => IrMaskKind::Alpha,
                // The canvas fills an outline mask's shape (vangogh-render `draw_mask`); a layer
                // with none (a group, a text, a line, an open path) masks with what it draws.
                MaskType::Vector if outlined => IrMaskKind::Vector,
                MaskType::Vector => IrMaskKind::Alpha,
                MaskType::Luminance => IrMaskKind::Luminance,
            }),
            notes,
            children: Vec::new(),
        };

        let mut lnode = LayoutNode::new(lid(n.id), style);
        if n.kind == NodeKind::Text {
            let m =
                self.provider.measure(n).unwrap_or(Measure::Static(Measured::size(nonneg(n.size.w), nonneg(n.size.h))));
            lnode = lnode.with_measure(m);
        }
        Ok(Box::new((ir, lnode, sizing, direction)))
    }

    /// The children to lower: the visible ones, and in a definition those a boolean property shows.
    fn visible_children(&self, n: &Node) -> impl Iterator<Item = &'a Node> + '_ {
        let shown = |c: &Node| {
            c.visible
                || (self.definition && c.component_property_references.as_ref().is_some_and(|r| r.visible.is_some()))
        };
        self.children
            .get(&n.id)
            .into_iter()
            .flatten()
            .copied()
            .filter(move |c| shown(c) && c.kind.is_scene() && c.kind != NodeKind::Slice)
    }

    fn auto_layout(&self, n: &Node, al: &AutoLayout) -> IrAutoLayout {
        let side = |s: Side, v: f64| self.value(n, Prop::Padding(s), nonneg(v));
        IrAutoLayout {
            mode: match al.mode {
                LayoutMode::Horizontal => IrLayoutMode::Horizontal,
                LayoutMode::Vertical => IrLayoutMode::Vertical,
                LayoutMode::Grid => IrLayoutMode::Grid,
            },
            wrap: al.wrap && al.mode != LayoutMode::Grid,
            gap: match al.gap {
                Gap::Fixed(g) => IrGap::Fixed { value: self.value(n, Prop::Gap, fin(g)) },
                Gap::Auto => IrGap::Auto,
            },
            cross_gap: self.value(n, Prop::CrossGap, nonneg(al.cross_gap)),
            padding: IrSides {
                top: side(Side::Top, al.padding.top),
                right: side(Side::Right, al.padding.right),
                bottom: side(Side::Bottom, al.padding.bottom),
                left: side(Side::Left, al.padding.left),
            },
            main_align: main_align(al.main_align),
            cross_align: align(al.cross_align),
            wrap_content_align: main_align(al.wrap_content_align),
            strokes_in_layout: al.strokes_in_layout,
            reverse_z: al.reverse_z,
            grid: (al.mode == LayoutMode::Grid).then(|| IrGridTracks {
                columns: al.grid.columns.iter().map(track).collect(),
                rows: al.grid.rows.iter().map(track).collect(),
                column_gap: self.value(n, Prop::GridColumnGap, nonneg(al.grid.column_gap)),
                row_gap: self.value(n, Prop::GridRowGap, nonneg(al.grid.row_gap)),
            }),
        }
    }

    /// Visible fills as IR paints, plus the top paint split off when it is an image.
    #[allow(clippy::type_complexity)]
    fn fills(&self, n: &Node) -> (Vec<IrPaint>, Option<(IrImage, Vec<IrPaint>)>) {
        let paints = self.paints(n, &n.fills, Some(Prop::Fill));
        let image = match paints.last() {
            Some(IrPaint::Image { hash, width, height, scale_mode, opacity, .. })
                if *opacity >= 1.0 && *scale_mode != IrImageScale::Tile =>
            {
                let img = IrImage { hash: hash.clone(), width: *width, height: *height, scale_mode: *scale_mode };
                Some((img, paints[..paints.len() - 1].to_vec()))
            }
            _ => None,
        };
        (paints, image)
    }

    /// Visible paints of `list` as IR paints; `prop` names the property a variable binds them by
    /// (`None`: paints no variable can drive, like a text run's).
    fn paints(&self, n: &Node, list: &[Paint], prop: Option<fn(usize) -> Prop>) -> Vec<IrPaint> {
        let (w, h) = (nonneg(n.size.w), nonneg(n.size.h));
        list.iter()
            .enumerate()
            .filter(|(_, p)| p.visible() && p.opacity() > 0.0)
            .filter_map(|(i, p)| match p {
                Paint::Solid { color, opacity, .. } => {
                    let c = crate::names::with_alpha(*color, *opacity as f64);
                    Some(IrPaint::Solid {
                        color: prop.map_or_else(|| StyleValue::raw(c), |prop| self.value(n, prop(i), c)),
                    })
                }
                Paint::Gradient { kind, stops, handles, opacity, .. } => {
                    let at = |k: usize, fx: f64, fy: f64| {
                        let p = handles.get(k).copied().unwrap_or(Vec2::new(fx, fy));
                        IrPoint { x: fin(p.x) * w, y: fin(p.y) * h }
                    };
                    let mut stops: Vec<IrStop> = stops
                        .iter()
                        .map(|s| IrStop {
                            position: (s.position as f64).clamp(0.0, 1.0),
                            color: crate::names::with_alpha(s.color, *opacity as f64),
                        })
                        .collect();
                    stops.sort_by(|a, b| a.position.total_cmp(&b.position));
                    if stops.is_empty() {
                        return None;
                    }
                    Some(IrPaint::Gradient {
                        kind: match kind {
                            GradientKind::Linear => IrGradientKind::Linear,
                            GradientKind::Radial => IrGradientKind::Radial,
                            GradientKind::Angular => IrGradientKind::Angular,
                            GradientKind::Diamond => IrGradientKind::Diamond,
                        },
                        start: at(0, 0.5, 0.5),
                        end: at(1, 1.0, 0.5),
                        width: at(2, 0.5, 1.0),
                        stops,
                    })
                }
                Paint::Image { hash, width, height, scale_mode, scale, opacity, .. } => Some(IrPaint::Image {
                    hash: hash.clone(),
                    width: *width,
                    height: *height,
                    scale_mode: match scale_mode {
                        ImageScaleMode::Fill => IrImageScale::Fill,
                        ImageScaleMode::Fit => IrImageScale::Fit,
                        ImageScaleMode::Crop => IrImageScale::Crop,
                        ImageScaleMode::Tile => IrImageScale::Tile,
                    },
                    scale: if scale.is_finite() { *scale as f64 } else { 1.0 },
                    opacity: (*opacity as f64).clamp(0.0, 1.0),
                }),
            })
            .collect()
    }

    /// A text layer's characters, its styled ranges and its list paragraphs.
    fn text(&self, n: &Node, t: &TextData) -> IrText {
        let runs = t
            .runs
            .iter()
            .filter(|r| r.start < r.end)
            .map(|r| IrTextRun { start: r.start, end: r.end, style: self.run_style(n, t, &r.style) })
            .filter(|r| r.style != IrRunStyle::default())
            .collect();
        let markers = vangogh_schema::text::list_markers(t);
        let paragraphs = if markers.iter().any(Option::is_some) {
            markers
                .into_iter()
                .enumerate()
                .map(|(i, marker)| IrParagraph { indent: t.paragraph(i).indent, marker })
                .collect()
        } else {
            Vec::new()
        };
        IrText { content: t.characters.clone(), runs, paragraphs }
    }

    /// What a run changes, resolved as it shows: a letter spacing in % follows the run's size, a
    /// decoration, the features and the axes are given whole.
    fn run_style(&self, n: &Node, t: &TextData, s: &TextStyle) -> IrRunStyle {
        let r = t.resolve(Some(s));
        let base = t.resolve(None);
        let changed_spacing = s.letter_spacing.is_some() || (s.font_size.is_some() && t.letter_spacing.is_percent());
        let decorated = s.decoration.is_some()
            || s.decoration_style.is_some()
            || s.decoration_offset.is_some()
            || s.decoration_thickness.is_some();
        let (own, layer) = (decoration(t, Some(s)), decoration(t, None));
        let finite = |m: &BTreeMap<String, f64>| -> BTreeMap<String, f64> {
            m.iter().filter(|(_, v)| v.is_finite()).map(|(k, v)| (k.clone(), *v)).collect()
        };
        IrRunStyle {
            font_family: s.font_family.clone().filter(|f| *f != t.font_family),
            font_weight: s.font_weight.filter(|w| *w != t.font_weight).map(|w| w.clamp(1, 1000)),
            italic: s.italic.filter(|i| *i != t.italic),
            font_size: s.font_size.filter(|v| *v != t.font_size).map(nonneg),
            letter_spacing: changed_spacing.then(|| fin(r.letter_spacing)).filter(|v| *v != fin(base.letter_spacing)),
            decoration: (decorated && own != layer).then(|| {
                own.unwrap_or(IrDecoration {
                    line: IrDecorationLine::None,
                    style: IrDecorationStyle::Solid,
                    offset: None,
                    thickness: None,
                })
            }),
            case: s.case.filter(|c| *c != t.case).map(case),
            fills: s.fills.as_ref().map(|f| self.paints(n, f, None)),
            link: s.link.clone(),
            features: s.features.as_ref().map(|_| r.features.clone()).filter(|f| *f != base.features),
            variations: s.variations.as_ref().map(|_| finite(&r.variations)).filter(|v| *v != finite(&base.variations)),
        }
    }

    fn style(&self, n: &Node, fills: Vec<IrPaint>) -> IrStyle {
        let strokes = self.paints(n, &n.strokes, Some(Prop::Stroke));
        let weight = nonneg(n.stroke_weight);
        // The canvas draws no stroke on text (vangogh-render `draw_node`), so neither does code.
        let stroke = (!strokes.is_empty() && weight > 0.0 && n.kind != NodeKind::Text).then(|| {
            let ss = n.stroke_style.clone().unwrap_or_default();
            IrStroke {
                paints: strokes,
                weight: self.value(n, Prop::StrokeWeight, weight),
                align: match ss.align.unwrap_or(match n.kind {
                    NodeKind::Line | NodeKind::Vector => StrokeAlign::Center,
                    _ => StrokeAlign::Inside,
                }) {
                    StrokeAlign::Inside => IrStrokeAlign::Inside,
                    StrokeAlign::Center => IrStrokeAlign::Center,
                    StrokeAlign::Outside => IrStrokeAlign::Outside,
                },
                dashes: dashes(&ss.dashes),
                join: match ss.join {
                    StrokeJoin::Miter => IrStrokeJoin::Miter,
                    StrokeJoin::Round => IrStrokeJoin::Round,
                    StrokeJoin::Bevel => IrStrokeJoin::Bevel,
                },
                // A line with an arrowhead draws round ends, so the head's tip meets the line.
                cap: match ss.cap {
                    _ if n.kind == NodeKind::Line
                        && n.line.is_some_and(|l| l.start_cap == LineCap::Arrow || l.end_cap == LineCap::Arrow) =>
                    {
                        IrStrokeCap::Round
                    }
                    StrokeCap::None => IrStrokeCap::None,
                    StrokeCap::Round => IrStrokeCap::Round,
                    StrokeCap::Square => IrStrokeCap::Square,
                },
                weights: ss.weights.filter(|_| n.kind.is_frame_like() || n.kind == NodeKind::Rectangle).map(|w| {
                    IrSides {
                        top: nonneg(w.top),
                        right: nonneg(w.right),
                        bottom: nonneg(w.bottom),
                        left: nonneg(w.left),
                    }
                }),
            }
        });
        let radius_kinds = n.kind.is_frame_like() || n.kind == NodeKind::Rectangle;
        let r = nonneg(n.corner_radius).min(nonneg(n.size.w) / 2.0).min(nonneg(n.size.h) / 2.0);
        let corner_radius = if radius_kinds {
            self.bound(n, Prop::CornerRadius, r).or_else(|| (r > 0.0).then(|| StyleValue::raw(r)))
        } else {
            None
        };
        let opacity = fin(n.opacity as f64).clamp(0.0, 1.0);
        let opacity =
            self.bound(n, Prop::Opacity, opacity).or_else(|| (opacity < 1.0).then(|| StyleValue::raw(opacity)));
        let effects = n
            .effects
            .iter()
            .flatten()
            .enumerate()
            .filter(|(_, e)| e.visible())
            .map(|(i, e)| match e {
                Effect::DropShadow { color, x, y, blur, spread, show_shadow_behind_node, .. } => IrEffect::DropShadow {
                    color: self.value(n, Prop::EffectColor(i), *color),
                    x: fin(*x),
                    y: fin(*y),
                    blur: nonneg(*blur),
                    spread: fin(*spread),
                    behind: show_shadow_behind_node.unwrap_or(false),
                },
                Effect::InnerShadow { color, x, y, blur, spread, .. } => IrEffect::InnerShadow {
                    color: self.value(n, Prop::EffectColor(i), *color),
                    x: fin(*x),
                    y: fin(*y),
                    blur: nonneg(*blur),
                    spread: fin(*spread),
                },
                Effect::LayerBlur { blur, .. } => IrEffect::LayerBlur { blur: nonneg(*blur) },
                Effect::BackgroundBlur { blur, .. } => IrEffect::BackgroundBlur { blur: nonneg(*blur) },
            })
            .collect();
        let text = n.text.as_ref().map(|t| IrTextStyle {
            font_family: t.font_family.clone(),
            font_weight: t.font_weight.clamp(1, 1000),
            font_size: self.value(n, Prop::FontSize, nonneg(t.font_size)),
            line_height: t
                .line_height_px(t.font_size)
                .filter(|l| l.is_finite() && *l > 0.0)
                .map(|l| self.value(n, Prop::LineHeight, l)),
            letter_spacing: self
                .bound(n, Prop::LetterSpacing, fin(t.letter_spacing_px()))
                .or_else(|| (!t.letter_spacing.is_zero()).then(|| StyleValue::raw(fin(t.letter_spacing_px())))),
            line_height_percent: t
                .line_height
                .filter(|l| l.is_percent() && l.value().is_finite() && l.value() > 0.0)
                .map(|l| l.value()),
            letter_spacing_percent: (t.letter_spacing.is_percent() && !t.letter_spacing.is_zero())
                .then(|| fin(t.letter_spacing.value())),
            trim_cap_height: t.vertical_trim == vangogh_schema::VerticalTrim::CapHeight,
            align: match t.align {
                TextAlign::Left => IrTextAlign::Left,
                TextAlign::Center => IrTextAlign::Center,
                TextAlign::Right => IrTextAlign::Right,
                TextAlign::Justify => IrTextAlign::Justify,
            },
            resize: match t.resize {
                TextResize::AutoWidth => IrTextResize::AutoWidth,
                TextResize::AutoHeight => IrTextResize::AutoHeight,
                TextResize::Fixed => IrTextResize::Fixed,
            },
            italic: t.italic,
            decoration: decoration(t, None),
            case: case(t.case),
            features: t.features.clone().unwrap_or_default(),
            variations: t.variations.clone().unwrap_or_default().into_iter().filter(|(_, v)| v.is_finite()).collect(),
            paragraph_spacing: nonneg(t.paragraph_spacing),
            paragraph_indent: fin(t.paragraph_indent),
            align_v: match t.align_v {
                TextAlignV::Top => IrTextAlignV::Top,
                TextAlignV::Middle => IrTextAlignV::Middle,
                TextAlignV::Bottom => IrTextAlignV::Bottom,
            },
            max_lines: clamp_lines(t, nonneg(n.size.h), || self.provider.lines(n)),
        });
        IrStyle {
            fills,
            stroke,
            corner_radius,
            opacity,
            blend_mode: n.blend_mode.and_then(blend),
            effects,
            clips_content: n.kind.is_frame_like() && n.clips_content,
            text,
        }
    }
}

/// The decoration of the layer (`run` = None) or of a run, resolved; `None` when it draws none.
fn decoration(t: &TextData, run: Option<&TextStyle>) -> Option<IrDecoration> {
    let r = t.resolve(run);
    let line = match r.decoration {
        TextDecoration::None => return None,
        TextDecoration::Underline => IrDecorationLine::Underline,
        TextDecoration::Strikethrough => IrDecorationLine::Strikethrough,
    };
    Some(IrDecoration {
        line,
        style: match r.decoration_style {
            TextDecorationStyle::Solid => IrDecorationStyle::Solid,
            TextDecorationStyle::Dotted => IrDecorationStyle::Dotted,
            TextDecorationStyle::Wavy => IrDecorationStyle::Wavy,
        },
        offset: r.decoration_offset.filter(|v| v.is_finite()),
        thickness: r.decoration_thickness.filter(|v| v.is_finite()),
    })
}

fn case(c: TextCase) -> IrTextCase {
    match c {
        TextCase::Original => IrTextCase::Original,
        TextCase::Upper => IrTextCase::Upper,
        TextCase::Lower => IrTextCase::Lower,
        TextCase::Title => IrTextCase::Title,
        TextCase::SmallCaps => IrTextCase::SmallCaps,
    }
}

/// How many lines truncated text shows: at most `maxLines`, and in a fixed box the lines vanGogh
/// draws there (`shown`: its renderer's layout, wrapped lines included); at least one. Without a
/// renderer, the lines whose line box fits the height, paragraph spacing included, each paragraph
/// one line (the web's `clampLines` without the engine).
fn clamp_lines(t: &TextData, height: f64, shown: impl FnOnce() -> Option<usize>) -> Option<u32> {
    if !t.truncate {
        return None;
    }
    let max = t.max_lines.map(|m| m.max(1));
    if t.resize != TextResize::Fixed {
        return max;
    }
    if let Some(n) = shown() {
        return Some(u32::try_from(n).unwrap_or(u32::MAX).clamp(1, vangogh_schema::text::MAX_LINES));
    }
    let line = t
        .line_height_px(t.font_size)
        .filter(|l| l.is_finite() && *l > 0.0)
        .unwrap_or((t.font_size * AUTO_LINE_HEIGHT).round());
    let breaks = t.paragraph_count().saturating_sub(1) as u32;
    let (mut fit, mut y) = (0u32, 0.0);
    while max.is_none_or(|m| fit < m) && fit < vangogh_schema::text::MAX_LINES {
        let spacing = if fit > 0 && fit <= breaks { nonneg(t.paragraph_spacing) } else { 0.0 };
        let bottom = y + spacing + line;
        if bottom > height + 0.5 {
            break;
        }
        y = bottom;
        fit += 1;
    }
    Some(fit.max(1))
}

/// Sizing as it behaves (docs/07 + vangogh-layout's rules for combinations Figma forbids).
fn effective_sizing(n: &Node, style: &LayoutStyle, parent: Option<&Parent>, position: IrPosition) -> IrAxes<IrSizing> {
    let can_hug = style.layout.is_some() || n.kind == NodeKind::Text;
    let main = parent.and_then(|p| p.style.layout.as_ref()).and_then(|l| match l.mode {
        LayoutMode::Horizontal => Some(Axis::X),
        LayoutMode::Vertical => Some(Axis::Y),
        LayoutMode::Grid => None,
    });
    let one = |axis: Axis| {
        let mut s = match style.sizing.on(axis) {
            Sizing::Fixed => IrSizing::Fixed,
            Sizing::Hug => IrSizing::Hug,
            Sizing::Fill => IrSizing::Fill,
        };
        if s == IrSizing::Fill {
            if position != IrPosition::Flow {
                s = IrSizing::Fixed;
            } else if let (Some(m), Some(p)) = (main, parent) {
                let parent_hugs = match m {
                    Axis::X => p.sizing.x,
                    Axis::Y => p.sizing.y,
                } == IrSizing::Hug;
                if m == axis && parent_hugs {
                    s = IrSizing::Hug;
                }
            }
        }
        if s == IrSizing::Hug && !can_hug {
            s = IrSizing::Fixed;
        }
        s
    };
    IrAxes { x: one(Axis::X), y: one(Axis::Y) }
}

/// Rotation (degrees, clockwise), horizontal mirroring and skew (degrees) from the node's
/// transform: translate · rotate · skew · mirror.
fn rotation(n: &Node) -> (f64, bool, f64) {
    let d = n.transform.decompose();
    let mut deg = fin(d.rotation).to_degrees();
    let flip = d.scale.y < 0.0;
    if flip {
        // R(θ)·S(1, −1) = R(θ − 180°)·S(−1, 1)
        deg -= 180.0;
    }
    deg = deg.rem_euclid(360.0);
    if deg > 180.0 {
        deg -= 360.0;
    }
    deg = (deg * 1e6).round() / 1e6;
    if deg.abs() < 1e-6 || (deg.abs() - 360.0).abs() < 1e-6 {
        deg = 0.0;
    }
    // R(θ)·K·S(1, −1) = R(θ − 180°)·K·S(−1, 1): the skew stays.
    let skew = (fin(d.skew_x).to_degrees() * 1e6).round() / 1e6;
    (deg, flip, if skew.abs() < 1e-6 { 0.0 } else { skew })
}

fn constraint(c: Constraint) -> IrConstraint {
    match c {
        Constraint::Min => IrConstraint::Min,
        Constraint::Max => IrConstraint::Max,
        Constraint::MinMax => IrConstraint::MinMax,
        Constraint::Center => IrConstraint::Center,
        Constraint::Scale => IrConstraint::Scale,
    }
}

fn align(a: Align) -> IrAlign {
    match a {
        Align::Start => IrAlign::Start,
        Align::Center => IrAlign::Center,
        Align::End => IrAlign::End,
        Align::Baseline => IrAlign::Baseline,
    }
}

fn main_align(a: MainAlign) -> IrMainAlign {
    match a {
        MainAlign::Start => IrMainAlign::Start,
        MainAlign::Center => IrMainAlign::Center,
        MainAlign::End => IrMainAlign::End,
        MainAlign::SpaceBetween => IrMainAlign::SpaceBetween,
    }
}

fn track(t: &Track) -> IrTrack {
    match *t {
        Track::Fixed(v) => IrTrack::Fixed { value: nonneg(v) },
        Track::Fr(v) => IrTrack::Fr { value: nonneg(v) },
        Track::Hug => IrTrack::Hug,
    }
}

fn blend(b: BlendMode) -> Option<IrBlendMode> {
    Some(match b {
        BlendMode::Normal => return None,
        BlendMode::Darken => IrBlendMode::Darken,
        BlendMode::Multiply => IrBlendMode::Multiply,
        BlendMode::ColorBurn => IrBlendMode::ColorBurn,
        BlendMode::Lighten => IrBlendMode::Lighten,
        BlendMode::Screen => IrBlendMode::Screen,
        BlendMode::ColorDodge => IrBlendMode::ColorDodge,
        BlendMode::Overlay => IrBlendMode::Overlay,
        BlendMode::SoftLight => IrBlendMode::SoftLight,
        BlendMode::HardLight => IrBlendMode::HardLight,
        BlendMode::Difference => IrBlendMode::Difference,
        BlendMode::Exclusion => IrBlendMode::Exclusion,
        BlendMode::Hue => IrBlendMode::Hue,
        BlendMode::Saturation => IrBlendMode::Saturation,
        BlendMode::Color => IrBlendMode::Color,
        BlendMode::Luminosity => IrBlendMode::Luminosity,
    })
}

/// Keep the requested grid lines for CSS, plus the resolved positions for native emitters.
/// The exporter's track limit applies to placement, not the original CSS start lines.
fn place_grid(kids: &mut [IrNode], lkids: &[LayoutNode], explicit_cols: usize) {
    const LIMIT: u32 = 1000;
    let flow = lkids.iter().enumerate().filter(|(_, n)| !n.style.absolute);
    let placements = flow.clone().map(|(_, n)| {
        let mut p = n.style.grid;
        for line in [&mut p.column, &mut p.row] {
            line.start = line.start.map(|v| v.min(LIMIT));
            line.span = line.span.clamp(1, LIMIT);
        }
        p
    });
    for ((idx, node), (col, row)) in flow.zip(vangogh_layout::grid_positions(placements, explicit_cols)) {
        let line = |g: vangogh_layout::GridLine| IrGridLine { start: g.start, span: g.span.clamp(1, LIMIT) };
        kids[idx].layout.grid = Some(IrGridItem {
            column: line(node.style.grid.column),
            row: line(node.style.grid.row),
            resolved_column: col as u32,
            resolved_row: row as u32,
        });
    }
}
