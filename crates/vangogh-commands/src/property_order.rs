//! The order of a component's properties (Figma parity: `docs/research/figma-design-system-parity.md`
//! § 3: drag the hover handles; variant properties always stay above the others and reorder only
//! among themselves, which rewrites the variants' layer names).

use crate::helpers::*;
use crate::variants::owner;
use crate::{CommandCtx, CommandError, CommandOutput, CommandResult, Registry};
use schemars::JsonSchema;
use serde::Deserialize;
use vangogh_doc::Op;
use vangogh_schema::{ComponentPropertyType, NodeId, NodeKind, split_property_key, variant_name, variant_values};

pub fn register(r: &mut Registry) {
    r.register(
        "component.reorderProperties",
        "Reorder component properties",
        "Put a main component's or set's properties in the order given (`keys`: every property key once). \
         Variant properties stay above the others; reordering them rewrites the variants' names.",
        reorder,
    );
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Reorder {
    /// The main component or set (a variant means its set).
    id: NodeId,
    /// Every property key (`Label#1:2`, a variant property's name), once, in the new order.
    keys: Vec<String>,
}

fn reorder(ctx: &mut CommandCtx, a: Reorder) -> CommandResult {
    let doc = ctx.doc;
    let target = owner(doc, a.id);
    let n = node(doc, target)?;
    let data = n
        .component
        .as_deref()
        .ok_or_else(|| CommandError::invalid(format!("{} is a {:?}, not a main component or set", a.id, n.kind)))?;
    let defs = &data.component_property_definitions;
    let mut listed = a.keys.clone();
    listed.sort();
    listed.dedup();
    if listed.len() != a.keys.len() || !listed.iter().eq(defs.keys()) {
        return Err(CommandError::invalid(format!(
            "`keys` must list each of the {} properties' keys once",
            defs.len()
        )));
    }
    let is_variant = |k: &String| defs[k].kind == ComponentPropertyType::Variant;
    let variants = a.keys.iter().take_while(|k| is_variant(k)).count();
    if a.keys[variants..].iter().any(is_variant) {
        return Err(CommandError::invalid("variant properties stay above the other properties"));
    }
    let mut ops = vec![];
    // Variant properties: the order of every variant's `Prop=Value` pairs.
    let order = &a.keys[..variants];
    if n.kind == NodeKind::ComponentSet {
        for v in doc.children(target) {
            let Some(name) = doc.get(*v).filter(|c| c.kind == NodeKind::Component).map(|c| c.name.as_str()) else {
                continue;
            };
            // A corrupted name (not `Prop=Value, …`) stays as it is; the panel warns about it.
            let Some(values) = variant_values(name) else { continue };
            let mut pairs: Vec<(String, String)> = values.into_iter().collect();
            pairs.sort_by_key(|(k, _)| order.iter().position(|o| o == k).unwrap_or(usize::MAX));
            let renamed = variant_name(pairs.iter().map(|(k, v)| (k.as_str(), v.as_str())));
            if renamed != name {
                ops.push(Op::set(*v, "name", renamed));
            }
        }
    }
    // The others: their ids in order.
    let ids: Vec<String> =
        a.keys[variants..].iter().filter_map(|k| split_property_key(k).1.map(str::to_string)).collect();
    let current: Vec<String> = {
        let mut rest: Vec<&String> = a.keys[variants..].iter().collect();
        rest.sort_by_key(|k| {
            let id = split_property_key(k).1.unwrap_or_default();
            (data.property_order.iter().position(|o| o == id).unwrap_or(usize::MAX), creation(id))
        });
        rest.iter().filter_map(|k| split_property_key(k).1.map(str::to_string)).collect()
    };
    if ids != current || data.property_order.iter().any(|o| !ids.contains(o)) {
        let mut d = data.clone();
        d.property_order = ids;
        ops.push(Op::set(target, "component", d));
    }
    Ok(CommandOutput::ops(ops))
}

/// A property id's creation order (`session:counter`).
fn creation(id: &str) -> (u64, u64) {
    let (a, b) = id.split_once(':').unwrap_or((id, "0"));
    (a.parse().unwrap_or(0), b.parse().unwrap_or(0))
}
