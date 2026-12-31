//! How markup and outlines name the design system (P5 5.11): components by label (`Button`, a
//! lone main or a set; `Icon[Glyph=plus]`, one variant), component properties as attributes
//! (`Leading icon` → `LeadingIcon`), variables and styles by name. The outline (`vangogh-ai`) writes
//! these names and markup reads them back, so both use this module.

use crate::CommandError;
use vangogh_doc::Doc;
use vangogh_schema::{ComponentPropertyDefinition, ComponentPropertyType, Node, NodeId, NodeKind, StyleType};

/// A component property as the model sees it.
#[derive(Debug, Clone, PartialEq)]
pub struct Prop {
    /// The property's key (`Label#2:7`, or a variant property's bare name).
    pub key: String,
    /// Its name (`Leading icon`).
    pub name: String,
    /// The attribute the outline and markup write it as (`LeadingIcon`): see [`props`].
    pub attr: String,
    pub def: ComponentPropertyDefinition,
}

/// `Leading icon` → `LeadingIcon`, `Hold to confirm` → `HoldToConfirm`, `size` → `size`: the
/// property's name as a markup attribute (letters, digits, `_` and `-`; every other run of
/// characters dropped and the next letter capitalized). Empty when nothing is left.
pub fn attr_name(name: &str) -> String {
    let mut out = String::new();
    let mut up = false;
    for c in name.chars() {
        if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
            out.push(if up { c.to_ascii_uppercase() } else { c });
            up = false;
        } else {
            up = !out.is_empty();
        }
    }
    out
}

/// The properties `owner` (a main component, or a component set) declares, in the order the
/// model reads them: variant properties in the set's order, then the others by key — each with
/// a distinct attribute name ([`attr_name`]; a clash, such as the boolean `Leading icon` beside
/// the instance swap `Leading icon ▸`, takes its kind as a suffix: `LeadingIconSwap`).
pub fn props(doc: &Doc, owner: NodeId) -> Vec<Prop> {
    let Some(data) = doc.get(owner).and_then(|n| n.component.as_deref()) else { return vec![] };
    let defs = &data.component_property_definitions;
    // A variant's name lists the set's variant properties in order.
    let order: Vec<String> = doc
        .children(owner)
        .iter()
        .find_map(|c| doc.get(*c).filter(|n| n.kind == NodeKind::Component))
        .map(|v| v.name.split(',').filter_map(|p| p.split_once('=')).map(|(k, _)| k.trim().to_string()).collect())
        .unwrap_or_default();
    let mut keys: Vec<&String> = order.iter().filter(|k| defs.contains_key(*k)).collect();
    keys.extend(defs.keys().filter(|k| defs[*k].kind == ComponentPropertyType::Variant && !order.contains(k)));
    keys.extend(defs.keys().filter(|k| defs[*k].kind != ComponentPropertyType::Variant));
    let mut out: Vec<Prop> = vec![];
    for key in keys {
        let def = defs[key].clone();
        let name = vangogh_schema::split_property_key(key).0.to_string();
        let base = match attr_name(&name) {
            a if a.is_empty() => "Prop".to_string(),
            a => a,
        };
        let mut attr = base.clone();
        if out.iter().any(|p| p.attr == attr) {
            attr = format!("{base}{}", kind_word(def.kind));
        }
        let mut n = 2;
        while out.iter().any(|p| p.attr == attr) {
            attr = format!("{base}{n}");
            n += 1;
        }
        out.push(Prop { key: key.clone(), name, attr, def });
    }
    out
}

fn kind_word(k: ComponentPropertyType) -> &'static str {
    match k {
        ComponentPropertyType::Boolean => "Shown",
        ComponentPropertyType::Text => "Text",
        ComponentPropertyType::InstanceSwap => "Swap",
        ComponentPropertyType::Variant => "Variant",
        ComponentPropertyType::Slot => "Slot",
    }
}

/// The node that declares a main's properties: its set when it is a variant, else itself.
pub fn owner(doc: &Doc, main: NodeId) -> NodeId {
    match doc.get(main).and_then(|m| m.parent).and_then(|p| doc.get(p)) {
        Some(p) if p.kind == NodeKind::ComponentSet => p.id,
        _ => main,
    }
}

/// How the model names a component: `Button` (a lone main or a set), `Icon[Glyph=plus]` (one
/// variant of a set).
pub fn component_label(doc: &Doc, id: NodeId) -> String {
    let Some(n) = doc.get(id) else { return id.to_string() };
    match n.parent.and_then(|p| doc.get(p)).filter(|p| p.kind == NodeKind::ComponentSet) {
        Some(set) if n.kind == NodeKind::Component => format!("{}[{}]", set.name, n.name),
        _ => n.name.clone(),
    }
}

