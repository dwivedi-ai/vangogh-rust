//! What one does with an instance (package 5.5; docs/08 § Propagation rules; Figma parity:
//! `docs/research/figma-design-system-parity.md` §§ 2, 4): reset its changes, push them to the
//! main, detach it. Each is one undoable transaction; the store's instance pass then brings the
//! instance (and the main's other instances) up to date in the same transaction.

use crate::helpers::*;
use crate::{CommandCtx, CommandError, CommandOutput, CommandResult, Registry};
use schemars::JsonSchema;
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use vangogh_doc::{Doc, Op};
use vangogh_schema::{InstanceData, Node, NodeId, NodeKind, Sizing, override_key, parse_override_key};

pub fn register(r: &mut Registry) {
    r.register(
        "instance.resetOverrides",
        "Reset changes",
        "Reset an instance's changes to its main component (Figma's Reset all changes / Reset ▸ property). On an \
         instance: every override and property value (and changes left by layers its main no longer has); on a \
         layer inside one: that layer's changes (a nested instance: its and its layers'). `units` limits it to \
         those properties (as listed in the instance's `overrides`, e.g. \"fills\", \"text.characters\").",
        reset,
    );
    r.register(
        "instance.detach",
        "Detach instance",
        "Turn instances into plain frames that look the same (Figma's ⌥⌘B); nested instances stay instances. \
         Detaching an instance nested in another detaches the instances around it too (Figma).",
        detach,
    );
    r.register(
        "instance.swap",
        "Swap instance",
        "Make an instance (on the canvas or nested in one) an instance of another main component (Figma's swap). \
         Overrides go to the layers with the same name in the new main (`carry: \"textOnly\"`: only text, as a \
         drop from the assets panel does); slot content goes to the new main's slot of the same name.",
        swap,
    );
    r.register(
        "instance.pushToMain",
        "Push changes to main component",
        "Write an instance's overrides into its main component, which every instance then shows; the instance's \
         overrides are cleared (Figma's Push changes to main component). Not for an instance inside a component.",
        push_to_main,
    );
}

fn instance_data(doc: &Doc, id: NodeId) -> Result<InstanceData, CommandError> {
    node(doc, id)?.instance.as_deref().cloned().ok_or_else(|| CommandError::invalid(format!("{id} is not an instance")))
}

// --- Reset -------------------------------------------------------------------------------------

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Reset {
    /// Instances, or layers inside instances.
    ids: Vec<NodeId>,
    /// Only these overridden properties (default: all).
    units: Option<Vec<String>>,
}

fn reset(ctx: &mut CommandCtx, a: Reset) -> CommandResult {
    require_ids(&a.ids)?;
    let mut data: BTreeMap<NodeId, InstanceData> = BTreeMap::new();
    for &id in &a.ids {
        let n = node(ctx.doc, id)?;
        let outer = ctx
            .doc
            .outer_instance(id)
            .ok_or_else(|| CommandError::invalid(format!("{id} is neither an instance nor inside one")))?;
        let d = match data.get_mut(&outer) {
            Some(d) => d,
            None => data.entry(outer).or_insert(instance_data(ctx.doc, outer)?),
        };
        let keep = |unit: &str| a.units.as_ref().is_some_and(|u| !u.iter().any(|x| x == unit));
        if outer == id {
            // Everything (orphaned overrides too), and the property values.
            for units in d.overrides.values_mut() {
                units.retain(|u| keep(u));
            }
            d.overrides.retain(|_, u| !u.is_empty());
            if a.units.is_none() {
                d.component_properties.clear();
            }
            continue;
        }
        // A layer: its path, and the paths below it when it is a nested instance.
        let path = n.instance_source.clone().unwrap_or_default();
        let nested = n.kind == NodeKind::Instance;
        for (key, units) in d.overrides.iter_mut() {
            let Some(p) = parse_override_key(key) else { continue };
            if p == path || (nested && p.starts_with(&path)) {
                units.retain(|u| keep(u));
            }
        }
        d.overrides.retain(|_, u| !u.is_empty());
    }
    let ops: Vec<Op> = data
        .into_iter()
        .filter(|(id, d)| ctx.doc.get(*id).and_then(|n| n.instance.as_deref()) != Some(d))
        .map(|(id, d)| Op::set(id, "instance", d))
        .collect();
    Ok(CommandOutput::ops(ops))
}

