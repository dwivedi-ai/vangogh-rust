//! Swap library (Figma's Libraries ▸ This file ▸ Swap library; research § 11): what the file
//! uses from one library comes from another, matched by name — components (variants by their
//! set's name and their own), styles (by type and name), variables (by collection and name, of
//! the same type); variants by their set's name and their property values, in any order.
//! Instances swap with their overrides carried by layer name (as `instance.swap`) — placed ones,
//! and nested ones an override swapped — and what they carry re-links too. Every other reference
//! follows: styled and bound layers, aliases, mode choices (by mode name), instance-swap
//! property values, defaults and preferred values. What has no match ("None found") stays
//! linked to the old library. One undoable step.
//!
//! [`swap_plan`] is the preview: every item the file has from the old library and its match.

use crate::instances::{Carried, Carry, build_swapped, carry_overrides, rekey};
use crate::library::{From, LibraryItemKind, create_missing, enabled, imported, incoming, set_enabled, swap_keys};
use crate::{CommandCtx, CommandError, CommandOutput, CommandResult, Registry};
use schemars::JsonSchema;
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use vangogh_doc::{Doc, Op, Ref};
use vangogh_schema::{
    ComponentPropertyType, ComponentPropertyValue, EnabledLibrary, InstanceData, ModeId, Node, NodeId, NodeKind,
    StyleType, VariableType, override_key, split_property_key, variant_name, variant_values,
};

pub fn register(r: &mut Registry) {
    r.register(
        "library.swap",
        "Swap library",
        "Make what this file uses from library `from` come from library `to` instead (Figma's Swap library): \
         components (variants included), styles and variables are matched by name; instances swap keeping their \
         overrides on same-named layers, styled and bound layers re-link. What has no match stays linked to `from` \
         (listed in the warnings as \"None found\"). `stylesInInstances`: also swap styles that instances have \
         from their main components (Figma's Swap default styles in instances). One undoable step.",
        swap_library,
    );
}

/// An item the file has from the library being swapped, and what it becomes.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, JsonSchema, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LibrarySwapItem {
    /// Its key in the old library.
    pub key: String,
    pub kind: LibraryItemKind,
    /// "Button", "Button / Size=Lg" (a variant), "Brand/Primary" (a style), "Theme / bg" (a
    /// variable).
    pub name: String,
    /// The matching item's key in the new library; none = "None found" (it stays linked).
    #[ts(optional)]
    pub to: Option<String>,
}

/// What matches what: the old library's items here → their match's id in the new library's
/// definitions; the old collections here → the new ones with their modes by name.
struct Matches {
    items: Vec<LibrarySwapItem>,
    nodes: HashMap<NodeId, NodeId>,
    modes: HashMap<NodeId, (NodeId, HashMap<ModeId, ModeId>)>,
}

fn kind_of(n: &Node) -> Option<LibraryItemKind> {
    Some(match n.kind {
        NodeKind::ComponentSet => LibraryItemKind::ComponentSet,
        NodeKind::Component => LibraryItemKind::Component,
        NodeKind::Style => LibraryItemKind::Style,
        NodeKind::Variable => LibraryItemKind::Variable,
        _ => return None,
    })
}

/// Names that identify an item across libraries.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Name {
    Set(String),
    Lone(String),
    /// A set's name and a variant's ([`variant_key`]).
    Variant(String, String),
    Style(StyleType, String),
    Collection(String),
    Variable(String, String, VariableType),
}

/// `n`'s name among `nodes` (looked up by `get`), if it is an item.
fn name_of<'a>(n: &'a Node, get: &dyn Fn(NodeId) -> Option<&'a Node>) -> Option<Name> {
    let parent = n.parent.and_then(get);
    Some(match n.kind {
        NodeKind::ComponentSet => Name::Set(n.name.clone()),
        NodeKind::Component => match parent {
            Some(p) if p.kind == NodeKind::ComponentSet => Name::Variant(p.name.clone(), variant_key(&n.name)),
            _ => Name::Lone(n.name.clone()),
        },
        NodeKind::Style => Name::Style(n.style.as_ref()?.style_type, n.name.clone()),
        NodeKind::VariableCollection => Name::Collection(n.name.clone()),
        NodeKind::Variable => Name::Variable(parent?.name.clone(), n.name.clone(), n.variable.as_ref()?.resolved_type),
        _ => return None,
    })
}

