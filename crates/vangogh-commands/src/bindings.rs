//! Raw edits of bound and styled properties (D29; Figma: "typing a raw value into a bound field
//! unbinds it", research § 8; styles detach the same way, § 6). Every command's ops pass through
//! [`reconcile`] before they are applied, so no command — panels, paste, markup, AI tools,
//! `node.setProperties` — has to know about bindings or style links:
//!
//! - a bound property the command **changes** loses its binding (the new value stays), and a
//!   styled one detaches its style link (the style's variables on the properties it didn't
//!   change stay bound on the layer);
//! - a property it leaves as it was keeps its binding — also when its paint (effect, grid) moves
//!   to another place in its list: inserting, removing or reordering paints carries the bindings
//!   (`fills.1.color` → `fills.0.color`) with the paint they belong to;
//! - layers it creates (paste, duplicate) keep the bindings, mode choices and style links that
//!   point at variables, collections and styles of this file and drop the others (pasting from
//!   another file).
//!
//! Commands that manage bindings or links themselves (`variable.bind`, `style.apply`, …) set
//! `boundVariables` / `styles`; those are left as they made them.

use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;
use vangogh_doc::path::{is_index, lookup, op_path, same_value};
use vangogh_doc::{Doc, Op};
use vangogh_schema::{Node, NodeId, NodeKind, StyleRefs, TypeStyle};

/// Rewrite `ops` (a command's) so that bindings and style links follow the rules above.
pub(crate) fn reconcile(doc: &Doc, ops: &mut Vec<Op>) {
    // Layers with bindings or links whose properties the command sets; those whose bindings or
    // links it sets itself.
    let mut sets: HashMap<NodeId, Vec<usize>> = HashMap::new();
    let mut own_bindings: HashSet<NodeId> = HashSet::new();
    let mut own_links: HashSet<NodeId> = HashSet::new();
    let mut created: HashSet<NodeId> = HashSet::new();
    let mut created_modes: HashSet<(NodeId, NodeId)> = HashSet::new();
    for (i, op) in ops.iter().enumerate() {
        match op {
            Op::Set { id, path, .. } if path.split('.').next() == Some("boundVariables") => {
                own_bindings.insert(*id);
            }
            Op::Set { id, path, .. } if path.split('.').next() == Some("styles") => {
                own_links.insert(*id);
            }
            Op::Set { id, .. } if doc.get(*id).is_some_and(|n| n.bound_variables.is_some() || n.styles.is_some()) => {
                sets.entry(*id).or_default().push(i);
            }
            Op::Create { node } if matches!(node.kind, NodeKind::Variable | NodeKind::Style) => {
                created.insert(node.id);
            }
            Op::Create { node } if node.kind == NodeKind::VariableCollection => {
                let modes = node.variable_collection.iter().flat_map(|c| c.modes.iter().map(|m| m.mode_id));
                created_modes.extend(modes.map(|m| (node.id, m)));
            }
            _ => {}
        }
    }
    let is_kind = |id: &NodeId, kind: NodeKind| created.contains(id) || doc.get(*id).is_some_and(|n| n.kind == kind);
    let has_mode = |(c, m): (&NodeId, &NodeId)| {
        created_modes.contains(&(*c, *m))
            || doc.get(*c).and_then(|n| n.variable_collection.as_ref()).is_some_and(|col| col.has_mode(*m))
    };
    // Created layers: drop bindings to variables, mode choices of collections and links to
    // styles this file doesn't have.
    for op in ops.iter_mut() {
        let Op::Create { node } = op else { continue };
        if node.bound_variables.as_ref().is_some_and(|b| !b.values().all(|v| is_kind(v, NodeKind::Variable))) {
            let n = Arc::make_mut(node);
            let kept: BTreeMap<String, NodeId> = n
                .bound_variables
                .take()
                .unwrap_or_default()
                .into_iter()
                .filter(|(_, v)| is_kind(v, NodeKind::Variable))
                .collect();
            n.bound_variables = (!kept.is_empty()).then_some(kept);
        }
        if node.explicit_variable_modes.as_ref().is_some_and(|m| !m.iter().all(has_mode)) {
            let n = Arc::make_mut(node);
            let kept: BTreeMap<NodeId, NodeId> = n
                .explicit_variable_modes
                .take()
                .unwrap_or_default()
                .into_iter()
                .filter(|(c, m)| has_mode((c, m)))
                .collect();
            n.explicit_variable_modes = (!kept.is_empty()).then_some(kept);
        }
        if node.styles.as_ref().is_some_and(|s| !s.links().all(|(_, id, _)| is_kind(&id, NodeKind::Style))) {
            let n = Arc::make_mut(node);
            let mut refs = n.styles.take().map(|b| *b).unwrap_or_default();
            for (slot, id, _) in refs.clone().links() {
                if !is_kind(&id, NodeKind::Style) {
                    set_link(&mut refs, slot, None);
                }
            }
            n.styles = (!refs.is_empty()).then(|| Box::new(refs));
        }
    }
    let mut extra = vec![];
    let mut ids: Vec<NodeId> = sets.keys().copied().collect();
    ids.sort_unstable();
    for id in ids {
        let (keep_bindings, keep_links) = (own_bindings.contains(&id), own_links.contains(&id));
        if keep_bindings && keep_links {
            continue;
        }
        let node = doc.get(id).expect("checked above");
        let old = serde_json::to_value(node).expect("nodes serialize");
        let mut new = old.clone();
        for &i in &sets[&id] {
            if let Op::Set { path, value, .. } = &ops[i] {
                // A set that can't apply fails the command when it is applied; ignore it here.
                let _ = vangogh_doc::path::set(&mut new, path, Value::clone(value));
            }
        }
        let before = node.bound_variables.clone().unwrap_or_default();
        let mut bindings = if keep_bindings { before.clone() } else { carry(&before, &old, &new) };
        let mut refs: StyleRefs = node.styles.as_deref().cloned().unwrap_or_default();
        if !keep_links {
            for (slot, ..) in SLOTS {
                let Some(style) = link(&refs, slot) else { continue };
                if slot_changed(slot, &old, &new) {
                    set_link(&mut refs, slot, None);
                    if !keep_bindings && let Some(style) = doc.get(style) {
                        bindings.extend(carry(&bindings_for_layer(style, slot), &old, &new));
                    }
                }
            }
            if Some(&refs) != node.styles.as_deref() && !(refs.is_empty() && node.styles.is_none()) {
                extra.push(Op::set(id, "styles", (!refs.is_empty()).then_some(refs)));
            }
        }
        if bindings != before {
            extra.push(Op::set(id, "boundVariables", (!bindings.is_empty()).then_some(bindings)));
        }
    }
    ops.extend(extra);
}