// --- Push to main ------------------------------------------------------------------------------

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct One {
    /// An instance placed on the canvas.
    id: NodeId,
}

/// The op paths a unit is stored under (`text.characters` takes its ranges along).
fn unit_paths(unit: &str) -> Vec<&str> {
    if unit == "text.characters" {
        return vec!["text.characters", "text.runs", "text.paragraphs"];
    }
    vec![unit]
}

fn push_to_main(ctx: &mut CommandCtx, a: One) -> CommandResult {
    let inst = node(ctx.doc, a.id)?;
    let mut data = instance_data(ctx.doc, a.id)?;
    if inst.instance_source.is_some() || ctx.doc.enclosing_component(a.id).is_some() {
        return Err(CommandError::invalid(
            "changes can be pushed only from an instance placed on the canvas, not from one inside a component",
        ));
    }
    let main = ctx
        .doc
        .main_component(a.id)
        .ok_or_else(|| CommandError::invalid(format!("the main component of {} is missing", a.id)))?;
    if data.overrides.is_empty() {
        return Err(CommandError::new("no_op", "the instance has no overrides to push"));
    }
    // The instance's layers by path, and the main's (its own, and inside its nested instances).
    let by_path = |root: NodeId, relative_to: Option<NodeId>| -> HashMap<Vec<NodeId>, NodeId> {
        let mut out = HashMap::new();
        for d in ctx.doc.subtree(root).into_iter().skip(1) {
            let n = ctx.doc.get(d).unwrap();
            let path = match (&n.instance_source, relative_to) {
                (Some(p), None) => p.clone(),
                (None, Some(_)) => vec![d],
                (Some(p), Some(_)) => {
                    let owner = ctx.doc.ancestors(d).find(|x| {
                        ctx.doc.get(*x).is_some_and(|n| n.kind == NodeKind::Instance && n.instance_source.is_none())
                    });
                    owner.into_iter().chain(p.iter().copied()).collect()
                }
                (None, None) => continue,
            };
            out.entry(path).or_insert(d);
        }
        out
    };
    let copies = by_path(a.id, None);
    let sources = by_path(main, Some(main));
    // Fill only exists inside auto layout (Figma): a main outside it can't take the instance's
    // Fill, which stays the instance's override.
    let main_in_auto_layout = ctx
        .doc
        .get(main)
        .and_then(|m| m.parent)
        .and_then(|p| ctx.doc.get(p))
        .is_some_and(|p| p.auto_layout.is_some() && p.kind.is_frame_like());
    let fills = |unit: &str| {
        let l = inst.layout.unwrap_or_default();
        match unit {
            "layout.sizingH" => l.sizing_h == Sizing::Fill,
            "layout.sizingV" => l.sizing_v == Sizing::Fill,
            _ => false,
        }
    };
    let mut kept: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut ops = vec![];
    for (key, units) in &data.overrides {
        let units: Vec<String> = if key.is_empty() && !main_in_auto_layout {
            let (stay, go): (Vec<String>, Vec<String>) = units.iter().cloned().partition(|u| fills(u));
            if !stay.is_empty() {
                kept.insert(key.clone(), stay);
            }
            go
        } else {
            units.clone()
        };
        let Some(path) = parse_override_key(key) else { continue };
        let (Some(from), Some(to)) = (
            if path.is_empty() { Some(&a.id) } else { copies.get(&path) },
            if path.is_empty() { Some(&main) } else { sources.get(&path) },
        ) else {
            continue; // orphaned: the main no longer has the layer
        };
        // Typed, unit by unit: a JSON path would read an absent value (no property values) as null.
        let (from, to) = (ctx.doc.get(*from).unwrap(), ctx.doc.get(*to).unwrap());
        ops.extend(vangogh_doc::unit_ops(to, from, &units));
    }
    if kept == data.overrides {
        return Err(CommandError::new("no_match", "the main can't take the instance's overrides"));
    }
    data.overrides = kept;
    ops.push(Op::set(a.id, "instance", data));
    Ok(CommandOutput::ops(ops))
}

// --- Detach ------------------------------------------------------------------------------------

/// The overrides of an instance being detached: its full path, its overrides by key.
type Level = (Vec<NodeId>, BTreeMap<String, Vec<String>>);

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Ids {
    ids: Vec<NodeId>,
}

