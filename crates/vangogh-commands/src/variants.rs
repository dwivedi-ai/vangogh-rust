//! Variants and component properties (package 5.6; docs/08 § Component properties; Figma
//! parity: `docs/research/figma-design-system-parity.md` §§ 3, 5, 13). A component set holds
//! variant components named `Size=lg, State=hover`; it declares the properties (Figma's
//! `componentPropertyDefinitions`: variant ones by bare name, the others `Name#id`); layers of a
//! main are wired to properties (`componentPropertyReferences`); an instance sets values
//! (`componentProperties`), and switching a variant swaps its component, carrying overrides
//! Figma's way ([`crate::instances::swap_ops`]). A property's default is what the main's layer
//! shows (its text, its visibility, its nested instance's component): editing one edits the other.

use crate::edit::copy_subtree;
use crate::helpers::*;
use crate::instances::{Carry, swap_ops};
use crate::{CommandCtx, CommandError, CommandOutput, CommandResult, Registry};
use schemars::JsonSchema;
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use vangogh_doc::layout::EPS;
use vangogh_doc::{Doc, Op};
use vangogh_geometry::{Affine, Rect, Size, Vec2};
use vangogh_render::paint_bounds;
use vangogh_schema::{
    Color, ComponentData, ComponentPropertyDefinition, ComponentPropertyReferences, ComponentPropertyType,
    ComponentPropertyValue, DocumentationLink, FractionalIndex, Node, NodeId, NodeKind, Paint, PreferredValue,
    SlotSettings, StrokeStyle, split_property_key, variant_name,
};

mod instance;
mod properties;

pub(crate) use crate::ds_names::owner;
pub(crate) use instance::{choose, property_swaps};

pub fn register(r: &mut Registry) {
    r.register(
        "componentSet.combineAsVariants",
        "Combine as variants",
        "Make main components (sharing a parent) the variants of one component set, where they are (Figma's \
         Combine as variants). Property names come from their names: `Size=Sm, State=Hover` keeps Size and \
         State; `Button/Primary/Large` gives a set \"Button\" with Variant=Primary, Property 2=Large; other names \
         give Property 1. The set gets Figma's dashed purple border.",
        combine,
    );
    r.register(
        "variant.add",
        "Add variant",
        "Add a variant: a copy of `id` (a variant; a lone main becomes a set with Property 1=Default first) or of a \
         set's last variant, below the others, with the next value of its first variant property (Variant2, …).",
        add_variant,
    );
    instance::register(r);
    properties::register(r);
}

fn defs(doc: &Doc, id: NodeId) -> BTreeMap<String, ComponentPropertyDefinition> {
    doc.get(id).and_then(|n| n.component.as_ref()).map(|c| c.component_property_definitions.clone()).unwrap_or_default()
}

fn component_data(doc: &Doc, id: NodeId) -> Result<ComponentData, CommandError> {
    let n = node(doc, id)?;
    match (n.kind, &n.component) {
        (NodeKind::Component | NodeKind::ComponentSet, Some(c)) => Ok((**c).clone()),
        _ => Err(CommandError::invalid(format!("{id} is a {:?}, not a main component or set", n.kind))),
    }
}

/// `Prop=Value, Prop2=Value2` in order; `None` if the name isn't that.
fn ordered_pairs(name: &str) -> Option<Vec<(String, String)>> {
    let mut out: Vec<(String, String)> = vec![];
    for pair in name.split(',') {
        let (k, v) = pair.split_once('=')?;
        let (k, v) = (k.trim(), v.trim());
        if k.is_empty() || v.is_empty() || v.contains('=') || out.iter().any(|(x, _)| x == k) {
            return None;
        }
        out.push((k.to_string(), v.to_string()));
    }
    Some(out)
}

/// A value usable in a variant name.
fn clean_value(s: &str) -> String {
    let v: String = s.trim().chars().map(|c| if c == '=' || c == ',' { '-' } else { c }).collect();
    if v.is_empty() { "Default".into() } else { v }
}

/// The variant components of set `set`, in layer order.
fn variants(doc: &Doc, set: NodeId) -> Vec<NodeId> {
    doc.children(set).iter().copied().filter(|c| doc.get(*c).is_some_and(|n| n.kind == NodeKind::Component)).collect()
}