// --- Style links -------------------------------------------------------------------------------

/// The link slot, the layer property it styles, and the style's value field: (slot, property, field).
pub(crate) const SLOTS: [(&str, &str, &str); 5] = [
    ("fill", "fills", "paints"),
    ("stroke", "strokes", "paints"),
    ("text", "text", "text"),
    ("effect", "effects", "effects"),
    ("grid", "layoutGrids", "layoutGrids"),
];

pub(crate) fn slot_info(slot: &str) -> (&'static str, &'static str) {
    let (_, prop, field) = SLOTS.iter().find(|(s, ..)| *s == slot).expect("a known slot");
    (prop, field)
}

pub(crate) fn link(refs: &StyleRefs, slot: &str) -> Option<NodeId> {
    match slot {
        "fill" => refs.fill,
        "stroke" => refs.stroke,
        "text" => refs.text,
        "effect" => refs.effect,
        _ => refs.grid,
    }
}

pub(crate) fn set_link(refs: &mut StyleRefs, slot: &str, to: Option<NodeId>) {
    let at = match slot {
        "fill" => &mut refs.fill,
        "stroke" => &mut refs.stroke,
        "text" => &mut refs.text,
        "effect" => &mut refs.effect,
        _ => &mut refs.grid,
    };
    *at = to;
}

pub(crate) fn refs_value(refs: StyleRefs) -> Option<StyleRefs> {
    (!refs.is_empty()).then_some(refs)
}

/// Whether binding `path` (of a layer, or `style.…` of a style) is under `prefix` + ".".
pub(crate) fn under(path: &str, prefix: &str) -> bool {
    path.strip_prefix(prefix).is_some_and(|rest| rest.starts_with('.'))
}

/// The text properties a text style sets (bindings on others stay the layer's own).
pub(crate) const TYPE_FIELDS: [&str; 7] =
    ["fontFamily", "fontWeight", "fontSize", "lineHeight", "letterSpacing", "paragraphSpacing", "paragraphIndent"];

/// Whether a layer binding at `path` is part of what slot `slot` styles.
pub(crate) fn styled_by(slot: &str, path: &str) -> bool {
    let (prop, _) = slot_info(slot);
    if slot == "text" {
        return path.strip_prefix("text.").is_some_and(|f| TYPE_FIELDS.contains(&f));
    }
    under(path, prop)
}

/// A style's bindings as the layer's own, for `slot` (`style.paints.0.color` → `fills.0.color`).
pub(crate) fn bindings_for_layer(style: &Node, slot: &str) -> BTreeMap<String, NodeId> {
    let (prop, field) = slot_info(slot);
    let prefix = format!("style.{field}.");
    style
        .bound_variables
        .iter()
        .flatten()
        .filter_map(|(p, v)| p.strip_prefix(&prefix).map(|rest| (format!("{prop}.{rest}"), *v)))
        .collect()
}

/// Whether an edit from `old` to `new` (layer JSON) changed what link `slot` styles.
pub(crate) fn slot_changed(slot: &str, old: &serde_json::Value, new: &serde_json::Value) -> bool {
    let (prop, _) = slot_info(slot);
    let (a, b) = (old.get(prop), new.get(prop));
    if slot != "text" {
        return !match (a, b) {
            (Some(a), Some(b)) => vangogh_doc::path::same_value(a, b),
            (a, b) => a.is_none_or(|v| v.is_null()) && b.is_none_or(|v| v.is_null()),
        };
    }
    let style = |v: Option<&serde_json::Value>| {
        v.and_then(|v| serde_json::from_value::<vangogh_schema::TextData>(v.clone()).ok()).map(|t| TypeStyle::of(&t))
    };
    style(a) != style(b)
}