fn detach(ctx: &mut CommandCtx, a: Ids) -> CommandResult {
    require_ids(&a.ids)?;
    // Per instance placed on the canvas: the instances to detach in it (it, and the nested ones
    // asked for with the instances around them).
    let mut chains: BTreeMap<NodeId, BTreeSet<NodeId>> = BTreeMap::new();
    for &id in &a.ids {
        let n = node(ctx.doc, id)?;
        if n.kind != NodeKind::Instance {
            return Err(CommandError::invalid(format!("{id} is a {:?}, not an instance", n.kind)));
        }
        let outer = ctx.doc.outer_instance(id).expect("an instance");
        let chain = chains.entry(outer).or_default();
        chain.insert(outer);
        let mut at = Some(id);
        while let Some(x) = at.filter(|x| *x != outer) {
            chain.insert(x);
            at = ctx.doc.get(x).and_then(|n| n.parent);
        }
    }
    // Detaching an instance inside another's detached frame would be detached twice.
    let outers: Vec<NodeId> = chains.keys().copied().collect();
    let mut ops = vec![];
    let mut select = vec![];
    for outer in outers {
        if ctx.doc.ancestors(outer).any(|a| chains.contains_key(&a)) {
            continue;
        }
        let chain = &chains[&outer];
        let o = ctx.doc.get(outer).unwrap();
        let frame = ctx.ids.next_id();
        let mut f = o.clone();
        f.id = frame;
        f.kind = NodeKind::Frame;
        f.detached_from = o.instance.as_deref().map(|d| provenance(ctx.doc, d.component_id));
        f.instance = None;
        ops.push(Op::create(f));
        select.push(frame);
        let levels: Vec<Level> = vec![(Vec::new(), o.instance.as_deref().unwrap().overrides.clone())];
        detach_children(ctx, outer, frame, chain, None, &levels, &mut ops);
        ops.push(Op::Delete { id: outer });
    }
    Ok(CommandOutput::ops(ops).select(select))
}

/// Re-create the children of `from` under `to`: as plain layers, except nested instances not
/// in `chain` (with what is inside them, relative to them: `inside` = the path of the instance
/// they belong to). `levels`: the overrides of the instances being detached around them (full
/// path, overrides by key) — a nested instance that stays takes those that reach into it.
/// What a frame detached from an instance of `main` keeps of it.
fn provenance(doc: &Doc, main: NodeId) -> Box<vangogh_schema::DetachedFrom> {
    let key = doc.get(main).and_then(|m| m.library.as_ref()).map(|l| l.key.clone());
    Box::new(vangogh_schema::DetachedFrom { component_id: main, component_key: key })
}

fn detach_children(
    ctx: &mut CommandCtx,
    from: NodeId,
    to: NodeId,
    chain: &BTreeSet<NodeId>,
    inside: Option<&[NodeId]>,
    levels: &[Level],
    ops: &mut Vec<Op>,
) {
    for c in ctx.doc.children(from).to_vec() {
        let n = ctx.doc.get(c).unwrap().clone();
        let Some(path) = n.instance_source.clone() else {
            // Slot content is the instance's own: it moves along.
            ops.push(Op::Move { id: c, parent: to, index: n.index.clone() });
            continue;
        };
        let mut m: Node = n.clone();
        m.id = ctx.ids.next_id();
        m.parent = Some(to);
        match inside {
            // Inside an instance that stays: a copy relative to it.
            Some(prefix) => {
                m.instance_source = Some(path[prefix.len()..].to_vec());
                ops.push(Op::create(m.clone()));
                detach_children(ctx, c, m.id, chain, inside, levels, ops);
            }
            None if n.kind == NodeKind::Instance && !chain.contains(&c) => {
                // A nested instance that stays: placed by hand now, with the overrides of the
                // instances around it that reach into it.
                m.instance_source = None;
                let data = m.instance.as_mut().expect("an instance");
                for (at, overrides) in levels {
                    for (key, units) in overrides {
                        let Some(rel) = parse_override_key(key) else { continue };
                        let full: Vec<NodeId> = at.iter().chain(&rel).copied().collect();
                        let Some(below) = full.strip_prefix(path.as_slice()) else { continue };
                        // (Its own component and property values are its data now.)
                        let units: Vec<String> = units
                            .iter()
                            .filter(|u| !(below.is_empty() && u.starts_with("instance.")))
                            .cloned()
                            .collect();
                        if units.is_empty() {
                            continue;
                        }
                        let list = data.overrides.entry(override_key(below)).or_default();
                        list.extend(units);
                        list.sort();
                        list.dedup();
                    }
                }
                ops.push(Op::create(m.clone()));
                detach_children(ctx, c, m.id, chain, Some(&path), levels, ops);
            }
            None => {
                // A plain layer now (a nested instance asked for becomes a frame).
                m.instance_source = None;
                m.component_property_references = None;
                let mut levels = levels.to_vec();
                if let Some(data) = m.instance.take() {
                    m.kind = NodeKind::Frame;
                    m.detached_from = Some(provenance(ctx.doc, data.component_id));
                    levels.push((path.clone(), data.overrides));
                }
                ops.push(Op::create(m.clone()));
                detach_children(ctx, c, m.id, chain, None, &levels, ops);
            }
        }
    }
}