/// A variant's values, in its set's property order.
fn values_of(doc: &Doc, variant: NodeId) -> Vec<(String, String)> {
    doc.get(variant).and_then(|n| ordered_pairs(&n.name)).unwrap_or_default()
}

/// Figma's look for a set: a dashed purple border, no fill.
fn set_look(n: &mut Node) {
    n.fills = vec![];
    n.strokes = vec![Paint::solid(Color::from_hex("#9747FF").expect("a colour"))];
    n.stroke_weight = 1.0;
    n.stroke_style = Some(StrokeStyle { dashes: vec![10.0, 5.0], ..Default::default() });
    n.corner_radius = 5.0;
}

/// Space around the variants inside a new set (Figma's default isn't documented: research U13).
const SET_PADDING: f64 = 20.0;

/// The ops that put the components `ids` (sharing a parent, none in a set) into a new set named
/// `name` with properties `props` (per component, its values in order), around them.
fn make_set(
    ctx: &mut CommandCtx,
    ids: &[NodeId],
    name: String,
    props: &[Vec<(String, String)>],
    ops: &mut Vec<Op>,
) -> Result<NodeId, CommandError> {
    let doc = ctx.doc;
    let parent = node(doc, ids[0])?.parent.ok_or_else(|| CommandError::invalid("components need a parent"))?;
    let bounds = Rect::union_all(ids.iter().map(|id| paint_bounds(doc, doc.get(*id).unwrap()))).unwrap();
    let top = ids.iter().max_by_key(|id| (doc.get(**id).unwrap().index.clone(), **id)).unwrap();
    let mut set =
        Node::new(ctx.ids.next_id(), NodeKind::ComponentSet, Some(parent), doc.get(*top).unwrap().index.clone(), name);
    let origin = Vec2::new(bounds.x - SET_PADDING, bounds.y - SET_PADDING);
    set.transform = Affine::translate(origin.x, origin.y);
    set.size = Size::new(bounds.w + 2.0 * SET_PADDING, bounds.h + 2.0 * SET_PADDING);
    set_look(&mut set);
    // The set declares the properties: the variant ones, then the components' own (first wins).
    let mut data = ComponentData::default();
    let keys: Vec<String> = props.first().map(|p| p.iter().map(|(k, _)| k.clone()).collect()).unwrap_or_default();
    // The top-left variant gives the defaults (Figma).
    let first = (0..ids.len())
        .min_by(|a, b| {
            let (ta, tb) = (doc.get(ids[*a]).unwrap().transform, doc.get(ids[*b]).unwrap().transform);
            (ta.f, ta.e).partial_cmp(&(tb.f, tb.e)).unwrap_or(std::cmp::Ordering::Equal)
        })
        .unwrap_or(0);
    for (i, key) in keys.iter().enumerate() {
        let mut options: Vec<String> = vec![];
        for p in props {
            if let Some((_, v)) = p.get(i)
                && !options.contains(v)
            {
                options.push(v.clone());
            }
        }
        let default = props[first].get(i).map(|(_, v)| v.clone()).unwrap_or_default();
        data.component_property_definitions.insert(
            key.clone(),
            ComponentPropertyDefinition {
                kind: ComponentPropertyType::Variant,
                default_value: Some(ComponentPropertyValue::String(default)),
                variant_options: options,
                preferred_values: vec![],
                slot_settings: None,
            },
        );
    }
    for id in ids {
        for (k, d) in defs(doc, *id) {
            data.component_property_definitions.entry(k).or_insert(d);
        }
    }
    set.component = Some(Box::new(data));
    let sid = set.id;
    ops.push(Op::create(set));
    let indexes = FractionalIndex::n_between(None, None, ids.len());
    for ((id, index), values) in ids.iter().zip(indexes).zip(props) {
        let n = doc.get(*id).unwrap();
        ops.push(Op::Move { id: *id, parent: sid, index });
        ops.push(Op::set(*id, "transform", Affine::translate(-origin.x, -origin.y).mul(&n.transform)));
        ops.push(Op::set(*id, "name", variant_name(values.iter().map(|(k, v)| (k.as_str(), v.as_str())))));
        if n.component.as_ref().is_some_and(|c| !c.component_property_definitions.is_empty()) {
            let mut own = (**n.component.as_ref().unwrap()).clone();
            own.component_property_definitions.clear();
            ops.push(Op::set(*id, "component", own));
        }
    }
    Ok(sid)
}

