//! A node's top-level properties as JSON one at a time. `Op::Set` edits a property by path; going
//! through the JSON of the property it touches (instead of the whole node) gives the same result
//! — every field deserializes on its own exactly as it does inside the node (no field-level
//! `with`/`flatten`) — at a fraction of the cost: what a drag, an undo step or the variable pass
//! storing a few hundred bound values spends most of its time on otherwise.

use serde_json::Value;
use vangogh_schema::Node;

macro_rules! fields {
    ($($json:literal => $field:ident),* $(,)?) => {
        /// The JSON of `n`'s property `key` (its camelCase name), if it has one by that name.
        pub(crate) fn get(n: &Node, key: &str) -> Option<Value> {
            Some(match key {
                $($json => serde_json::to_value(&n.$field).expect("node properties serialize"),)*
                _ => return None,
            })
        }

        /// Replace `n`'s property `key` with `value` (an error if it isn't one of the property's
        /// values; `None` if there's no such property).
        pub(crate) fn set(n: &mut Node, key: &str, value: Value) -> Option<Result<(), serde_json::Error>> {
            Some(match key {
                $($json => serde_json::from_value(value).map(|v| n.$field = v),)*
                _ => return None,
            })
        }

        /// Every property's JSON name; the index of a name is the property's in the tables below.
        pub(crate) const KEYS: &[&str] = &[$($json),*];

        /// Whether `a` and `b` have the same property `KEYS[i]` (compared as values, not as JSON).
        pub(crate) static SAME: [fn(&Node, &Node) -> bool; KEYS.len()] = [$(|a, b| a.$field == b.$field),*];

        /// Give the first node the second's property `KEYS[i]`.
        pub(crate) static COPY: [fn(&mut Node, &Node); KEYS.len()] = [$(|d, s| d.$field.clone_from(&s.$field)),*];

        /// The JSON of property `KEYS[i]`.
        pub(crate) static GET: [fn(&Node) -> Value; KEYS.len()] =
            [$(|n| serde_json::to_value(&n.$field).expect("node properties serialize")),*];
    };
}

/// The index of property `key` in [`KEYS`].
pub(crate) fn index(key: &str) -> Option<usize> {
    KEYS.iter().position(|k| *k == key)
}

/// Whether `a` and `b` have the same property `key`.
pub(crate) fn same(a: &Node, b: &Node, key: &str) -> bool {
    index(key).is_none_or(|i| SAME[i](a, b))
}

/// Give `dst` the property `key` of `src`.
pub(crate) fn copy(dst: &mut Node, src: &Node, key: &str) {
    if let Some(i) = index(key) {
        COPY[i](dst, src);
    }
}

fields! {
    "name" => name,
    "visible" => visible,
    "locked" => locked,
    "transform" => transform,
    "size" => size,
    "opacity" => opacity,
    "blendMode" => blend_mode,
    "fills" => fills,
    "strokes" => strokes,
    "strokeWeight" => stroke_weight,
    "strokeStyle" => stroke_style,
    "cornerRadius" => corner_radius,
    "cornerSmoothing" => corner_smoothing,
    "arc" => arc,
    "clipsContent" => clips_content,
    "page" => page,
    "document" => document,
    "text" => text,
    "screen" => screen,
    "line" => line,
    "polygon" => polygon,
    "boolean" => boolean,
    "vector" => vector,
    "effects" => effects,
    "exports" => exports,
    "mask" => mask,
    "autoLayout" => auto_layout,
    "layout" => layout,
    "constraints" => constraints,
    "guides" => guides,
    "layoutGrids" => layout_grids,
    "component" => component,
    "instance" => instance,
    "instanceSource" => instance_source,
    "componentPropertyReferences" => component_property_references,
    "boundVariables" => bound_variables,
    "styles" => styles,
    "explicitVariableModes" => explicit_variable_modes,
    "semantics" => semantics,
    "layoutDirection" => layout_direction,
    "variableCollection" => variable_collection,
    "variable" => variable,
    "style" => style,
    "library" => library,
    "detachedFrom" => detached_from,
}

#[cfg(test)]
mod tests {
    use super::*;
    use vangogh_schema::{NodeId, NodeKind};

    /// Every settable top-level property is listed, under its JSON name.
    #[test]
    fn every_property_is_listed() {
        let mut n = Node::new(NodeId::new(1, 1), NodeKind::Text, None, vangogh_schema::FractionalIndex::first(), "T");
        n.effects = Some(vec![]);
        let json = serde_json::to_value(&n).unwrap();
        let schema = schemars::schema_for!(Node).to_value();
        for key in schema["properties"].as_object().unwrap().keys() {
            if matches!(key.as_str(), "id" | "kind" | "parent" | "index") {
                continue;
            }
            let got = get(&n, key).unwrap_or_else(|| panic!("{key} isn't listed"));
            assert_eq!(&got, json.get(key).unwrap_or(&Value::Null), "{key}");
            assert!(set(&mut n.clone(), key, got).unwrap().is_ok(), "{key}");
            let i = index(key).unwrap_or_else(|| panic!("{key} isn't in KEYS"));
            assert_eq!(GET[i](&n), json.get(key).cloned().unwrap_or(Value::Null), "{key}");
        }
        assert_eq!(KEYS.len(), schema["properties"].as_object().unwrap().len() - 4, "id, kind, parent and index aside");
    }
}