// --- Swap (variant switch, instance swap) ------------------------------------------------------

#[derive(Deserialize, JsonSchema, Default)]
#[serde(rename_all = "camelCase")]
enum CarryArg {
    #[default]
    Names,
    TextOnly,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Swap {
    /// The instance.
    id: NodeId,
    /// The main component to show (a component set: its default variant).
    component: NodeId,
    /// What carries over: overrides on same-named layers (default), or text only.
    #[serde(default)]
    carry: CarryArg,
    /// A library's component (`component` is its id there): the library and the definitions it
    /// uses, copied in first if the file doesn't have them (one step with the swap: ⌥-drop).
    from: Option<crate::library::From>,
}

fn swap(ctx: &mut CommandCtx, a: Swap) -> CommandResult {
    let mut ops = vec![];
    let (component, scratch) = crate::library::bring(ctx, a.from.as_ref(), a.component, &mut ops)?;
    // A main copied in by this command is read from the document as it will be.
    let mut sub = ctx.on(scratch.as_ref().unwrap_or(ctx.doc));
    let doc = sub.doc;
    let to = crate::components::main_of(doc, component)?;
    let data = instance_data(doc, a.id)?;
    if data.component_id == to {
        return Err(CommandError::new("no_op", format!("{} is an instance of {to} already", a.id)));
    }
    // A main can't hold an instance of itself (the store refuses it too).
    if doc.enclosing_component(a.id).is_some_and(|m| m == to || doc.is_ancestor(to, m)) {
        return Err(CommandError::invalid("a main component can't contain an instance of itself"));
    }
    let carry = match a.carry {
        CarryArg::Names => Carry::Swap,
        CarryArg::TextOnly => Carry::TextOnly,
    };
    ops.extend(swap_ops(&mut sub, a.id, to, data.component_properties, carry)?);
    Ok(CommandOutput::ops(ops).select(vec![a.id]))
}

/// How overrides carry over when an instance changes component (Figma, research § 4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Carry {
    /// Another variant of the set: overrides go to layers with matching names; a non-text one
    /// only if that property was the same in the old and the new variant.
    Variant,
    /// Another component: overrides go to layers with matching names.
    Swap,
    /// Dropped from the assets panel: text overrides only.
    TextOnly,
}

/// The name of each layer of main `main`'s own (by id), from the main down (`a/b/c`).
fn name_paths(doc: &Doc, main: NodeId) -> HashMap<NodeId, String> {
    let mut out = HashMap::new();
    let mut stack: Vec<(NodeId, String)> = doc.children(main).iter().map(|c| (*c, String::new())).collect();
    while let Some((id, above)) = stack.pop() {
        let Some(n) = doc.get(id) else { continue };
        if n.instance_source.is_some() {
            continue;
        }
        let path = if above.is_empty() { n.name.clone() } else { format!("{above}/{}", n.name) };
        // Not into nested instances: their layers are theirs.
        if n.kind != NodeKind::Instance {
            stack.extend(doc.children(id).iter().map(|c| (*c, path.clone())));
        }
        out.insert(id, path);
    }
    out
}

/// Where layer `id` of `from` (one of its own) goes in `to`: the layer with the same name path,
/// else the one layer with its name (Figma: the name matters more than the structure).
fn matching_layer(
    doc: &Doc,
    id: NodeId,
    from: &HashMap<NodeId, String>,
    to: &HashMap<NodeId, String>,
) -> Option<NodeId> {
    let path = from.get(&id)?;
    let same = |f: &dyn Fn(&String) -> bool| -> Option<NodeId> {
        let mut hits = to.iter().filter(|(_, p)| f(p)).map(|(id, _)| *id);
        let first = hits.next()?;
        hits.next().is_none().then_some(first)
    };
    let name = &doc.get(id)?.name;
    same(&|p| p == path).or_else(|| same(&|p| p.rsplit('/').next() == Some(name.as_str())))
}