// --- Combine as variants -----------------------------------------------------------------------

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Combine {
    /// Main components sharing a parent, not in a set.
    ids: Vec<NodeId>,
    /// The set's name (default: from the names, else "Component N").
    name: Option<String>,
}

fn combine(ctx: &mut CommandCtx, a: Combine) -> CommandResult {
    let ids = top_level(ctx.doc, &a.ids)?;
    for id in &ids {
        let n = node(ctx.doc, *id)?;
        if n.kind != NodeKind::Component {
            return Err(CommandError::invalid(format!("{id} is a {:?}, not a main component", n.kind)));
        }
        if n.parent.and_then(|p| ctx.doc.get(p)).is_some_and(|p| p.kind == NodeKind::ComponentSet) {
            return Err(CommandError::invalid(format!("{id} is a variant already")));
        }
        // Figma combines siblings only: the set goes where they are.
        if n.parent != ctx.doc.get(ids[0]).and_then(|f| f.parent) {
            return Err(CommandError::invalid("components combined as variants must share a parent"));
        }
    }
    let names: Vec<String> = ids.iter().map(|id| ctx.doc.get(*id).unwrap().name.clone()).collect();
    let pairs: Vec<Option<Vec<(String, String)>>> = names.iter().map(|n| ordered_pairs(n)).collect();
    let same_keys = |ps: &[Option<Vec<(String, String)>>]| {
        let first: Option<Vec<&String>> = ps[0].as_ref().map(|p| p.iter().map(|(k, _)| k).collect());
        first.is_some() && ps.iter().all(|p| p.as_ref().map(|p| p.iter().map(|(k, _)| k).collect()) == first)
    };
    let slashes = names.iter().map(|n| n.matches('/').count()).collect::<Vec<_>>();
    let parent = ctx.doc.get(ids[0]).unwrap().parent.unwrap();
    let (name, props): (String, Vec<Vec<(String, String)>>) = if same_keys(&pairs) {
        (a.name.unwrap_or_else(|| unique_name(ctx.doc, parent, "Component")), pairs.into_iter().flatten().collect())
    } else if slashes[0] > 0 && slashes.iter().all(|s| *s == slashes[0]) {
        // `Button/Primary/Large`: the set is "Button"; Variant, Property 2, … (Figma).
        let parts: Vec<Vec<&str>> = names.iter().map(|n| n.split('/').map(str::trim).collect()).collect();
        let set_name = if parts.iter().all(|p| p[0] == parts[0][0]) { parts[0][0].to_string() } else { String::new() };
        let props = parts
            .iter()
            .map(|p| {
                p[1..]
                    .iter()
                    .enumerate()
                    .map(|(i, v)| {
                        (if i == 0 { "Variant".into() } else { format!("Property {}", i + 1) }, clean_value(v))
                    })
                    .collect()
            })
            .collect();
        let fallback = || unique_name(ctx.doc, parent, "Component");
        (a.name.unwrap_or_else(|| if set_name.is_empty() { fallback() } else { set_name }), props)
    } else {
        let props = names.iter().map(|n| vec![("Property 1".to_string(), clean_value(n))]).collect();
        (a.name.unwrap_or_else(|| unique_name(ctx.doc, parent, "Component")), props)
    };
    let mut ops = vec![];
    let set = make_set(ctx, &ids, name, &props, &mut ops)?;
    Ok(CommandOutput::ops(ops).select(vec![set]))
}

// --- Add variant -------------------------------------------------------------------------------

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct AddVariant {
    /// A variant to copy, a set (its last variant is copied) or a lone main component.
    id: NodeId,
}

