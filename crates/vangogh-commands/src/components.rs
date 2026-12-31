//! Components and instances (package 5.4; docs/08 § Components; Figma parity:
//! `docs/research/figma-design-system-parity.md` §§ 1–4). A main component is a frame whose
//! layers its instances copy; the store keeps every instance in step with its main in the same
//! transaction as any edit (`Doc::apply`, D28), and edits inside an instance become overrides
//! ([`crate::overrides`]). These commands make mains, place instances and restore a deleted main.

use crate::helpers::*;
use crate::{CommandCtx, CommandError, CommandOutput, CommandResult, Registry};
use schemars::JsonSchema;
use serde::Deserialize;
use std::collections::{BTreeMap, HashMap};
use vangogh_doc::{Doc, Op};
use vangogh_geometry::Affine;
use vangogh_schema::{FractionalIndex, InstanceData, Node, NodeId, NodeKind};

pub fn register(r: &mut Registry) {
    r.register(
        "component.create",
        "Create component",
        "Make a main component (Figma's ⌥⌘K). One frame or group becomes the component in place (same name, \
         size, position and layers); anything else — a shape, several layers — is wrapped in a new component \
         that fits them. Its instances copy its layers and follow its edits.",
        create,
    );
    r.register(
        "component.createMultiple",
        "Create multiple components",
        "Make each layer its own main component (frames and groups in place, other layers wrapped).",
        create_multiple,
    );
    r.register(
        "instance.create",
        "Insert instance",
        "Place an instance of a main component (or of a component set's default variant) in `parent` (default: \
         the main's page) at x, y in the parent's space. Without x and y, a page or section puts it in free space \
         beside the main; a frame puts it right of the main (or at 0, 0) and the result says if that spot overlaps \
         layers or the frame's clipped edge. In an auto-layout parent, `position` is the slot (0 = first). The \
         instance copies the main's layers and follows its edits; edits made in the instance become overrides.",
        insert,
    );
    r.register(
        "component.restore",
        "Restore main component",
        "Bring back the deleted main component of an instance (Figma's Restore component), built from the \
         instance's layers, next to it. The instance (and every other instance of it) is linked again.",
        restore,
    );
}

// --- Create ------------------------------------------------------------------------------------

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Create {
    ids: Vec<NodeId>,
    /// The component's name (default: the frame's, group's or single layer's; "Component N" for
    /// several layers).
    name: Option<String>,
}