/// The JSON of override unit `unit` on `n` (its op path).
fn unit_json(n: &Node, unit: &str) -> serde_json::Value {
    let json = serde_json::to_value(n).expect("nodes serialize");
    let mut out = serde_json::Map::new();
    for p in unit_paths(unit) {
        out.insert(p.to_string(), vangogh_doc::path::get(&json, p));
    }
    serde_json::Value::Object(out)
}

/// The ops that make instance `x` (placed on the canvas, or nested in one) an instance of
/// `to`, with property values `props`, carrying its overrides over per `carry`. The new layers
/// are built here (as the store's instance pass would) so the carried values can be on them;
/// slot content moves to the new main's slot of the same name.
pub(crate) fn swap_ops(
    ctx: &mut CommandCtx,
    x: NodeId,
    to: NodeId,
    props: BTreeMap<String, vangogh_schema::ComponentPropertyValue>,
    carry: Carry,
) -> Result<Vec<Op>, CommandError> {
    let doc = ctx.doc;
    let data = instance_data(doc, x)?;
    let outer = doc.outer_instance(x).ok_or_else(|| CommandError::invalid(format!("{x} is not an instance")))?;
    let at: Vec<NodeId> = node(doc, x)?.instance_source.clone().unwrap_or_default();
    let outer_data = instance_data(doc, outer)?;
    let carried = carry_overrides(doc, x, to, carry)?;
    // The new instance data, where it lives.
    let mut first = vec![];
    let mut new_data = data.clone();
    new_data.component_id = to;
    new_data.component_properties = props;
    if x == outer {
        new_data.overrides = carried.units().map(|(p, u)| (override_key(p), u.clone())).collect();
        first.push(Op::set(x, "instance", new_data));
    } else {
        new_data.overrides.clear();
        let mut od = outer_data;
        rekey(&mut od, &at, &carried);
        let swapped = od.overrides.entry(override_key(&at)).or_default();
        swapped.extend(["instance.componentId".to_string(), "instance.componentProperties".to_string()]);
        swapped.sort();
        swapped.dedup();
        first.push(Op::set(x, "instance", new_data));
        first.push(Op::set(outer, "instance", od));
    }
    build_swapped(ctx, &[x], first, &[(x, at, carried)])
}

/// The overrides of instance `x` carried to main `to` (Figma, research § 4): units by their new
/// path relative to `x`, and the values to put on the new layers (new path, unit, the layer that
/// holds it now).
pub(crate) struct Carried {
    units: BTreeMap<Vec<NodeId>, Vec<String>>,
    values: Vec<(Vec<NodeId>, String, NodeId)>,
}

impl Carried {
    /// The carried units by new path relative to the instance.
    pub(crate) fn units(&self) -> impl Iterator<Item = (&Vec<NodeId>, &Vec<String>)> {
        self.units.iter()
    }
}

