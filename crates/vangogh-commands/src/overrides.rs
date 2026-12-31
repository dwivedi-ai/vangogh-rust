//! Edits inside instances (D28, docs/08 § Propagation rules; Figma: research § 4). Every command's
//! ops pass through [`record`] before they are applied, so no command has to know about
//! instances:
//!
//! - a property a command **changes** on a layer inside an instance, or on the instance itself,
//!   becomes an **override**: the outermost instance lists it under the layer's source path, and
//!   the value stays on the layer (the instance pass in `Doc::apply` then keeps it);
//! - editing a text, or the visibility, of a layer wired to one of its component's properties
//!   sets that property on the instance instead (Figma: the panel and the canvas edit the same
//!   value);
//! - what an instance can't change is refused: moving, reordering, adding or deleting its layers,
//!   their constraints and vector paths (Figma: "detach the instance or edit the main"). A layer
//!   resized inside an instance keeps its place, worked out from its constraints;
//! - instances a command builds or rebuilds wholesale — creates, deletes, or whose component or
//!   overrides it sets (swap, reset, detach) — are its own business.

use crate::CommandError;
use std::collections::{BTreeMap, HashMap, HashSet};
use vangogh_doc::{Doc, Inherit, Op, changed_units, inherit, overridable};
use vangogh_schema::{ComponentPropertyValue, InstanceData, Node, NodeId, NodeKind, override_key};

fn forbidden(m: impl Into<String>) -> CommandError {
    CommandError::new("forbidden", m)
}

/// Return the length of the prefix requiring direct write authorization.
/// Only generated override metadata may be excluded. A wired property can
/// modify other visible layers, so its owner always requires authorization.
pub(crate) fn record(
    doc: &Doc,
    ops: &mut Vec<Op>,
    units: &mut BTreeMap<NodeId, Vec<String>>,
) -> Result<usize, CommandError> {
    // Layers inside instances or instances themselves that the ops touch.
    let in_instance =
        |id: &NodeId| doc.get(*id).is_some_and(|n| n.instance_source.is_some() || n.kind == NodeKind::Instance);
    let creates_copies = ops.iter().any(|op| matches!(op, Op::Create { node } if node.instance_source.is_some()));
    if !creates_copies && (!doc.has_instances() || !ops.iter().any(|op| in_instance(&op.target()))) {
        return Ok(ops.len());
    }
    // Instances the command creates, deletes or rebuilds itself.
    let created: HashMap<NodeId, &Node> = ops
        .iter()
        .filter_map(|op| if let Op::Create { node } = op { Some((node.id, &**node)) } else { None })
        .collect();
    let deleted: HashSet<NodeId> =
        ops.iter().filter_map(|op| if let Op::Delete { id } = op { Some(*id) } else { None }).collect();
    let rebuilt: HashSet<NodeId> = ops
        .iter()
        .filter_map(|op| match op {
            Op::Set { id, path, .. }
                if path.split('.').next() == Some("instance")
                    && doc.get(*id).is_some_and(|n| n.instance_source.is_none()) =>
            {
                Some(*id)
            }
            _ => None,
        })
        .chain(deleted.iter().copied())
        .collect();
    let owned_by_command = |id: NodeId| {
        doc.outer_instance(id).is_some_and(|i| rebuilt.contains(&i))
            || std::iter::once(id).chain(doc.ancestors(id)).any(|a| deleted.contains(&a))
    };

    // Structure: layers of an instance come and go only with it.
    for op in ops.iter() {
        match op {
            Op::Create { node } if node.instance_source.is_some() => {
                // Its instance must be created here too (a paste, a duplicate) or rebuilt.
                let mut up = node.parent;
                let ok = loop {
                    match up {
                        Some(p) => match created.get(&p) {
                            Some(n) if n.kind == NodeKind::Instance && n.instance_source.is_none() => break true,
                            Some(n) => up = n.parent,
                            None => break owned_by_command(p),
                        },
                        None => break false,
                    }
                };
                if !ok {
                    return Err(forbidden(
                        "layers can't be added to an instance (edit its main component, or detach the instance)",
                    ));
                }
            }
            Op::Delete { id } if doc.get(*id).is_some_and(|n| n.instance_source.is_some()) => {
                let goes_with_parent = doc.ancestors(*id).any(|a| deleted.contains(&a));
                if !goes_with_parent && !doc.outer_instance(*id).is_some_and(|i| rebuilt.contains(&i)) {
                    return Err(forbidden(format!(
                        "{id} is a layer of an instance and can't be deleted (hide it, or detach the instance)"
                    )));
                }
            }
            Op::Move { id, .. } if doc.get(*id).is_some_and(|n| n.instance_source.is_some()) => {
                if !owned_by_command(*id) {
                    return Err(forbidden(format!(
                        "{id} is a layer of an instance: its place comes from the main component (move the \
                         instance, or edit the main)"
                    )));
                }
            }
            _ => {}
        }
    }

    // Property edits: overrides (or property values).
    let mut sets: BTreeMap<NodeId, Vec<usize>> = BTreeMap::new();
    for (i, op) in ops.iter().enumerate() {
        if let Op::Set { id, .. } = op
            && in_instance(id)
            && !created.contains_key(id)
            && !owned_by_command(*id)
        {
            sets.entry(*id).or_default().push(i);
        }
    }
    // Per outermost instance: its overrides as they will be. Per instance whose component
    // properties a wired edit sets: its instance data as it will be.
    let mut overrides: BTreeMap<NodeId, InstanceData> = BTreeMap::new();
    let mut props: BTreeMap<NodeId, InstanceData> = BTreeMap::new();
    let data_of = |id: NodeId| doc.get(id).and_then(|n| n.instance.as_deref()).cloned().expect("an instance");
    for (id, at) in &sets {
        let old = doc.get(*id).expect("checked above");
        let new = edited(old, at.iter().map(|i| &ops[*i]));
        let Some(outer) = doc.outer_instance(*id) else { continue };
        let root = outer == *id;
        let mut recorded: Vec<String> = if root { root_units(old, &new) } else { vec![] };
        for unit in changed_units(old, &new).into_iter().filter(|_| !root) {
            let key = unit.split('.').next().unwrap_or(&unit);
            match inherit(key, false) {
                // Resizing from an edge moves it too: the pass places it by its constraints.
                Inherit::Placed if old.size != new.size => {}
                Inherit::Placed => {
                    return Err(forbidden(format!(
                        "{id} is a layer of an instance: its position comes from the main component (move the \
                         instance, or edit the main)"
                    )));
                }
                Inherit::Own => {}
                _ if !overridable(&unit, false) => {
                    return Err(forbidden(format!(
                        "{unit} of {id} comes from the main component and can't be changed in an instance"
                    )));
                }
                _ => match wired(doc, old, &new, &unit) {
                    Some((owner, key, value)) => {
                        props.entry(owner).or_insert_with(|| data_of(owner)).component_properties.insert(key, value);
                    }
                    None => recorded.push(unit),
                },
            }
        }
        if !recorded.is_empty() {
            let path = old.instance_source.clone().unwrap_or_default();
            let list = overrides
                .entry(outer)
                .or_insert_with(|| data_of(outer))
                .overrides
                .entry(override_key(&path))
                .or_default();
            list.extend(recorded.iter().cloned());
            units.insert(*id, recorded);
            list.sort();
            list.dedup();
        }
    }
    // Property values: on the instance placed by hand, its own; on a nested one, an override of
    // its outermost instance (the value on the nested layer).
    let direct = ops.len();
    let wired_properties = !props.is_empty();
    if wired_properties {
        // Changes to wired properties require explicit authorization and
        // must remain visible inputs even when combined with styling.
        units.clear();
    }
    for (owner, data) in props {
        let outer = doc.outer_instance(owner).expect("in an instance");
        if outer == owner {
            overrides.entry(owner).or_insert_with(|| data_of(owner)).component_properties = data.component_properties;
            continue;
        }
        let path = doc.get(owner).and_then(|n| n.instance_source.clone()).unwrap_or_default();
        let list =
            overrides.entry(outer).or_insert_with(|| data_of(outer)).overrides.entry(override_key(&path)).or_default();
        list.push("instance.componentProperties".into());
        list.sort();
        list.dedup();
        ops.push(Op::set(owner, "instance", data));
    }
    for (outer, data) in overrides {
        ops.push(Op::set(outer, "instance", data));
    }
    Ok(if wired_properties { ops.len() } else { direct })
}