fn create(ctx: &mut CommandCtx, a: Create) -> CommandResult {
    let ids = paint_selection(ctx.doc, &a.ids)?;
    let mut ops = vec![];
    let id = if let [one] = ids[..] {
        make_component(ctx, one, a.name, &mut ops)?
    } else {
        wrap(ctx, &ids, a.name, &mut ops)?
    };
    Ok(CommandOutput::ops(ops).select(vec![id]))
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Ids {
    ids: Vec<NodeId>,
}

fn create_multiple(ctx: &mut CommandCtx, a: Ids) -> CommandResult {
    let ids = top_level(ctx.doc, &a.ids)?;
    let mut ops = vec![];
    let mut made = vec![];
    for id in ids {
        made.push(make_component(ctx, id, None, &mut ops)?);
    }
    Ok(CommandOutput::ops(ops).select(made))
}

/// Layers that can't become (part of) a new main: components already, layers of instances or
/// of mains (no main inside a main, Figma), and what holds a main.
fn check_can_wrap(doc: &Doc, id: NodeId) -> Result<(), CommandError> {
    let n = scene_node(doc, id)?;
    if matches!(n.kind, NodeKind::Component | NodeKind::ComponentSet) {
        return Err(CommandError::invalid(format!("{id} is a main component already")));
    }
    if matches!(n.kind, NodeKind::Section | NodeKind::Slice) {
        return Err(CommandError::invalid(format!("a {:?} can't be a component", n.kind)));
    }
    if n.instance_source.is_some() || doc.enclosing_component(id).is_some() {
        return Err(CommandError::invalid(format!(
            "{id} is inside a component or an instance; a main component can't be inside another"
        )));
    }
    if doc
        .subtree(id)
        .iter()
        .any(|d| doc.get(*d).is_some_and(|n| matches!(n.kind, NodeKind::Component | NodeKind::ComponentSet)))
    {
        return Err(CommandError::invalid(format!("{id} holds a main component; a main can't be inside another")));
    }
    Ok(())
}

/// A frame or group becomes a component in place (a new layer of kind Component with its
/// properties, taking its children); any other layer is wrapped in one that fits it.
fn make_component(
    ctx: &mut CommandCtx,
    id: NodeId,
    name: Option<String>,
    ops: &mut Vec<Op>,
) -> Result<NodeId, CommandError> {
    check_can_wrap(ctx.doc, id)?;
    let n = ctx.doc.get(id).unwrap();
    if !matches!(n.kind, NodeKind::Frame | NodeKind::Group) {
        return wrap(ctx, &[id], name, ops);
    }
    let mut c = n.clone();
    c.id = ctx.ids.next_id();
    c.kind = NodeKind::Component;
    c.component = Some(Default::default());
    // A detached copy made a component is a main of its own now.
    c.detached_from = None;
    // Components aren't screens (a top-level frame's device header).
    c.screen = None;
    if let Some(name) = name {
        c.name = name;
    }
    let cid = c.id;
    ops.push(Op::create(c));
    for child in ctx.doc.children(id) {
        let index = ctx.doc.get(*child).unwrap().index.clone();
        ops.push(Op::Move { id: *child, parent: cid, index });
    }
    ops.push(Op::Delete { id });
    Ok(cid)
}

/// Wrap layers sharing a parent in a new component that fits them, in the topmost one's place.
fn wrap(ctx: &mut CommandCtx, ids: &[NodeId], name: Option<String>, ops: &mut Vec<Op>) -> Result<NodeId, CommandError> {
    for id in ids {
        check_can_wrap(ctx.doc, *id)?;
    }
    let name = name.or_else(|| match ids {
        [one] => ctx.doc.get(*one).map(|n| n.name.clone()),
        _ => None,
    });
    let (mut f, _) = frame_around(ctx, ids, name, "make a component")?;
    if ids.len() > 1 && f.name.starts_with("Frame ") {
        let parent = f.parent.unwrap();
        f.name = unique_name(ctx.doc, parent, "Component");
    }
    f.kind = NodeKind::Component;
    f.component = Some(Default::default());
    Ok(wrap_stack(ctx.doc, f, ids, ops))
}

// --- Instances ---------------------------------------------------------------------------------

pub(crate) const INSTANCE_GAP: f64 = 40.0;

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Insert {
    /// The main component, or a component set (its default variant: the top-left one).
    component: NodeId,
    /// Where to place it (default: the page the main is on, else the first page).
    parent: Option<NodeId>,
    /// Parent coordinates. Omit both on a page or section to find room beside the main.
    x: Option<f64>,
    y: Option<f64>,
    /// In an auto-layout parent: the slot (0 = first). Omit for the end.
    position: Option<usize>,
    /// A library's component (`component` is its id there): the library and the definitions it
    /// uses, copied in first if the file doesn't have them.
    from: Option<crate::library::From>,
}

/// A set's default variant: the top-left one (Figma), by position then layer order.
pub(crate) fn default_variant(doc: &Doc, set: NodeId) -> Option<NodeId> {
    doc.children(set).iter().copied().filter(|c| doc.get(*c).is_some_and(|n| n.kind == NodeKind::Component)).min_by(
        |a, b| {
            let (ta, tb) = (doc.get(*a).unwrap().transform, doc.get(*b).unwrap().transform);
            (ta.f, ta.e).partial_cmp(&(tb.f, tb.e)).unwrap_or(std::cmp::Ordering::Equal)
        },
    )
}

/// The main `id` names: a component, or a set's default variant.
pub(crate) fn main_of(doc: &Doc, id: NodeId) -> Result<NodeId, CommandError> {
    let n = node(doc, id)?;
    match n.kind {
        NodeKind::Component => Ok(id),
        NodeKind::ComponentSet => {
            default_variant(doc, id).ok_or_else(|| CommandError::invalid(format!("component set {id} has no variants")))
        }
        k => Err(CommandError::invalid(format!("{id} is a {k:?}, not a main component"))),
    }
}

/// A new instance of `main` (properties copied by the store's instance pass).
pub(crate) fn new_instance(doc: &Doc, id: NodeId, main: NodeId, parent: NodeId, index: FractionalIndex) -> Node {
    let m = doc.get(main).expect("a main");
    let mut i = Node::new(id, NodeKind::Instance, Some(parent), index, doc.instance_name(main).unwrap_or_default());
    i.size = m.size;
    i.instance = Some(Box::new(InstanceData {
        component_id: main,
        component_properties: BTreeMap::new(),
        overrides: BTreeMap::new(),
        is_exposed_instance: false,
    }));
    i
}

fn insert(ctx: &mut CommandCtx, a: Insert) -> CommandResult {
    let mut ops = vec![];
    let (component, scratch) = crate::library::bring(ctx, a.from.as_ref(), a.component, &mut ops)?;
    // A main copied in by this command is read from the document as it will be.
    let doc: &Doc = scratch.as_ref().unwrap_or(ctx.doc);
    let main = main_of(doc, component)?;
    let m = doc.get(main).unwrap();
    // The main's page; a library main (in Definitions) places on the first page.
    let parent = match a.parent {
        Some(p) => p,
        None => doc.page_of(main).unwrap_or_else(|| first_page(ctx.doc)),
    };
    let parent = parent_for(ctx, Some(parent), NodeKind::Instance)?;
    if let Some(x) = a.x {
        check_finite("x", x)?;
    }
    if let Some(y) = a.y {
        check_finite("y", y)?;
    }
    let beside = (m.parent == Some(parent)).then(|| parent_space_bounds(m));
    let x = a.x.unwrap_or(beside.map_or(0.0, |b| b.right() + INSTANCE_GAP));
    let y = a.y.unwrap_or(beside.map_or(0.0, |b| b.y));
    let mut i = new_instance(doc, ctx.ids.next_id(), main, parent, index_at(ctx.doc, parent, a.position));
    i.transform = Affine::translate(x, y);
    let id = i.id;
    let spot = parent_space_bounds(&i);
    let mut warnings = vec![];
    ops.push(create_layer(doc, i, &mut warnings));
    let p = node(doc, parent)?;
    let searched = a.x.is_none() && a.y.is_none() && p.kind.is_screen_parent();
    // Pages and sections find free space. Elsewhere a default spot is only checked: a search could
    // leave a frame's visible area, so the caller hears where it landed and decides.
    if !searched && (a.x.is_none() || a.y.is_none()) {
        warnings.extend(crowded(doc, p, spot));
    }
    let out = CommandOutput { warnings, ..CommandOutput::ops(ops).select(vec![id]) };
    Ok(if searched { out.beside(id, main, INSTANCE_GAP) } else { out })
}

/// Whether `b` covers part of `spot`'s inside; a line (no width or height) when it runs through it.
fn crosses(b: vangogh_geometry::Rect, spot: vangogh_geometry::Rect) -> bool {
    let span =
        |at: f64, len: f64, lo: f64, hi: f64| if len > 0.0 { at < hi && at + len > lo } else { at > lo && at < hi };
    span(b.x, b.w, spot.x, spot.right()) && span(b.y, b.h, spot.y, spot.bottom())
}

/// What a default spot lands on: other layers, or a frame's clipped edge. Auto layout places the
/// instance itself.
fn crowded(doc: &Doc, parent: &Node, spot: vangogh_geometry::Rect) -> Option<String> {
    if parent.auto_layout.is_some() {
        return None;
    }
    let hit: Vec<String> = doc
        .children(parent.id)
        .iter()
        .filter_map(|&c| doc.get(c))
        .filter(|n| n.visible && crosses(parent_space_bounds(n), spot))
        .map(|n| n.id.to_string())
        .collect();
    let inside = vangogh_geometry::Rect::new(0.0, 0.0, parent.size.w, parent.size.h);
    let clipped = parent.clips_content && !parent.kind.is_screen_parent() && !inside.contains_rect(&spot);
    let mut lands = vec![];
    if !hit.is_empty() {
        lands.push(format!("overlaps {}", hit.join(", ")));
    }
    if clipped {
        lands.push("extends past its clipped edge".to_owned());
    }
    (!lands.is_empty()).then(|| {
        format!(
            "Placed at ({}, {}) in {}, where it {}. Pass x and y to place it.",
            spot.x,
            spot.y,
            parent.id,
            lands.join(" and ")
        )
    })
}

// --- Restore -----------------------------------------------------------------------------------

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Restore {
    /// An instance whose main component was deleted.
    id: NodeId,
}

/// Rebuild a deleted main from an instance of it: the instance's look (what it doesn't override
/// is what the main had), its layers with their old ids (the paths every instance of it keys its
/// layers and overrides by), nested instances as instances. Figma restores the main where it
/// was; vanGogh doesn't keep deleted layers, so it goes beside the instance.
fn restore(ctx: &mut CommandCtx, a: Restore) -> CommandResult {
    let inst = node(ctx.doc, a.id)?;
    let Some(data) = inst.instance.as_deref().filter(|_| inst.instance_source.is_none()) else {
        return Err(CommandError::invalid(format!("{} is not an instance placed on the canvas", a.id)));
    };
    if ctx.doc.main_component(a.id).is_some() {
        return Err(CommandError::invalid(format!("the main component of {} isn't missing", a.id)));
    }
    let main_id = data.component_id;
    if ctx.doc.get(main_id).is_some() {
        return Err(CommandError::invalid(format!("{main_id} is in use by another layer")));
    }
    let page = ctx.doc.page_of(a.id).unwrap_or_else(|| first_page(ctx.doc));
    let mut main = inst.clone();
    main.id = main_id;
    main.kind = NodeKind::Component;
    main.instance = None;
    main.component = Some(Default::default());
    main.parent = Some(page);
    main.index = ctx.doc.index_for_append(page);
    main.transform = Affine::IDENTITY;
    main.constraints = None;
    main.component_property_references = None;
    let mut ops = vec![Op::create(main)];
    // Its properties, from what its layers are wired to (Figma restores them): each a default
    // of what the layer shows, as the rest of the main is what the instance shows.
    let mut defs: std::collections::BTreeMap<String, vangogh_schema::ComponentPropertyDefinition> = Default::default();
    // Its layers: a layer of the main itself takes back its id; layers inside nested instances
    // are those instances' copies (new ids, paths relative to them).
    let mut ids: HashMap<NodeId, NodeId> = HashMap::from([(a.id, main_id)]);
    for d in ctx.doc.subtree(a.id).into_iter().skip(1) {
        let n = ctx.doc.get(d).unwrap();
        let Some(path) = n.instance_source.as_deref() else { continue };
        let Some(&parent) = n.parent.as_ref().and_then(|p| ids.get(p)) else { continue };
        let mut c = n.clone();
        if let [own] = path {
            if ctx.doc.get(*own).is_some() {
                return Err(CommandError::invalid(format!("layer {own} of the main is in use elsewhere")));
            }
            c.id = *own;
            c.instance_source = None;
            for (field, key, kind) in n.component_property_references.iter().flat_map(|r| r.links()) {
                use vangogh_schema::ComponentPropertyValue as V;
                let default_value = match field {
                    "visible" => Some(V::Boolean(n.visible)),
                    "characters" => n.text.as_ref().map(|t| V::String(t.characters.clone())),
                    "mainComponent" => n.instance.as_ref().map(|i| V::String(i.component_id.to_string())),
                    _ => None,
                };
                let slot_settings = (kind == vangogh_schema::ComponentPropertyType::Slot).then(Default::default);
                defs.entry(key.to_string()).or_insert(vangogh_schema::ComponentPropertyDefinition {
                    kind,
                    default_value,
                    variant_options: vec![],
                    preferred_values: vec![],
                    slot_settings,
                });
            }
        } else {
            c.id = ctx.ids.next_id();
            c.instance_source = Some(path[1..].to_vec());
        }
        c.parent = Some(parent);
        ids.insert(d, c.id);
        ops.push(Op::create(c));
    }
    if !defs.is_empty()
        && let Op::Create { node } = &mut ops[0]
    {
        std::sync::Arc::make_mut(node).component = Some(Box::new(vangogh_schema::ComponentData {
            component_property_definitions: defs,
            ..Default::default()
        }));
    }
    Ok(CommandOutput::ops(ops).select(vec![main_id]).beside(main_id, a.id, INSTANCE_GAP))
}