/// What of instance `x`'s overrides (those of the instances around it that reach into it, and,
/// nested, its own from its main) goes to the layer with the same name in `to`, per `carry`.
pub(crate) fn carry_overrides(doc: &Doc, x: NodeId, to: NodeId, carry: Carry) -> Result<Carried, CommandError> {
    let data = instance_data(doc, x)?;
    let outer = doc.outer_instance(x).ok_or_else(|| CommandError::invalid(format!("{x} is not an instance")))?;
    let at: Vec<NodeId> = node(doc, x)?.instance_source.clone().unwrap_or_default();
    let old = data.component_id;
    // The overrides that concern `x`: keyed relative to it.
    let mut mine: BTreeMap<Vec<NodeId>, Vec<String>> = BTreeMap::new();
    for (key, units) in &instance_data(doc, outer)?.overrides {
        let Some(p) = parse_override_key(key) else { continue };
        if let Some(rel) = p.strip_prefix(at.as_slice())
            && (x == outer || !rel.is_empty())
        {
            mine.entry(rel.to_vec()).or_default().extend(units.iter().cloned());
        }
    }
    if x != outer {
        for (key, units) in &data.overrides {
            if let Some(rel) = parse_override_key(key) {
                mine.entry(rel).or_default().extend(units.iter().cloned());
            }
        }
    }
    // Carry them: the layer with the same name in the new main, per the rule.
    let (from_names, to_names) = (name_paths(doc, old), name_paths(doc, to));
    let copies: HashMap<Vec<NodeId>, NodeId> = std::iter::once(x)
        .chain(doc.subtree(x).into_iter().skip(1))
        .filter_map(|d| {
            let p = doc.get(d)?.instance_source.clone().unwrap_or_default();
            Some((p.strip_prefix(at.as_slice())?.to_vec(), d))
        })
        .collect();
    let mut out = Carried { units: BTreeMap::new(), values: vec![] };
    for (rel, units) in &mine {
        let new_rel: Vec<NodeId> = match rel.first() {
            None => vec![],
            Some(first) => {
                let Some(m) = matching_layer(doc, *first, &from_names, &to_names) else { continue };
                // Deeper: only through a nested instance of the same component.
                let same_nested = rel.len() == 1
                    || doc.get(*first).and_then(|a| a.instance.as_ref()).map(|i| i.component_id)
                        == doc.get(m).and_then(|b| b.instance.as_ref()).map(|i| i.component_id);
                if !same_nested {
                    continue;
                }
                std::iter::once(m).chain(rel[1..].iter().copied()).collect()
            }
        };
        let (Some(&copy), was, now) = (
            copies.get(rel),
            rel.last().map_or(Some(old), |l| Some(*l)).and_then(|id| doc.get(id)),
            new_rel.last().map_or(Some(to), |l| Some(*l)).and_then(|id| doc.get(id)),
        ) else {
            continue;
        };
        for unit in units {
            let text = unit.starts_with("text.");
            let keep = match carry {
                Carry::TextOnly => text,
                Carry::Swap => true,
                Carry::Variant => {
                    text || matches!((was, now), (Some(a), Some(b)) if unit_json(a, unit) == unit_json(b, unit))
                }
            };
            if keep {
                out.units.entry(new_rel.clone()).or_default().push(unit.clone());
                out.values.push((new_rel.clone(), unit.clone(), copy));
            }
        }
    }
    for u in out.units.values_mut() {
        u.sort();
        u.dedup();
    }
    Ok(out)
}

/// `data` (an outermost instance's) with the overrides below the nested instance at `at` (its
/// path) replaced by `carried` (relative to it).
pub(crate) fn rekey(data: &mut InstanceData, at: &[NodeId], carried: &Carried) {
    data.overrides.retain(|key, _| parse_override_key(key).is_none_or(|p| !(p.starts_with(at) && p.len() > at.len())));
    for (p, u) in &carried.units {
        let full: Vec<NodeId> = at.iter().chain(p).copied().collect();
        let list = data.overrides.entry(override_key(&full)).or_default();
        list.extend(u.iter().cloned());
        list.sort();
        list.dedup();
    }
}