/// The translation from the source box and the required height of the set.
fn next_variant(doc: &Doc, set: NodeId, base: NodeId) -> (Vec2, f64) {
    let source = paint_bounds(doc, doc.get(base).unwrap());
    let Some(container) = doc.get(set) else {
        // make_set moved the original into the padded corner of a new set.
        let top = SET_PADDING + source.h + SET_PADDING;
        return (Vec2::new(SET_PADDING - source.x, top - source.y), top + source.h + SET_PADDING);
    };
    let mut bottom = source.bottom();
    let mut padding = source.y;
    let mut gap = f64::INFINITY;
    for &id in doc.children(set) {
        if id == base {
            continue;
        }
        let b = paint_bounds(doc, doc.get(id).unwrap());
        bottom = bottom.max(b.bottom());
        padding = padding.min(b.y);
        if (b.x - source.x).abs() < EPS {
            let between = (source.y - b.bottom()).max(b.y - source.bottom());
            if between > EPS {
                gap = gap.min(between);
            }
        }
    }
    // Keep the set's own margins. Space left for more rows stays available.
    let margin = padding.min(container.size.h - bottom).max(0.0);
    if !gap.is_finite() {
        gap = if margin > 0.0 { margin } else { SET_PADDING };
    }
    let top = bottom + gap;
    (Vec2::new(0.0, top - source.y), top + source.h + margin)
}

fn add_variant(ctx: &mut CommandCtx, a: AddVariant) -> CommandResult {
    let n = node(ctx.doc, a.id)?;
    let mut ops = vec![];
    let (set, base, mut values) = match n.kind {
        NodeKind::ComponentSet => {
            let v = variants(ctx.doc, a.id);
            let last = *v
                .iter()
                .max_by(|x, y| {
                    let (tx, ty) = (ctx.doc.get(**x).unwrap().transform, ctx.doc.get(**y).unwrap().transform);
                    (tx.f, tx.e).partial_cmp(&(ty.f, ty.e)).unwrap_or(std::cmp::Ordering::Equal)
                })
                .ok_or_else(|| CommandError::invalid("the set has no variants"))?;
            (a.id, last, values_of(ctx.doc, last))
        }
        NodeKind::Component if owner(ctx.doc, a.id) != a.id => (owner(ctx.doc, a.id), a.id, values_of(ctx.doc, a.id)),
        NodeKind::Component => {
            // A lone main: a set with Property 1 = Default first (Figma).
            let values = vec![("Property 1".to_string(), "Default".to_string())];
            let name = n.name.clone();
            let set = make_set(ctx, &[a.id], name, std::slice::from_ref(&values), &mut ops)?;
            (set, a.id, values)
        }
        k => return Err(CommandError::invalid(format!("{} is a {k:?}, not a component or set", a.id))),
    };
    let set_defs = if ops.is_empty() { defs(ctx.doc, set) } else { BTreeMap::new() };
    let Some((key, _)) = values.first().cloned() else {
        return Err(CommandError::invalid(format!("{base} isn't named like a variant (Prop=Value)")));
    };
    // The next free value: Variant2, Variant3, …
    let taken: Vec<String> = match set_defs.get(&key) {
        Some(d) => d.variant_options.clone(),
        None => vec![values[0].1.clone()],
    };
    let value = (2..).map(|i| format!("Variant{i}")).find(|v| !taken.contains(v)).expect("a free value");
    values[0].1 = value.clone();
    // Place the copy below the lowest variant. Align the transformed boxes,
    // since the origin need not be the top-left corner of a rotated layer.
    let (offset, height) = next_variant(ctx.doc, set, base);
    let root = ops.len();
    let id = copy_subtree(ctx, base, set, ctx.doc.index_for_append(set), offset, &mut ops);
    if let Op::Create { node } = &mut ops[root] {
        let n = std::sync::Arc::make_mut(node);
        n.name = variant_name(values.iter().map(|(k, v)| (k.as_str(), v.as_str())));
        if let Some(c) = &mut n.component {
            c.component_property_definitions.clear();
        }
    }
    // The set's definitions list the value; the set grows to hold the copy.
    let mut data = if set_defs.is_empty() {
        let mut d = ComponentData::default();
        d.component_property_definitions.insert(
            key.clone(),
            ComponentPropertyDefinition {
                kind: ComponentPropertyType::Variant,
                default_value: Some(ComponentPropertyValue::String("Default".into())),
                variant_options: vec!["Default".into()],
                preferred_values: vec![],
                slot_settings: None,
            },
        );
        for (k, v) in defs(ctx.doc, base) {
            d.component_property_definitions.entry(k).or_insert(v);
        }
        d
    } else {
        component_data(ctx.doc, set)?
    };
    if let Some(def) = data.component_property_definitions.get_mut(&key) {
        def.variant_options.push(value);
    }
    if let Some(s) = ctx.doc.get(set) {
        ops.push(Op::set(set, "component", data));
        if height > s.size.h {
            ops.push(Op::set(set, "size", Size::new(s.size.w, height)));
        }
    } else if let Op::Create { node } = &mut ops[0] {
        let n = std::sync::Arc::make_mut(node);
        n.component = Some(Box::new(data));
        n.size.h = height;
    }
    Ok(CommandOutput::ops(ops).select(vec![id]))
}