/// The overrides an instance placed on the canvas makes when it changes from `old` to `new`.
pub(crate) fn root_units(old: &Node, new: &Node) -> Vec<String> {
    let mut out = vec![];
    for unit in changed_units(old, new) {
        if unit == "layout" {
            // Of its place in its parent, only its resizing comes from its main.
            let (a, b) = (old.layout.unwrap_or_default(), new.layout.unwrap_or_default());
            out.extend((a.sizing_h != b.sizing_h).then(|| "layout.sizingH".to_string()));
            out.extend((a.sizing_v != b.sizing_v).then(|| "layout.sizingV".to_string()));
        } else if overridable(&unit, true) {
            out.push(unit);
        }
    }
    // An instance's override list is sorted (`InstanceData::validate`): "layout.sizingH" sorts
    // after units like "layoutGrids" that `layout` came before.
    out.sort();
    out.dedup();
    out
}

/// `old` with the `sets` applied (as `Doc::apply` will; a set that can't apply is left out —
/// applying the command rejects it).
pub(crate) fn edited<'a>(old: &Node, sets: impl Iterator<Item = &'a Op>) -> Node {
    let mut json = serde_json::to_value(old).expect("nodes serialize");
    for op in sets {
        if let Op::Set { path, value, .. } = op {
            let _ = vangogh_doc::path::set(&mut json, path, serde_json::Value::clone(value));
        }
    }
    serde_json::from_value(json).unwrap_or_else(|_| old.clone())
}

/// When `unit` of a layer is wired to a component property (a text's characters, a layer's
/// visibility): the instance whose property it is (the nearest around the layer), the property
/// and its new value.
fn wired(doc: &Doc, old: &Node, new: &Node, unit: &str) -> Option<(NodeId, String, ComponentPropertyValue)> {
    let refs = old.component_property_references.as_deref()?;
    let (key, value) = match unit {
        "text.characters" => {
            (refs.characters.as_ref()?, ComponentPropertyValue::String(new.text.as_ref()?.characters.clone()))
        }
        "visible" => (refs.visible.as_ref()?, ComponentPropertyValue::Boolean(new.visible)),
        _ => return None,
    };
    let owner = doc.ancestors(old.id).find(|a| doc.get(*a).is_some_and(|n| n.kind == NodeKind::Instance))?;
    Some((owner, key.clone(), value))
}