/// A variant's name as its property values in one order ("State=On, Size=Lg" is "Size=Lg,
/// State=On"); a name that isn't property values, as it is.
fn variant_key(name: &str) -> String {
    variant_values(name)
        .map_or_else(|| name.trim().to_string(), |v| variant_name(v.iter().map(|(k, v)| (k.as_str(), v.as_str()))))
}

/// How the preview names item `n` (`name`).
fn label(name: &Name, n: &Node) -> String {
    match name {
        Name::Set(s) | Name::Lone(s) | Name::Style(_, s) | Name::Collection(s) => s.clone(),
        Name::Variant(set, _) => format!("{set} / {}", n.name),
        Name::Variable(c, v, _) => format!("{c} / {v}"),
    }
}

/// The items this file has from library `from` and their matches in `definitions` (the other
/// library's published definitions).
fn matches(doc: &Doc, from: &str, definitions: &[Node]) -> Matches {
    let by_id: HashMap<NodeId, &Node> = definitions.iter().map(|n| (n.id, n)).collect();
    let theirs: HashMap<Name, &Node> = definitions
        .iter()
        .filter(|n| n.instance_source.is_none())
        .filter_map(|n| Some((name_of(n, &|id| by_id.get(&id).copied())?, n)))
        .collect();
    let mut out = Matches { items: vec![], nodes: HashMap::new(), modes: HashMap::new() };
    let mut ours: Vec<&Node> = doc
        .document()
        .nodes
        .values()
        .map(|n| &**n)
        .filter(|n| n.library.as_deref().is_some_and(|l| l.file_key == from) && n.instance_source.is_none())
        .collect();
    ours.sort_by_key(|n| (n.kind as u8, n.name.clone(), n.id));
    for n in ours {
        let Some(name) = name_of(n, &|id| doc.get(id)) else { continue };
        let found = theirs.get(&name).copied();
        if let Some(t) = found {
            out.nodes.insert(n.id, t.id);
        }
        if let (Name::Collection(_), Some(t)) = (&name, found) {
            let (Some(a), Some(b)) = (n.variable_collection.as_ref(), t.variable_collection.as_ref()) else { continue };
            let modes =
                a.modes.iter().filter_map(|m| Some((m.mode_id, b.modes.iter().find(|x| x.name == m.name)?.mode_id)));
            out.modes.insert(n.id, (t.id, modes.collect()));
        }
        // Listed: sets, lone mains, variants without a match in a set that has one, styles,
        // variables (a collection is its variables).
        let listed = match &name {
            Name::Collection(_) => false,
            Name::Variant(set, _) => found.is_none() && theirs.contains_key(&Name::Set(set.clone())),
            _ => true,
        };
        if let (true, Some(kind)) = (listed, kind_of(n)) {
            out.items.push(LibrarySwapItem {
                key: n.library.as_deref().map(|l| l.key.clone()).unwrap_or_default(),
                kind,
                name: label(&name, n),
                to: found.map(|t| t.library.as_deref().map_or_else(|| t.id.to_string(), |l| l.key.clone())),
            });
        }
    }
    out
}

