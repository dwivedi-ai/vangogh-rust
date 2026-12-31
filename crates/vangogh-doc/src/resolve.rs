//! Variables and styles (decision D29, docs/08 § Resolution): which mode of a collection applies
//! to a layer, what a variable's value is there, and the derive pass that stores bound and styled
//! values on the layers that use them, in the same transaction as the edit that changed them.
//!
//! - The **active mode** of a collection at a layer is the nearest explicit choice on the layer
//!   or an ancestor (frame, section, page; `explicitVariableModes`), else the collection's default.
//! - A value that is an **alias** resolves in the alias target's own collection's active mode at
//!   the same layer (a Theme variable aliasing a Brand one takes the layer's Brand mode).
//! - A layer **linked to a style** (`styles`) takes the style's value for that property, with the
//!   style's own variables resolved in the layer's modes (a text style whose size is bound follows
//!   the layer's Brand); then the layer's own bindings apply.
//! - A bound or styled property **holds** its value: renderers, layout, lint and codegen read
//!   plain values. The pass runs first in [`Doc::apply`]'s derivation (variables and styles →
//!   instances → layout) over what the transaction can have changed: bindings and links, the
//!   variables behind them (through aliases and styles), styles, collections' modes, mode choices
//!   and moves between mode contexts.

use crate::doc::{ChangeSummary, Doc};
use crate::ids::IdMap;
use crate::ops::Op;
use crate::path::{is_index, lookup, op_path, same_value};
use crate::refs::Ref;
use serde_json::Value;
use std::collections::BTreeMap;
use vangogh_schema::{ModeId, Node, NodeId, NodeKind, VariableValue};

/// Where a layer's modes come from: explicit choices of layers not in the document (yet) as they
/// are — an instance's copies being built: the layer's own, then its parents', innermost first —
/// then the document's, from `anchor` up.
pub(crate) struct ModeScope<'a> {
    pub chain: Vec<&'a BTreeMap<NodeId, ModeId>>,
    pub anchor: Option<NodeId>,
}

impl ModeScope<'_> {
    /// A layer in the document.
    pub fn at(id: NodeId) -> ModeScope<'static> {
        ModeScope { chain: vec![], anchor: Some(id) }
    }
}

impl Doc {
    /// The mode of `collection` that applies at `at`: the nearest explicit choice (`at` itself,
    /// then its ancestors), else the collection's default. `None` if `collection` isn't one.
    pub fn active_mode(&self, collection: NodeId, at: NodeId) -> Option<ModeId> {
        self.active_mode_in(collection, &ModeScope::at(at))
    }

    /// [`Doc::active_mode`] for a layer placed by `scope`.
    pub(crate) fn active_mode_in(&self, collection: NodeId, scope: &ModeScope) -> Option<ModeId> {
        let col = self.get(collection)?.variable_collection.as_ref()?;
        let explicit = scope.chain.iter().find_map(|m| m.get(&collection).copied()).or_else(|| {
            let anchor = scope.anchor?;
            std::iter::once(anchor)
                .chain(self.ancestors(anchor))
                .find_map(|a| self.get(a)?.explicit_variable_modes.as_ref()?.get(&collection).copied())
        });
        Some(explicit.filter(|m| col.has_mode(*m)).unwrap_or(col.default_mode_id))
    }

    /// The literal value of variable `var` for the layer `at` (aliases followed, each in its
    /// target's collection's mode at `at`). `None` if `var` isn't a variable or an alias is broken.
    pub fn resolve_variable(&self, var: NodeId, at: NodeId) -> Option<VariableValue> {
        self.resolve_variable_in(var, &ModeScope::at(at))
    }