/// The main component a label names (see [`component_label`]; an id works too): a lone main, a
/// set (its default variant) or one variant. Errors say what exists instead.
pub fn find_component(doc: &Doc, label: &str) -> Result<NodeId, CommandError> {
    let label = label.trim();
    if let Some(n) = label.parse::<NodeId>().ok().and_then(|id| doc.get(id)) {
        return match n.kind {
            NodeKind::Component | NodeKind::ComponentSet => crate::components::main_of(doc, n.id),
            k => Err(CommandError::invalid(format!("{} is a {k:?}, not a component", n.id))),
        };
    }
    let (name, variant) = match label.strip_suffix(']').and_then(|l| l.split_once('[')) {
        Some((set, values)) => (set.trim(), Some(values)),
        None => (label, None),
    };
    // Sets, and mains not in a set, by name.
    let named: Vec<&Node> = doc
        .document()
        .nodes
        .values()
        .map(|n| &**n)
        .filter(|n| n.name == name && n.instance_source.is_none())
        .filter(|n| {
            n.kind == NodeKind::ComponentSet
                || (n.kind == NodeKind::Component
                    && n.parent.and_then(|p| doc.get(p)).is_none_or(|p| p.kind != NodeKind::ComponentSet))
        })
        .collect();
    let owner = match named.as_slice() {
        [one] => one,
        [] => {
            let mut known: Vec<String> = doc
                .document()
                .nodes
                .values()
                .filter(|n| matches!(n.kind, NodeKind::Component | NodeKind::ComponentSet))
                .map(|n| owner(doc, n.id))
                .filter_map(|o| doc.get(o).map(|o| o.name.clone()))
                .collect();
            known.sort();
            known.dedup();
            let list = if known.is_empty() { "the file has none".to_string() } else { known.join(", ") };
            return Err(CommandError::invalid(format!("no component is named {name:?} (components: {list})")));
        }
        many => {
            let ids: Vec<String> = many.iter().map(|n| n.id.to_string()).collect();
            return Err(CommandError::invalid(format!(
                "{} components are named {name:?} ({}): name one by id, component=\"{}\"",
                many.len(),
                ids.join(", "),
                ids[0]
            )));
        }
    };
    let Some(values) = variant else { return crate::components::main_of(doc, owner.id) };
    if owner.kind != NodeKind::ComponentSet {
        return Err(CommandError::invalid(format!("{name:?} has no variants")));
    }
    let want = vangogh_schema::variant_values(values).ok_or_else(|| {
        CommandError::invalid(format!("{label:?}: variants are named like Button[Size=lg, Kind=primary]"))
    })?;
    doc.children(owner.id)
        .iter()
        .copied()
        .find(|v| doc.get(*v).and_then(|v| vangogh_schema::variant_values(&v.name)).as_ref() == Some(&want))
        .ok_or_else(|| CommandError::invalid(format!("{name:?} has no variant {values}")))
}

/// The variable a name (`color/action/primary`, or an id) names. A name several collections use
/// is ambiguous: `Collection/name` (or the id) picks one.
pub fn find_variable(doc: &Doc, name: &str) -> Result<NodeId, CommandError> {
    find_definition(doc, name, NodeKind::Variable, None, "variable")
}

/// The style of type `t` a name (or an id) names.
pub fn find_style(doc: &Doc, name: &str, t: StyleType) -> Result<NodeId, CommandError> {
    find_definition(doc, name, NodeKind::Style, Some(t), "style")
}

fn find_definition(
    doc: &Doc,
    name: &str,
    kind: NodeKind,
    style: Option<StyleType>,
    what: &str,
) -> Result<NodeId, CommandError> {
    let name = name.trim();
    let fits = |n: &Node| n.kind == kind && style.is_none_or(|t| n.style.as_ref().is_some_and(|s| s.style_type == t));
    if let Some(n) = name.parse::<NodeId>().ok().and_then(|id| doc.get(id)).filter(|n| fits(n)) {
        return Ok(n.id);
    }
    let all: Vec<&Node> = doc.document().nodes.values().map(|n| &**n).filter(|n| fits(n)).collect();
    let mut hits: Vec<&Node> = all.iter().copied().filter(|n| n.name == name).collect();
    if hits.len() > 1 || hits.is_empty() {
        // `Collection/name` (variables): the collection's name first.
        let qualified: Vec<&Node> = all
            .iter()
            .copied()
            .filter(|n| {
                let col = n.parent.and_then(|p| doc.get(p)).map(|p| p.name.as_str()).unwrap_or_default();
                name.strip_prefix(col).and_then(|r| r.strip_prefix('/')) == Some(n.name.as_str())
            })
            .collect();
        if !qualified.is_empty() {
            hits = qualified;
        }
    }
    match hits.as_slice() {
        [one] => Ok(one.id),
        [] => {
            let t = style.map(|t| format!("{t:?} ").to_lowercase()).unwrap_or_default();
            Err(CommandError::invalid(format!("no {t}{what} is named {name:?}")))
        }
        many => {
            let ids: Vec<String> = many.iter().map(|n| n.id.to_string()).collect();
            Err(CommandError::invalid(format!(
                "{} {what}s are named {name:?} ({}): write Collection/{name} or the id",
                many.len(),
                ids.join(", ")
            )))
        }
    }
}