/// Renaming a variant renames its values (Figma: a variant's name *is* its property values): a
/// command that renames variants of a set (`Size=Xl`) and leaves the set's definitions to it gets
/// the set's variant properties brought in line — values the variants now have are added (in
/// the order they appear), values none has any more are dropped, a property only the new names
/// have is declared, and a default that went is the first value.
pub(crate) fn reconcile_names(doc: &Doc, ops: &mut Vec<Op>) {
    let mut names: HashMap<NodeId, String> = HashMap::new();
    let mut sets: BTreeSet<NodeId> = BTreeSet::new();
    let mut managed: BTreeSet<NodeId> = BTreeSet::new();
    for op in ops.iter() {
        let Op::Set { id, path, value, .. } = op else { continue };
        match path.as_ref() {
            "name" => {
                let Some(n) = doc.get(*id).filter(|n| n.kind == NodeKind::Component) else { continue };
                let Some(set) = n.parent.filter(|p| doc.get(*p).is_some_and(|p| p.kind == NodeKind::ComponentSet))
                else {
                    continue;
                };
                if let Some(s) = value.as_str() {
                    names.insert(*id, s.to_string());
                    sets.insert(set);
                }
            }
            p if p == "component" || p.starts_with("component.") => {
                managed.insert(*id);
            }
            _ => {}
        }
    }
    for set in sets.difference(&managed) {
        let Ok(mut data) = component_data(doc, *set) else { continue };
        let variants: Vec<Vec<(String, String)>> = variants(doc, *set)
            .into_iter()
            .filter_map(|v| ordered_pairs(names.get(&v).map_or(doc.get(v)?.name.as_str(), String::as_str)))
            .collect();
        let before = data.clone();
        let mut keys: Vec<String> = vec![];
        for pairs in &variants {
            for (k, _) in pairs {
                if !keys.contains(k) {
                    keys.push(k.clone());
                }
            }
        }
        for key in &keys {
            let present: Vec<String> = variants
                .iter()
                .filter_map(|p| p.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone()))
                .fold(vec![], |mut acc, v| {
                    if !acc.contains(&v) {
                        acc.push(v);
                    }
                    acc
                });
            let def =
                data.component_property_definitions.entry(key.clone()).or_insert_with(|| ComponentPropertyDefinition {
                    kind: ComponentPropertyType::Variant,
                    default_value: None,
                    variant_options: vec![],
                    preferred_values: vec![],
                    slot_settings: None,
                });
            if def.kind != ComponentPropertyType::Variant {
                continue;
            }
            def.variant_options.retain(|v| present.contains(v));
            for v in present {
                if !def.variant_options.contains(&v) {
                    def.variant_options.push(v);
                }
            }
            let has_default = matches!(&def.default_value, Some(ComponentPropertyValue::String(s)) if def.variant_options.contains(s));
            if !has_default {
                def.default_value = def.variant_options.first().cloned().map(ComponentPropertyValue::String);
            }
        }
        // A property no variant has any more went with the renames (Figma renames it).
        if !keys.is_empty() {
            data.component_property_definitions
                .retain(|k, d| d.kind != ComponentPropertyType::Variant || keys.contains(k));
        }
        if data != before {
            ops.push(Op::set(*set, "component", data));
        }
    }
}