/// The preview of `library.swap`: every item this file has from library `from` (sets, lone
/// mains, variants a matched set lacks, styles, variables) and its match in `definitions` (the
/// new library's published definitions), if any.
pub fn swap_plan(doc: &Doc, from: &str, definitions: &[Node]) -> Vec<LibrarySwapItem> {
    matches(doc, from, definitions).items
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SwapLibrary {
    /// The library the file uses now (its file id).
    from: String,
    /// The library to use instead: its file id, published version and definitions (as the server
    /// gives them for library.import).
    to: From,
    /// Its name, as the libraries list shows it (enabled in the file if it isn't).
    name: String,
    /// Also swap the styles instances have from their main components (as overrides).
    #[serde(default)]
    styles_in_instances: bool,
}

/// Whether `id` belongs to a definition copied from a library (its layers are that library's).
fn in_library_item(doc: &Doc, id: NodeId) -> bool {
    std::iter::once(id).chain(doc.ancestors(id)).any(|a| doc.get(a).is_some_and(|n| n.library.is_some()))
}

fn swap_library(ctx: &mut CommandCtx, a: SwapLibrary) -> CommandResult {
    if a.from == a.to.file {
        return Err(CommandError::invalid("swap a library for another one"));
    }
    let m = matches(ctx.doc, &a.from, &a.to.definitions);
    let none_found: Vec<String> =
        m.items.iter().filter(|i| i.to.is_none()).map(|i| format!("None found: {}", i.name)).collect();
    if m.nodes.is_empty() {
        let why = if m.items.is_empty() { "this file uses nothing from that library" } else { "nothing matches" };
        return Err(CommandError::new("no_match", format!("{why} ({})", none_found.join("; "))));
    }
    // What the matches need from the new library comes in; ids here.
    let inc = incoming(&a.to.definitions, &a.to.file, a.to.version.as_deref().unwrap_or("0"))?;
    let here = |id: NodeId| inc.map.get(&id).copied().unwrap_or(id);
    let to: HashMap<NodeId, NodeId> = m.nodes.iter().map(|(a, b)| (*a, here(*b))).collect();
    let needed = inc.needed(&to.values().copied().collect());
    let mut ops = vec![];
    create_missing(ctx, &inc, &|id| needed.contains(&id), &mut ops)?;
    let mut libraries = enabled(ctx);
    if !libraries.iter().any(|l| l.file_key == a.to.file) {
        libraries.push(EnabledLibrary { file_key: a.to.file.clone(), name: a.name.clone() });
        ops.push(set_enabled(ctx, libraries));
    }
    // The document as it will be: the new mains are read from it, and each step below is
    // worked out on what the ones before leave.
    let mut doc = imported(ctx, &ops)?.unwrap_or_else(|| ctx.doc.clone());
    // The file may have had the new collection already, at a version without some of these modes.
    let modes: Modes = m
        .modes
        .iter()
        .map(|(c, (new, by))| {
            let new = here(*new);
            let col = doc.get(new).and_then(|n| n.variable_collection.as_ref());
            let by = by.iter().filter(|(_, mode)| col.is_some_and(|c| c.has_mode(**mode)));
            (*c, (new, by.map(|(a, b)| (*a, *b)).collect()))
        })
        .collect();
    let actor = ctx.actor.clone();
    let step = |doc: &mut Doc, built: Vec<Op>, ops: &mut Vec<Op>| -> Result<(), CommandError> {
        // New layers: what they carry over from the old ones refers to the matches too.
        let built: Vec<Op> = built
            .into_iter()
            .map(|mut op| {
                if let Op::Create { node } = &mut op {
                    *node = std::sync::Arc::new(relinked(doc, node, &to, &modes));
                }
                op
            })
            .collect();
        doc.apply(vangogh_doc::Transaction::new(built.clone(), actor.clone(), "swap library"))
            .map_err(|e| CommandError::invalid(e.message))?;
        ops.extend(built);
        Ok(())
    };

    // 1. Instances of the old mains in the file's own layers: placed by hand, or nested ones an
    // override swapped to one — not those inside another being swapped (they are rebuilt).
    let mut found: BTreeSet<NodeId> = BTreeSet::new();
    for old in to.keys().copied().filter(|id| doc.get(*id).is_some_and(|n| n.kind == NodeKind::Component)) {
        found.extend(doc.users_of(&Ref::Component(old)).filter(|u| {
            let placed = doc.get(*u).is_some_and(|n| n.instance_source.is_none());
            (placed || !doc.inherits(*u, "instance.componentId")) && !in_library_item(&doc, *u)
        }));
    }
    let swapped: Vec<NodeId> =
        found.iter().copied().filter(|x| !doc.ancestors(*x).any(|a| found.contains(&a))).collect();
    if !swapped.is_empty() {
        let mut first = vec![];
        let mut outers: BTreeMap<NodeId, InstanceData> = BTreeMap::new();
        let mut carried: Vec<(NodeId, Vec<NodeId>, Carried)> = vec![];
        for &x in &swapped {
            let n = doc.get(x).expect("a user");
            let mut data = n.instance.as_deref().cloned().expect("an instance");
            let (old, at) = (data.component_id, n.instance_source.clone().unwrap_or_default());
            let new = to[&old];
            let c = carry_overrides(&doc, x, new, Carry::Swap)?;
            data.component_id = new;
            data.component_properties = property_values(&doc, &data.component_properties, old, new, &to);
            if at.is_empty() {
                data.overrides = c.units().map(|(p, u)| (override_key(p), u.clone())).collect();
            } else {
                // Nested: its overrides are its outermost instance's (as instance.swap keeps them).
                data.overrides.clear();
                let outer = doc.outer_instance(x).expect("a copy is in an instance");
                let od = outers.entry(outer).or_insert_with(|| {
                    doc.get(outer).and_then(|o| o.instance.as_deref()).cloned().expect("an instance")
                });
                rekey(od, &at, &c);
                let units = od.overrides.entry(override_key(&at)).or_default();
                units.extend(["instance.componentId".to_string(), "instance.componentProperties".to_string()]);
                units.sort();
                units.dedup();
            }
            first.push(Op::set(x, "instance", data));
            carried.push((x, at, c));
        }
        first.extend(outers.into_iter().map(|(o, data)| Op::set(o, "instance", data)));
        let mut sub = ctx.on(&doc);
        let built = build_swapped(&mut sub, &swapped, first, &carried)?;
        step(&mut doc, built, &mut ops)?;
    }

    // 2. Other instances whose instance-swap values name a matched main (the nested instances
    // they show swap, carrying their overrides).
    let mut valued: Vec<NodeId> = doc
        .document()
        .nodes
        .values()
        .filter(|n| {
            let Some(i) = n.instance.as_deref() else { return false };
            let keys = swap_keys(n, &|id| doc.get(id));
            let names_old = i.component_properties.iter().any(|(k, v)| {
                keys(k)
                    && matches!(v, ComponentPropertyValue::String(s) if s.parse().is_ok_and(|id| to.contains_key(&id)))
            });
            names_old
                && (n.instance_source.is_none() || !doc.inherits(n.id, "instance.componentProperties"))
                && !in_library_item(&doc, n.id)
        })
        .map(|n| n.id)
        .collect();
    valued.sort_unstable();
    for x in valued {
        let Some(n) = doc.get(x) else { continue };
        let (Some(main), Some(was)) = (doc.main_component(x), n.instance.as_deref()) else { continue };
        let mut data = was.clone();
        data.component_properties = relinked(&doc, n, &to, &modes).instance.expect("an instance").component_properties;
        let mut sub = ctx.on(&doc);
        let built = crate::variants::property_swaps(&mut sub, x, main, data)?;
        step(&mut doc, built, &mut ops)?;
    }

    // 3. Every other reference of the file's own layers and definitions to a matched item.
    let mut users: Vec<&Node> = doc
        .document()
        .nodes
        .values()
        .map(|n| &**n)
        .filter(|n| vangogh_doc::definitions::uses(n).iter().any(|u| to.contains_key(u)))
        .filter(|n| !in_library_item(&doc, n.id))
        .collect();
    users.sort_by_key(|n| n.id);
    for n in users {
        let u = n.id;
        let r = relinked(&doc, n, &to, &modes);
        let own = |unit: &str| !doc.inherits(u, unit);
        if a.styles_in_instances || own("styles") {
            let links: Vec<(&str, NodeId)> =
                n.styles.iter().flat_map(|r| r.links()).filter_map(|(slot, s, _)| Some((slot, *to.get(&s)?))).collect();
            ops.extend(crate::styles::link_ops(n, &links)?);
        }
        if r.bound_variables != n.bound_variables && own("boundVariables") {
            ops.push(Op::set(u, "boundVariables", r.bound_variables.clone()));
        }
        if let (Some(v), Some(was)) = (&r.variable, &n.variable)
            && v.values_by_mode != was.values_by_mode
        {
            ops.push(Op::set(u, "variable.valuesByMode", v.values_by_mode.clone()));
        }
        if r.explicit_variable_modes != n.explicit_variable_modes && own("explicitVariableModes") {
            ops.push(Op::set(u, "explicitVariableModes", r.explicit_variable_modes.clone()));
        }
        // A main's instance-swap defaults and preferred values.
        if let (Some(c), Some(was)) = (&r.component, &n.component)
            && c.component_property_definitions != was.component_property_definitions
            && n.instance_source.is_none()
        {
            ops.push(Op::set(u, "component.componentPropertyDefinitions", c.component_property_definitions.clone()));
        }
    }
    let mut out = CommandOutput::ops(ops).label(format!("Swap library for {}", a.name));
    out.warnings = none_found;
    Ok(out)
}

/// Old collections here → the new ones (ids here) with their modes by name.
type Modes = HashMap<NodeId, (NodeId, HashMap<ModeId, ModeId>)>;

/// `n` with what it refers to of the old library's matched items referring to their matches:
/// styles, bound variables, aliases, components, instance-swap values, defaults and preferred
/// values, mode choices (a mode with no namesake here: Auto).
fn relinked(doc: &Doc, n: &Node, to: &HashMap<NodeId, NodeId>, modes: &Modes) -> Node {
    let mut c = n.clone();
    c.remap_ids(&|id| to.get(&id).copied().unwrap_or(id), &swap_keys(n, &|id| doc.get(id)));
    if let Some(chosen) = &n.explicit_variable_modes {
        let mapped: BTreeMap<NodeId, ModeId> = chosen
            .iter()
            .filter_map(|(c, mode)| match modes.get(c) {
                Some((new, by_name)) => Some((*new, *by_name.get(mode)?)),
                None => Some((*c, *mode)),
            })
            .collect();
        c.explicit_variable_modes = (!mapped.is_empty()).then_some(mapped);
    }
    c
}

/// Instance property values of old main `old` for new main `new`: by property name (and type),
/// instance-swap values pointing at the matches.
fn property_values(
    doc: &Doc,
    values: &BTreeMap<String, ComponentPropertyValue>,
    old: NodeId,
    new: NodeId,
    to: &HashMap<NodeId, NodeId>,
) -> BTreeMap<String, ComponentPropertyValue> {
    let defs = |main: NodeId| {
        let owner = crate::variants::owner(doc, main);
        doc.get(owner)
            .and_then(|n| n.component.as_ref())
            .map(|c| c.component_property_definitions.clone())
            .unwrap_or_default()
    };
    let (was, now) = (defs(old), defs(new));
    let mut out = BTreeMap::new();
    for (k, v) in values {
        let Some(kind) = was.get(k).map(|d| d.kind) else { continue };
        let name = split_property_key(k).0;
        let Some((key, _)) = now.iter().find(|(nk, d)| split_property_key(nk).0 == name && d.kind == kind) else {
            continue;
        };
        let value = match (kind, v) {
            (ComponentPropertyType::InstanceSwap, ComponentPropertyValue::String(c)) => {
                let id = c.parse::<NodeId>().ok().map(|id| to.get(&id).copied().unwrap_or(id));
                ComponentPropertyValue::String(id.map_or_else(|| c.clone(), |id| id.to_string()))
            }
            _ => v.clone(),
        };
        out.insert(key.clone(), value);
    }
    out
}