/// The bindings of a layer that was `old` and is now `new`: each moved with its list item, kept
/// if its value is unchanged, dropped if the edit changed it (or removed what it was on).
pub(crate) fn carry(bindings: &BTreeMap<String, NodeId>, old: &Value, new: &Value) -> BTreeMap<String, NodeId> {
    let mut out = BTreeMap::new();
    for (path, var) in bindings {
        let Some(moved) = follow(path, old, new) else { continue };
        let unchanged = match (lookup(old, path), lookup(new, &moved)) {
            (Some(a), Some(b)) => same_value(a, b),
            (None, None) => true,
            _ => false,
        };
        if unchanged {
            out.insert(moved, *var);
        }
    }
    out
}

/// Where binding `path` is in `new`: the same path, or — through a list whose items moved —
/// the path with the item's new index. `None` if its item is gone.
fn follow(path: &str, old: &Value, new: &Value) -> Option<String> {
    let list = op_path(path);
    if list.len() == path.len() {
        return Some(path.to_string());
    }
    let rest = &path[list.len() + 1..];
    let (index, tail) = rest.split_once('.').unwrap_or((rest, ""));
    if !is_index(index) {
        return Some(path.to_string());
    }
    let (Some(Value::Array(before)), Some(Value::Array(after))) = (lookup(old, list), lookup(new, list)) else {
        return Some(path.to_string());
    };
    let i: usize = index.parse().ok()?;
    let j = moved_index(before, after, i)?;
    Some(if tail.is_empty() { format!("{list}.{j}") } else { format!("{list}.{j}.{tail}") })
}

/// Where item `i` of `before` is in `after`: the matching equal item (equal items keep their
/// order), else — edited in place — the same index when the list kept its length and the item
/// there isn't one of the old ones. Equal items are interchangeable: which of two identical
/// paints keeps which binding doesn't show.
fn moved_index(before: &[Value], after: &[Value], i: usize) -> Option<usize> {
    let item = before.get(i)?;
    let rank = before[..i].iter().filter(|b| same_value(b, item)).count();
    if let Some(j) = after.iter().enumerate().filter(|(_, a)| same_value(a, item)).map(|(j, _)| j).nth(rank) {
        return Some(j);
    }
    let edited_in_place = before.len() == after.len() && !before.iter().any(|b| same_value(b, &after[i]));
    edited_in_place.then_some(i)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn paint(r: f64) -> Value {
        json!({"type": "solid", "color": {"r": r, "g": 0, "b": 0, "a": 1}, "opacity": 1})
    }

    fn b(pairs: &[(&str, u32)]) -> BTreeMap<String, NodeId> {
        pairs.iter().map(|(p, c)| (p.to_string(), NodeId::new(1, *c))).collect()
    }

    #[test]
    fn bindings_follow_their_paint() {
        let old = json!({"fills": [paint(0.1), paint(0.2)], "opacity": 0.5});
        let bound = b(&[("fills.1.color", 7), ("opacity", 8)]);
        // Paint inserted below: index moves up.
        let new = json!({"fills": [paint(0.9), paint(0.1), paint(0.2)], "opacity": 0.5});
        assert_eq!(carry(&bound, &old, &new), b(&[("fills.2.color", 7), ("opacity", 8)]));
        // The other paint removed.
        let new = json!({"fills": [paint(0.2)], "opacity": 0.5});
        assert_eq!(carry(&bound, &old, &new), b(&[("fills.0.color", 7), ("opacity", 8)]));
        // Reordered.
        let new = json!({"fills": [paint(0.2), paint(0.1)], "opacity": 0.5});
        assert_eq!(carry(&bound, &old, &new), b(&[("fills.0.color", 7), ("opacity", 8)]));
        // The bound paint removed, opacity typed over.
        let new = json!({"fills": [paint(0.1)], "opacity": 0.4});
        assert_eq!(carry(&bound, &old, &new), b(&[]));
        // Its opacity edited in place: the colour binding stays; its colour edited: it goes.
        let mut dim = paint(0.2);
        dim["opacity"] = json!(0.5);
        let new = json!({"fills": [paint(0.1), dim], "opacity": 0.5});
        assert_eq!(carry(&bound, &old, &new), bound);
        let new = json!({"fills": [paint(0.1), paint(0.3)], "opacity": 0.5});
        assert_eq!(carry(&bound, &old, &new), b(&[("opacity", 8)]));
        // The same value written again (4 vs 4.0) keeps it.
        let new = json!({"fills": [paint(0.1), paint(0.2)], "opacity": 0.50});
        assert_eq!(carry(&bound, &old, &new), bound);
    }
}