/// The ops of `first` (instance data that swaps components inside `roots`: instances or layers
/// in them) and of the layers it brings, built here as the store's instance pass would so the
/// carried values (`carried`: per swapped instance, the root it is in, its path and what it
/// carries) are on them. Slot content goes to the new main's slot of the same name; without one,
/// beside the instance (Figma doesn't say, U10: content is never lost to a swap).
pub(crate) fn build_swapped(
    ctx: &mut CommandCtx,
    roots: &[NodeId],
    first: Vec<Op>,
    carried: &[(NodeId, Vec<NodeId>, Carried)],
) -> Result<Vec<Op>, CommandError> {
    let doc = ctx.doc;
    let mut scratch = doc.clone();
    let applied = scratch
        .apply(vangogh_doc::Transaction::new(first.clone(), ctx.actor.clone(), "swap"))
        .map_err(CommandError::from)?;
    // Only the roots' own layers (by the root they are in): the pass also brings other instances
    // up to date (those of a main a root sits in), which the real apply derives again — they
    // aren't this command's edits.
    let mut owner: HashMap<NodeId, NodeId> = HashMap::new();
    for &r in roots {
        owner.extend(doc.subtree(r).into_iter().map(|d| (d, r)));
    }
    let mut creates: Vec<(NodeId, Op)> = vec![];
    let mut moves = vec![];
    let mut deletes = vec![];
    for op in applied.tx.ops.into_iter().skip(first.len()) {
        match &op {
            Op::Create { node } if node.parent.is_some_and(|p| owner.contains_key(&p)) => {
                let r = owner[&node.parent.expect("checked")];
                owner.insert(node.id, r);
                creates.push((r, op));
            }
            Op::Move { id, .. } if owner.contains_key(id) => moves.push(op),
            Op::Delete { id } if owner.contains_key(id) => deletes.push(op),
            _ => {}
        }
    }
    // Carried values on the new layers (a swapped instance keeps its own: it stays).
    for (root, at, c) in carried {
        for (rel, unit, copy) in &c.values {
            if rel.is_empty() {
                continue;
            }
            let full: Vec<NodeId> = at.iter().chain(rel).copied().collect();
            let src = doc.get(*copy).expect("a copy");
            for (r, op) in creates.iter_mut() {
                if let Op::Create { node } = op
                    && r == root
                    && node.instance_source.as_deref() == Some(full.as_slice())
                {
                    vangogh_doc::copy_unit(std::sync::Arc::make_mut(node), src, unit);
                }
            }
        }
    }

    // Slot content goes to the new main's slot of the same name.
    let slot_name = |n: &Node| {
        n.component_property_references
            .as_ref()
            .and_then(|r| r.slot.as_deref())
            .map(|k| vangogh_schema::split_property_key(k).0.to_string())
    };
    let mut slot_moves = vec![];
    for (root, d) in roots.iter().flat_map(|r| doc.subtree(*r).into_iter().map(move |d| (*r, d))) {
        let Some(old_slot) = doc.get(d).filter(|s| s.instance_source.is_some()) else { continue };
        let Some(name) = slot_name(old_slot) else { continue };
        let content: Vec<NodeId> = doc
            .children(d)
            .iter()
            .copied()
            .filter(|c| doc.get(*c).is_some_and(|n| n.instance_source.is_none()))
            .collect();
        if content.is_empty() {
            continue;
        }
        let target = creates.iter().find_map(|(r, op)| match op {
            Op::Create { node } if *r == root && slot_name(node).as_deref() == Some(name.as_str()) => Some(node.id),
            _ => None,
        });
        let stays = scratch.get(d).is_some_and(|s| slot_name(s).as_deref() == Some(name.as_str()));
        match target {
            Some(target) => {
                for c in content {
                    let index = doc.get(c).expect("a child").index.clone();
                    slot_moves.push(Op::Move { id: c, parent: target, index });
                }
            }
            None if stays => {}
            None => slot_moves.extend(beside_instance(ctx, d, &content)),
        }
    }
    let creates = creates.into_iter().map(|(_, op)| op);
    Ok(first.into_iter().chain(creates).chain(slot_moves).chain(moves).chain(deletes).collect())
}

/// Ops that put `layers` (content of a slot that goes) next to the instance placed by hand that
/// holds `inside`, just above it, where they show now.
fn beside_instance(ctx: &CommandCtx, inside: NodeId, layers: &[NodeId]) -> Vec<Op> {
    let doc = ctx.doc;
    let Some(outer) = doc.outer_instance(inside) else { return vec![] };
    let Some(parent) = doc.get(outer).and_then(|o| o.parent) else { return vec![] };
    let into = doc.world_transform(parent).invert().unwrap_or(vangogh_geometry::Affine::IDENTITY);
    let above = doc.children(parent).iter().position(|c| *c == outer).and_then(|i| doc.children(parent).get(i + 1));
    let lo = doc.get(outer).map(|o| o.index.clone());
    let hi = above.and_then(|a| doc.get(*a)).map(|a| a.index.clone());
    let indexes = vangogh_schema::FractionalIndex::n_between(lo.as_ref(), hi.as_ref(), layers.len());
    let mut ops = vec![];
    for (id, index) in layers.iter().zip(indexes) {
        ops.push(Op::Move { id: *id, parent, index });
        ops.push(Op::set(*id, "transform", into.mul(&doc.world_transform(*id))));
    }
    ops
}

// --- Pasting an instance out of another ----------------------------------------------------------