    /// [`Doc::resolve_variable`] for a layer placed by `scope`.
    pub(crate) fn resolve_variable_in(&self, var: NodeId, scope: &ModeScope) -> Option<VariableValue> {
        let mut seen = vec![];
        let mut cur = var;
        loop {
            // Cycles are rejected when written; never loop on a document that has one anyway.
            if seen.contains(&cur) {
                return None;
            }
            seen.push(cur);
            let n = self.get(cur)?;
            let mode = self.active_mode_in(n.parent?, scope)?;
            match n.variable.as_ref()?.values_by_mode.get(&mode)? {
                VariableValue::Alias(a) => cur = a.id,
                literal => return Some(literal.clone()),
            }
        }
    }

    /// The explicit modes in force at `at` (nearest choice per collection), for comparing two
    /// places in the tree. Empty, without allocating, in a file without mode choices.
    pub(crate) fn mode_context(&self, at: Option<NodeId>) -> Vec<(NodeId, ModeId)> {
        let mut out: Vec<(NodeId, ModeId)> = vec![];
        let chain = at.into_iter().chain(at.into_iter().flat_map(|a| self.ancestors(a)));
        for n in chain.filter_map(|a| self.get(a)) {
            for (c, m) in n.explicit_variable_modes.iter().flatten() {
                if !out.iter().any(|(k, _)| k == c) {
                    out.push((*c, *m));
                }
            }
        }
        out.sort_unstable();
        out
    }

    /// The layers whose bound or styled values the changes in `c` (plus `moved_between_modes`:
    /// layers moved to a different mode context) can have changed, each once. Of the created,
    /// only `created` are looked at: those with links ([`crate::links::has_links`]).
    pub(crate) fn resolve_targets(
        &self,
        created: &[NodeId],
        c: &ChangeSummary,
        moved_between_modes: &[NodeId],
    ) -> Vec<NodeId> {
        let derives = |n: &Node| n.bound_variables.is_some() || n.styles.is_some();
        let mut out = vec![];
        let mut seen: IdMap<()> = IdMap::default();
        let mut push = |id: NodeId, out: &mut Vec<NodeId>| {
            if seen.insert(id, ()).is_none() {
                out.push(id);
            }
        };
        let mut vars: Vec<NodeId> = vec![];
        let mut styles: Vec<NodeId> = vec![];
        let mut subtrees: Vec<NodeId> = moved_between_modes.to_vec();
        for &id in created {
            if self.get(id).is_some_and(derives) {
                push(id, &mut out);
            }
        }
        for (&id, paths) in &c.updated {
            let Some(n) = self.get(id) else { continue };
            let touches = |field: &str| {
                paths.iter().any(|p| p.strip_prefix(field).is_some_and(|r| r.is_empty() || r.starts_with('.')))
            };
            match n.kind {
                NodeKind::Variable if touches("variable") => vars.push(id),
                NodeKind::VariableCollection if touches("variableCollection") => {
                    vars.extend_from_slice(self.children(id));
                }
                NodeKind::Style if touches("style") || touches("boundVariables") => styles.push(id),
                _ => {}
            }
            if touches("explicitVariableModes") {
                subtrees.push(id);
            } else if derives(n) {
                push(id, &mut out);
            }
        }
        for root in subtrees {
            for d in self.subtree(root) {
                if self.get(d).is_some_and(derives) {
                    push(d, &mut out);
                }
            }
        }
        // The users of the changed variables, through the variables that alias them and the
        // styles that use them.
        let mut done: IdMap<()> = IdMap::default();
        while let Some(v) = vars.pop() {
            if done.insert(v, ()).is_some() {
                continue;
            }
            for u in self.users_of(&Ref::Variable(v)) {
                match self.get(u).map(|n| n.kind) {
                    Some(NodeKind::Variable) => vars.push(u),
                    Some(NodeKind::Style) => {
                        push(u, &mut out);
                        styles.push(u);
                    }
                    Some(_) => push(u, &mut out),
                    None => {}
                }
            }
        }
        for s in styles {
            for u in self.users_of(&Ref::Style(s)) {
                push(u, &mut out);
            }
        }
        out
    }

    /// Append the ops that store `id`'s styled and bound values: a linked style's value (its
    /// variables resolved for this layer), then the layer's own bindings — each property set
    /// once, at the level an op can address (a whole paint list for `fills.0.color`).
    pub(crate) fn resolve_ops(&self, id: NodeId, out: &mut Vec<Op>) {
        let Some(n) = self.get(id) else { return };
        for (path, value) in self.resolved_values(n, &ModeScope::at(id)) {
            out.push(Op::set_json(id, path, value));
        }
    }

    /// Store `n`'s styled and bound values on it, for a layer placed by `scope` that isn't in
    /// the document (yet) as it is: an instance's copy being built ([`crate::instances`]).
    pub(crate) fn resolve_in_place(&self, n: &mut Node, scope: &ModeScope) {
        for (path, value) in self.resolved_values(n, scope) {
            let key = path.split('.').next().unwrap_or(&path).to_string();
            let Some(current) = crate::fields::get(n, &key) else { continue };
            let mut json = Value::Object(serde_json::Map::from_iter([(key.clone(), current)]));
            if crate::path::set(&mut json, &path, value).is_ok()
                && let Some(new) = json.as_object_mut().and_then(|o| o.remove(&key))
            {
                // A value the property can't hold leaves it as it was (the pass writes the same).
                let _ = crate::fields::set(n, &key, new);
            }
        }
    }

    /// Whether storing `n`'s styled and bound values (modes from `scope`) changes any.
    pub(crate) fn resolves_to_new_values(&self, n: &Node, scope: &ModeScope) -> bool {
        !self.resolved_values(n, scope).is_empty()
    }

    /// The (op path, value) pairs that store `n`'s styled and bound values, with its modes from
    /// `scope`: a linked style's value (its variables resolved for this layer), then the layer's
    /// own bindings — each property once, at the level an op can address (a whole paint list for
    /// `fills.0.color`). Empty when every value is current.
    fn resolved_values(&self, n: &Node, scope: &ModeScope) -> Vec<(String, Value)> {
        if n.bound_variables.is_none() && n.styles.is_none() {
            return vec![];
        }
        // The JSON of just the properties concerned ({"fills": […]}), not the node's.
        let mut props: Vec<(&str, Value)> = vec![];
        let mut roots: Vec<&str> = vec![];
        for (slot, style, _) in n.styles.iter().flat_map(|s| s.links()) {
            let key = styled_property(slot);
            let (Some(value), Some(current)) = (self.styled_value(n, slot, style, scope), crate::fields::get(n, key))
            else {
                continue;
            };
            if !same_value(&current, &value) {
                roots.push(key);
            }
            props.push((key, Value::Object(serde_json::Map::from_iter([(key.to_string(), value)]))));
        }
        for (path, var) in n.bound_variables.iter().flatten() {
            let Some(value) = self.resolve_variable_in(*var, scope) else { continue };
            let key = path.split('.').next().unwrap_or(path);
            let at = match props.iter().position(|(k, _)| *k == key) {
                Some(i) => i,
                None => {
                    let Some(json) = crate::fields::get(n, key) else { continue };
                    props.push((key, Value::Object(serde_json::Map::from_iter([(key.to_string(), json)]))));
                    props.len() - 1
                }
            };
            if write_bound(&mut props[at].1, path, &value) {
                let root = op_path(path);
                if !roots.iter().any(|r| *r == root || root.starts_with(&format!("{r}."))) {
                    roots.push(root);
                }
            }
        }
        roots
            .into_iter()
            .map(|root| {
                let key = root.split('.').next().unwrap_or(root);
                let json = &props.iter().find(|(k, _)| *k == key).expect("written above").1;
                (root.to_string(), lookup(json, root).cloned().unwrap_or(Value::Null))
            })
            .collect()
    }