/// Instances pasted on their own out of another instance (`loose`, created by `ops` with the
/// layers they held, relative to them) keep how they looked, Figma's way: where a layer differs
/// from what its own main gives — what the instances around it overrode — the difference becomes
/// the pasted instance's own override. Worked out on a copy of the document: apply `ops`, see
/// which overridable values the instance pass changed, record them, again until nothing does
/// (a swap recorded on a nested instance brings that main's layers, whose overrides follow;
/// sizes last, as content sizes them).
pub(crate) fn keep_looks(doc: &Doc, ops: &mut [Op], loose: &[NodeId]) -> Result<(), CommandError> {
    if loose.is_empty() {
        return Ok(());
    }
    // Where each loose instance is created, and the layers pasted in it by path.
    let at: HashMap<NodeId, usize> = ops
        .iter()
        .enumerate()
        .filter_map(|(i, op)| match op {
            Op::Create { node } => Some((node.id, i)),
            _ => None,
        })
        .collect();
    let created = |id: NodeId| -> &Node {
        match &ops[at[&id]] {
            Op::Create { node } => node,
            _ => unreachable!("indexed creates"),
        }
    };
    let mut kids: HashMap<NodeId, Vec<NodeId>> = HashMap::new();
    for op in ops.iter() {
        if let Op::Create { node } = op
            && let Some(p) = node.parent
        {
            kids.entry(p).or_default().push(node.id);
        }
    }
    // Per loose instance: its layers as pasted, by path relative to it.
    type Pasted = Vec<(Vec<NodeId>, Node)>;
    let mut wanted: Vec<(NodeId, Pasted)> = vec![];
    for &l in loose {
        let mut layers = vec![(vec![], created(l).clone())];
        let mut stack = vec![l];
        while let Some(p) = stack.pop() {
            for &c in kids.get(&p).into_iter().flatten() {
                let n = created(c);
                if let Some(path) = &n.instance_source {
                    layers.push((path.clone(), n.clone()));
                    stack.push(c);
                }
            }
        }
        wanted.push((l, layers));
    }
    for _ in 0..8 {
        let mut scratch = doc.clone();
        scratch
            .apply(vangogh_doc::Transaction::new(ops.to_vec(), vangogh_doc::Actor::System, "paste"))
            .map_err(|e| CommandError::invalid(format!("the layers can't be pasted: {}", e.message)))?;
        let mut more = false;
        for (l, layers) in &wanted {
            let have: HashMap<&[NodeId], &Node> = scratch
                .subtree(*l)
                .into_iter()
                .filter_map(|d| scratch.get(d))
                .filter_map(|n| match &n.instance_source {
                    Some(p) => Some((p.as_slice(), n)),
                    None => (n.id == *l).then_some((&[][..], n)),
                })
                .collect();
            let mut add: Vec<(String, String)> = vec![];
            for (path, want) in layers {
                let Some(now) = have.get(path.as_slice()) else { continue };
                let root = path.is_empty();
                for unit in vangogh_doc::changed_units(now, want) {
                    if vangogh_doc::overridable(&unit, root) && !resolved_alike(now, want, &unit) {
                        add.push((override_key(path), unit));
                    }
                }
            }
            // Sizes follow content (a text's characters, a swap): only once nothing else differs.
            if add.iter().any(|(_, u)| u != "size") {
                add.retain(|(_, u)| u != "size");
            }
            let Op::Create { node } = &mut ops[at[l]] else { unreachable!("indexed creates") };
            let data = std::sync::Arc::make_mut(node).instance.as_mut().expect("an instance");
            for (key, unit) in add {
                let list = data.overrides.entry(key).or_default();
                if !list.contains(&unit) {
                    list.push(unit);
                    list.sort();
                    more = true;
                }
            }
        }
        if !more {
            return Ok(());
        }
    }
    Ok(())
}

/// Whether `unit` differs between two versions of a layer only because their bound variables or
/// styles resolve in other modes (the same bindings): following its context isn't an override.
fn resolved_alike(a: &Node, b: &Node, unit: &str) -> bool {
    let bound = |n: &Node| -> Vec<(String, NodeId)> {
        n.bound_variables
            .iter()
            .flatten()
            .filter(|(k, _)| vangogh_schema::override_path(k) == unit)
            .map(|(k, v)| (k.clone(), *v))
            .collect()
    };
    let styled = |n: &Node| -> Option<NodeId> {
        let s = n.styles.as_deref()?;
        match unit {
            "fills" => s.fill,
            "strokes" => s.stroke,
            "effects" => s.effect,
            "layoutGrids" => s.grid,
            u if u.starts_with("text.") && u != "text.characters" => s.text,
            _ => None,
        }
    };
    let (ba, bb) = (bound(a), bound(b));
    (!ba.is_empty() && ba == bb) || styled(a).is_some_and(|s| styled(b) == Some(s))
}