    /// The value style `style` gives layer `n`'s property for link `slot` (JSON of the layer
    /// property), with the style's variables resolved in `n`'s modes.
    fn styled_value(&self, n: &Node, slot: &str, style: NodeId, scope: &ModeScope) -> Option<Value> {
        let s = self.get(style)?;
        let data = s.style.as_ref()?;
        let field = match slot {
            "fill" | "stroke" => "paints",
            "text" => "text",
            "effect" => "effects",
            _ => "layoutGrids",
        };
        let value = match field {
            "paints" => serde_json::to_value(data.paints.as_ref()?),
            "text" => serde_json::to_value(data.text.as_ref()?),
            "effects" => serde_json::to_value(data.effects.as_ref()?),
            _ => serde_json::to_value(data.layout_grids.as_ref()?),
        }
        .ok()?;
        let mut json = serde_json::json!({ "style": { field: value } });
        let prefix = format!("style.{field}.");
        for (path, var) in s.bound_variables.iter().flatten().filter(|(p, _)| p.starts_with(&prefix)) {
            if let Some(v) = self.resolve_variable_in(*var, scope) {
                write_bound(&mut json, path, &v);
            }
        }
        let value = json["style"][field].take();
        if slot != "text" {
            return Some(value);
        }
        // A text style sets the base style; the characters, alignment and ranges stay the layer's.
        let ts: vangogh_schema::TypeStyle = serde_json::from_value(value).ok()?;
        let mut text = n.text.clone()?;
        ts.apply_to(&mut text);
        serde_json::to_value(text).ok()
    }

    /// Every bound property holds its variable's resolved value and every styled one its style's
    /// — except sizes that auto layout or text sizing owns. For tests and debugging (a stale value is a derive-pass bug).
    pub fn check_resolved(&self) -> Result<(), String> {
        for n in self.document().nodes.values() {
            let mut ops = vec![];
            self.resolve_ops(n.id, &mut ops);
            for op in ops {
                let Op::Set { path, value, .. } = &op else { continue };
                if path == "size" && layout_owns_size(n) {
                    continue;
                }
                return Err(format!("{}: bound or styled {path} is stale (should be {value})", n.id));
            }
        }
        Ok(())
    }
}

/// The layer property a style link styles.
fn styled_property(slot: &str) -> &'static str {
    match slot {
        "fill" => "fills",
        "stroke" => "strokes",
        "text" => "text",
        "effect" => "effects",
        _ => "layoutGrids",
    }
}

/// Whether auto layout or text auto-sizing may set `n`'s size, overriding bound width/height.
fn layout_owns_size(n: &Node) -> bool {
    use vangogh_schema::{Sizing, TextResize};
    n.layout.as_ref().is_some_and(|l| l.sizing_h != Sizing::Fixed || l.sizing_v != Sizing::Fixed)
        || n.auto_layout.is_some()
        || n.text.as_ref().is_some_and(|t| t.resize != TextResize::Fixed)
        || matches!(n.kind, NodeKind::Group | NodeKind::BooleanOp)
}

/// Store `value` at binding `path` of the node JSON `root`; whether it changed anything. A path
/// whose container isn't there (a removed paint, no auto layout) is left alone: the binding
/// waits until it is (or is dropped by the next edit of it).
fn write_bound(root: &mut Value, path: &str, value: &VariableValue) -> bool {
    let (parent_path, leaf) = path.rsplit_once('.').unwrap_or(("", path));
    let parent = if parent_path.is_empty() { Some(&mut *root) } else { lookup_mut(root, parent_path) };
    let Some(Value::Object(parent)) = parent else { return false };
    let current = parent.get(leaf);
    let Some(new) = leaf_json(path, current, value) else { return false };
    if current.is_some_and(|c| same_value(c, &new)) {
        return false;
    }
    parent.insert(leaf.to_string(), new);
    true
}

fn lookup_mut<'a>(root: &'a mut Value, path: &str) -> Option<&'a mut Value> {
    let mut cur = root;
    for seg in path.split('.') {
        cur = match cur {
            Value::Array(items) if is_index(seg) => items.get_mut(seg.parse::<usize>().ok()?)?,
            Value::Object(o) => o.get_mut(seg)?,
            _ => return None,
        };
    }
    Some(cur)
}

/// A variable's literal as the JSON of the property at `path` (currently `current`): numbers
/// clamped to the property's range (Figma clamps too: an opacity variable of 150 is 100 %),
/// whole numbers for integer properties (font weight, grid count). Letter spacing takes px. A
/// line height takes px, except one set in percent: there the number is a multiple of the font
/// size (1.5 = 150 %), as a unitless CSS / DTCG line height is.
fn leaf_json(path: &str, current: Option<&Value>, value: &VariableValue) -> Option<Value> {
    Some(match value {
        VariableValue::Alias(_) => return None,
        VariableValue::Color(c) => serde_json::to_value(c).ok()?,
        VariableValue::Boolean(b) => Value::Bool(*b),
        VariableValue::String(s) => Value::String(s.clone()),
        VariableValue::Float(x) => {
            let leaf = path.rsplit('.').next().unwrap_or(path);
            let x = match leaf {
                "opacity" => x.clamp(0.0, 1.0),
                "fontWeight" => x.round().clamp(1.0, 1000.0),
                "fontSize" => x.max(1.0),
                "count" => x.round().max(1.0),
                "x" | "y" | "spread" | "gap" | "crossGap" | "letterSpacing" | "paragraphIndent" => *x,
                _ => x.max(0.0),
            };
            if leaf == "lineHeight" && current.and_then(|c| c.get("unit")).is_some_and(|u| u == "percent") {
                return Some(serde_json::json!({ "value": x * 100.0, "unit": "percent" }));
            }
            if matches!(leaf, "fontWeight" | "count") || current.is_some_and(|c| c.is_u64()) {
                Value::from(x.round() as u64)
            } else {
                serde_json::Number::from_f64(x).map(Value::Number)?
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn op_paths_stop_at_list_indexes() {
        assert_eq!(op_path("fills.0.color"), "fills");
        assert_eq!(op_path("autoLayout.padding.top"), "autoLayout.padding.top");
        assert_eq!(op_path("text.fontSize"), "text.fontSize");
        assert_eq!(op_path("style.effects.1.blur"), "style.effects");
    }

    #[test]
    fn writes_through_lists_and_converts_numbers() {
        let mut j = json!({"fills": [{"type": "solid", "color": {"r": 0, "g": 0, "b": 0, "a": 1}}], "opacity": 0.5,
                           "text": {"fontWeight": 400, "lineHeight": {"value": 150, "unit": "percent"}}});
        let red = VariableValue::Color(vangogh_schema::Color::from_hex("#FF0000").unwrap());
        assert!(write_bound(&mut j, "fills.0.color", &red));
        assert!(!write_bound(&mut j, "fills.0.color", &red), "unchanged the second time");
        assert!(!write_bound(&mut j, "fills.3.color", &red), "no such paint");
        assert!(write_bound(&mut j, "opacity", &VariableValue::Float(7.0)));
        assert_eq!(j["opacity"], json!(1.0));
        assert!(write_bound(&mut j, "text.fontWeight", &VariableValue::Float(651.2)));
        assert_eq!(j["text"]["fontWeight"], json!(651));
        assert!(write_bound(&mut j, "text.lineHeight", &VariableValue::Float(1.25)));
        assert_eq!(j["text"]["lineHeight"], json!({"value": 125.0, "unit": "percent"}), "a multiple in percent");
        j["text"]["lineHeight"] = json!(20.0);
        assert!(write_bound(&mut j, "text.lineHeight", &VariableValue::Float(24.0)));
        assert_eq!(j["text"]["lineHeight"], json!(24.0));
        assert!(!write_bound(&mut j, "autoLayout.gap", &VariableValue::Float(8.0)), "no auto layout");
        assert!(same_value(&json!(4), &json!(4.0)));
    }
}
