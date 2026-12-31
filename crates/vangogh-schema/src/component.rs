//! Components, component sets and instances (docs/08, decisions D28/D30/D31).
//!
//! - A **main component** is a `Component` node: a frame plus [`ComponentData`]. Variants are the
//!   `Component` children of a `ComponentSet`; a variant's property values are its name
//!   (`"Size=lg, State=hover"`, Figma's rule), read with [`variant_values`].
//! - An **instance** is an `Instance` node with [`InstanceData`] whose sublayers are
//!   **materialized**: real nodes copied from the main, each carrying `instanceSource` — the path
//!   of source ids from the outermost instance down (Figma's `I<instance>;<a>;<b>` id), which is
//!   what overrides are keyed by, so they survive re-materialization (new child ids).
//! - Library items copied into a file carry a [`LibraryRef`].
//!
//! Shapes follow Figma's REST API (`componentPropertyDefinitions` with `Name#id` keys,
//! `componentProperties`, `componentPropertyReferences`, `overrides`, `isExposedInstance`);
//! enum values are camelCase like every other vanGogh enum (`"instanceSwap"` ↔ `"INSTANCE_SWAP"`).

use crate::ids::NodeId;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use ts_rs::TS;

/// Most component properties per component (set), documentation links, overrides per instance.
pub const MAX_COMPONENT_PROPERTIES: usize = 256;
pub const MAX_DOC_LINKS: usize = 16;
pub const MAX_OVERRIDES: usize = 10_000;
/// Deepest nesting of instances inside instances (length of an `instanceSource` path).
pub const MAX_INSTANCE_NESTING: usize = 32;

/// The type of a component property (Figma's `ComponentPropertyType`, plus vanGogh's `slot`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum ComponentPropertyType {
    /// Shows or hides a layer (`componentPropertyReferences.visible`).
    Boolean,
    /// The characters of a text layer (`componentPropertyReferences.characters`).
    Text,
    /// Which component a nested instance shows (`componentPropertyReferences.mainComponent`).
    InstanceSwap,
    /// Which variant of the set (a variant property; its key is the bare name).
    Variant,
    /// A frame whose content each instance fills itself (`componentPropertyReferences.slot`).
    Slot,
}

/// A component property's value: a boolean (boolean), or a string — the text (text), the
/// component's id (instance swap) or the variant value (variant).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(untagged)]
#[ts(export)]
pub enum ComponentPropertyValue {
    Boolean(bool),
    String(String),
}

/// Whether a preferred value is a component or a whole set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum PreferredValueType {
    Component,
    ComponentSet,
}

/// A component offered first in an instance-swap property's picker (Figma's
/// `InstanceSwapPreferredValue`). `key` is a local node id or a library item's key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PreferredValue {
    #[serde(rename = "type")]
    pub kind: PreferredValueType,
    pub key: String,
}

/// How a slot behaves (Figma Plugin API `SlotSettings`). Limits are guidance: a breach shows a
/// warning and never blocks an edit.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SlotSettings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub min_children: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub max_children: Option<u32>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub display_empty_by_default: bool,
    /// New layers fill the slot's counter axis.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stretch_child_on_insert: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub allow_preferred_values_only: bool,
}

/// A link to documentation (Figma's `DocumentationLink`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DocumentationLink {
    pub uri: String,
}

/// A property a component (or set) declares (Figma's `ComponentPropertyDefinition`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ComponentPropertyDefinition {
    #[serde(rename = "type")]
    pub kind: ComponentPropertyType,
    /// The value instances start with; slots have none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub default_value: Option<ComponentPropertyValue>,
    /// Variant properties: the values, in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub variant_options: Vec<String>,
    /// Instance-swap and slot properties: the components offered first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub preferred_values: Vec<PreferredValue>,
    /// Slot properties: limits and defaults. (Figma's REST API has no slots yet; a REST export
    /// leaves slot properties out.)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub slot_settings: Option<SlotSettings>,
}

/// `Label#12:3` → ("Label", Some("12:3")); `Size` → ("Size", None). Figma keys every property
/// but variants with `#<id>` so two properties may share a name.
pub fn split_property_key(key: &str) -> (&str, Option<&str>) {
    match key.rsplit_once('#') {
        Some((name, id)) => (name, Some(id)),
        None => (key, None),
    }
}

/// Variant names and values can't contain these (they'd break `Size=lg, State=hover`).
const VARIANT_RESERVED: [char; 2] = ['=', ','];

impl ComponentPropertyDefinition {
    /// Check the definition and its `key`.
    pub fn validate(&self, key: &str) -> Result<(), String> {
        use ComponentPropertyType::*;
        let (name, id) = split_property_key(key);
        if name.trim().is_empty() || name.len() > 256 {
            return Err(format!("property {key:?}: names are 1–256 bytes, not blank"));
        }
        match (self.kind, id) {
            (Variant, Some(_)) => return Err(format!("variant property {key:?}: the key is the bare name")),
            (Variant, None) if name.contains(VARIANT_RESERVED) => {
                return Err(format!("variant property {key:?}: names can't contain '=' or ','"));
            }
            (Variant, None) => {}
            (_, Some(id)) if !id.is_empty() && !id.contains(char::is_whitespace) => {}
            (_, _) => return Err(format!("property {key:?}: the key is \"<name>#<id>\" (e.g. \"Label#12:3\")")),
        }
        let value_ok = match (self.kind, &self.default_value) {
            (Slot, None) => true,
            (Boolean, Some(ComponentPropertyValue::Boolean(_))) => true,
            (Text, Some(ComponentPropertyValue::String(s))) => s.len() <= crate::text::MAX_TEXT_LEN,
            (InstanceSwap, Some(ComponentPropertyValue::String(s))) => s.parse::<NodeId>().is_ok(),
            (Variant, Some(ComponentPropertyValue::String(s))) => self.variant_options.contains(s),
            _ => false,
        };
        if !value_ok {
            let want = match self.kind {
                Boolean => "a boolean",
                Text => "a string",
                InstanceSwap => "a component id",
                Variant => "one of its variantOptions",
                Slot => "no value",
            };
            return Err(format!("property {key:?}: the default value must be {want}"));
        }
        if !self.variant_options.is_empty() && self.kind != Variant {
            return Err(format!("property {key:?}: only variant properties have variantOptions"));
        }
        for (i, o) in self.variant_options.iter().enumerate() {
            if o.trim().is_empty() || o.len() > 256 || o.contains(VARIANT_RESERVED) {
                return Err(format!("property {key:?}: variant values are 1–256 bytes without '=' or ','"));
            }
            if self.variant_options[..i].contains(o) {
                return Err(format!("property {key:?}: variant value {o:?} is listed twice"));
            }
        }
        if !self.preferred_values.is_empty() && !matches!(self.kind, InstanceSwap | Slot) {
            return Err(format!("property {key:?}: only instance-swap and slot properties have preferredValues"));
        }
        if let Some(s) = &self.slot_settings {
            if self.kind != Slot {
                return Err(format!("property {key:?}: only slot properties have slotSettings"));
            }
            if let (Some(min), Some(max)) = (s.min_children, s.max_children)
                && min > max
            {
                return Err(format!("property {key:?}: minChildren is above maxChildren"));
            }
        }
        Ok(())
    }
}

/// A main component or a component set (on `Component` and `ComponentSet` nodes).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ComponentData {
    /// What it is and when to use it (shown in the assets panel and given to the AI).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub documentation_links: Vec<DocumentationLink>,
    /// The properties instances can set, by key. On a set (variants included) or on a component
    /// outside a set; a variant has none of its own.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub component_property_definitions: BTreeMap<String, ComponentPropertyDefinition>,
    /// The panel order of the non-variant properties, by id (the part of the key after `#`):
    /// listed ones first, the rest after them in creation order; ids no property has are skipped.
    /// Variant properties come first, in the order the variants' names give.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub property_order: Vec<String>,
    /// Figma's Hide when publishing (a main or set): usable in this file, not offered by its
    /// library.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden_from_publishing: bool,
}

impl ComponentData {
    pub fn validate(&self) -> Result<(), String> {
        if self.description.len() > 4096 {
            return Err("descriptions are at most 4096 bytes".into());
        }
        if self.documentation_links.len() > MAX_DOC_LINKS
            || self.documentation_links.iter().any(|l| l.uri.trim().is_empty() || l.uri.len() > 2048)
        {
            return Err(format!("at most {MAX_DOC_LINKS} documentation links of 1–2048 bytes"));
        }
        if self.component_property_definitions.len() > MAX_COMPONENT_PROPERTIES {
            return Err(format!("at most {MAX_COMPONENT_PROPERTIES} component properties"));
        }
        for (key, def) in &self.component_property_definitions {
            def.validate(key)?;
        }
        if self.property_order.len() > MAX_COMPONENT_PROPERTIES
            || self.property_order.iter().enumerate().any(|(i, id)| self.property_order[..i].contains(id))
        {
            return Err(format!("propertyOrder lists at most {MAX_COMPONENT_PROPERTIES} property ids, each once"));
        }
        Ok(())
    }
}

/// The variant values a variant's name gives: `"Size=lg, State=hover"` → {Size: lg, State:
/// hover}. `None` when the name isn't a list of `property=value` pairs with distinct properties.
pub fn variant_values(name: &str) -> Option<BTreeMap<String, String>> {
    let mut out = BTreeMap::new();
    for pair in name.split(',') {
        let (k, v) = pair.split_once('=')?;
        let (k, v) = (k.trim(), v.trim());
        if k.is_empty() || v.is_empty() || v.contains('=') || out.insert(k.to_string(), v.to_string()).is_some() {
            return None;
        }
    }
    Some(out)
}

/// The name of a variant with these values, in the set's property order.
pub fn variant_name<'a>(values: impl IntoIterator<Item = (&'a str, &'a str)>) -> String {
    values.into_iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(", ")
}

/// Which component properties a layer of a main component is wired to (Figma's
/// `componentPropertyReferences`), by property key.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ComponentPropertyReferences {
    /// A boolean property showing or hiding this layer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub visible: Option<String>,
    /// A text property giving this text layer's characters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub characters: Option<String>,
    /// An instance-swap property choosing this nested instance's component.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub main_component: Option<String>,
    /// A slot property: in instances, this frame holds the instance's own layers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub slot: Option<String>,
}

impl ComponentPropertyReferences {
    pub fn is_empty(&self) -> bool {
        *self == ComponentPropertyReferences::default()
    }

    /// (layer field, property key, property type it needs).
    pub fn links(&self) -> impl Iterator<Item = (&'static str, &str, ComponentPropertyType)> + '_ {
        [
            ("visible", &self.visible, ComponentPropertyType::Boolean),
            ("characters", &self.characters, ComponentPropertyType::Text),
            ("mainComponent", &self.main_component, ComponentPropertyType::InstanceSwap),
            ("slot", &self.slot, ComponentPropertyType::Slot),
        ]
        .into_iter()
        .filter_map(|(f, k, t)| k.as_deref().map(|k| (f, k, t)))
    }
}

/// The key of a layer inside an instance in [`InstanceData::overrides`]: its `instanceSource`
/// path joined with `;` (Figma's override id without the leading `I<instance>`), e.g. `"2:5;3:7"`.
/// The instance itself is the empty path, `""` (Figma lists it under the instance's own id).
pub fn override_key(path: &[NodeId]) -> String {
    path.iter().map(NodeId::to_string).collect::<Vec<_>>().join(";")
}

/// The path an [`override_key`] names; `None` if it isn't one.
pub fn parse_override_key(key: &str) -> Option<Vec<NodeId>> {
    if key.is_empty() {
        return Some(vec![]);
    }
    key.split(';').map(|s| s.parse().ok()).collect()
}

/// The overridable unit a property path belongs to, as [`InstanceData::overrides`] lists it: the
/// node property (`fills` for `fills.0.color`, `size` for `size.w`), except for text, auto layout
/// and nested instances, whose fields are overridden one by one (`text.fontSize`,
/// `autoLayout.gap`, `instance.componentProperties`). A text's characters, style ranges and
/// paragraphs are one unit, `text.characters` (custom text keeps its own styling).
pub fn override_path(path: &str) -> String {
    let mut segs = path.splitn(3, '.');
    let key = segs.next().unwrap_or(path);
    match (key, segs.next()) {
        ("text", Some("runs" | "paragraphs" | "characters")) => "text.characters".into(),
        ("text" | "autoLayout" | "instance", Some(field)) => format!("{key}.{field}"),
        _ => key.into(),
    }
}

/// An instance (on `Instance` nodes). Its layers are materialized copies of the main's, kept in
/// step by `Doc::apply` (D28); the values live on those layers, and this records which of them
/// the instance overrides.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct InstanceData {
    /// The main component (a `Component` node; a library main lives in `Definitions`). If it
    /// was deleted, the instance keeps its layers and shows as missing its main.
    pub component_id: NodeId,
    /// Property values set on this instance, by key (unset = the definition's default).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub component_properties: BTreeMap<String, ComponentPropertyValue>,
    /// Overridden properties per layer: [`override_key`] → property paths (sorted), e.g.
    /// `{"2:5": ["fills"], "2:9": ["text.characters"]}`. Kept for layers the main no longer has
    /// (hidden, for undo) until the overrides are reset.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub overrides: BTreeMap<String, Vec<String>>,
    /// A nested instance (in a main) whose properties its instances show (Figma's "expose").
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_exposed_instance: bool,
}

impl InstanceData {
    pub fn validate(&self) -> Result<(), String> {
        if self.component_properties.len() > MAX_COMPONENT_PROPERTIES {
            return Err(format!("at most {MAX_COMPONENT_PROPERTIES} component property values"));
        }
        if self.overrides.len() > MAX_OVERRIDES {
            return Err(format!("at most {MAX_OVERRIDES} overridden layers per instance"));
        }
        for (key, fields) in &self.overrides {
            if parse_override_key(key).is_none() {
                return Err(format!("override key {key:?} isn't a path of layer ids (\"2:5;3:7\")"));
            }
            if fields.is_empty() || fields.windows(2).any(|w| w[0] >= w[1]) {
                return Err(format!("override {key:?}: list the overridden properties once each, sorted"));
            }
            if let Some(f) = fields.iter().find(|f| !crate::node::Node::is_settable_path(f)) {
                return Err(format!("override {key:?}: {f:?} isn't a layer property"));
            }
        }
        Ok(())
    }
}

/// Where a copied library item came from (D31): the publishing file, the item's stable key
/// there, and the published version it was copied from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LibraryRef {
    pub file_key: String,
    pub key: String,
    pub version: String,
}

impl LibraryRef {
    pub fn validate(&self) -> Result<(), String> {
        if [&self.file_key, &self.key, &self.version].iter().any(|s| s.trim().is_empty() || s.len() > 256) {
            return Err("a library reference's fileKey, key and version are 1–256 bytes".into());
        }
        Ok(())
    }
}

/// Where a frame came from when it is a detached instance (vanGogh; Figma keeps no trace): the main
/// component the instance showed, and that main's library key when it came from a library (a
/// key holds across files, an id doesn't). Copies of the frame keep it; lint and the design
/// checks report the frame as detached while its layers are still that main's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DetachedFrom {
    pub component_id: NodeId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub component_key: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn figma_shaped_definitions_round_trip() {
        let defs = json!({
            "Label#12:3": {"type": "text", "defaultValue": "Button"},
            "Has icon#12:4": {"type": "boolean", "defaultValue": true},
            "Icon#12:5": {"type": "instanceSwap", "defaultValue": "4:2",
                          "preferredValues": [{"type": "component", "key": "4:2"}]},
            "Size": {"type": "variant", "defaultValue": "md", "variantOptions": ["sm", "md", "lg"]},
            "Content#12:6": {"type": "slot", "slotSettings": {"maxChildren": 3}}
        });
        let c: ComponentData =
            serde_json::from_value(json!({"description": "Primary action", "componentPropertyDefinitions": defs}))
                .unwrap();
        c.validate().unwrap();
        assert_eq!(serde_json::to_value(&c).unwrap()["componentPropertyDefinitions"], defs);
    }

    #[test]
    fn definitions_reject_wrong_keys_and_values() {
        let def = |kind, v: Option<ComponentPropertyValue>, opts: &[&str]| ComponentPropertyDefinition {
            kind,
            default_value: v,
            variant_options: opts.iter().map(|s| s.to_string()).collect(),
            preferred_values: vec![],
            slot_settings: None,
        };
        use ComponentPropertyType::*;
        use ComponentPropertyValue as V;
        assert!(def(Text, Some(V::String("x".into())), &[]).validate("Label").is_err(), "needs #id");
        assert!(def(Text, Some(V::Boolean(true)), &[]).validate("Label#1:2").is_err());
        assert!(def(Variant, Some(V::String("md".into())), &["sm", "md"]).validate("Size#1:2").is_err());
        assert!(def(Variant, Some(V::String("xl".into())), &["sm", "md"]).validate("Size").is_err());
        assert!(def(Variant, Some(V::String("a".into())), &["a", "a"]).validate("Size").is_err());
        assert!(def(Variant, Some(V::String("a=b".into())), &["a=b"]).validate("Size").is_err());
        assert!(def(InstanceSwap, Some(V::String("not an id".into())), &[]).validate("Icon#1:3").is_err());
        assert!(def(Slot, Some(V::Boolean(true)), &[]).validate("Content#1:4").is_err());
        assert!(def(Boolean, Some(V::Boolean(false)), &[]).validate("Show#1:5").is_ok());
    }

    #[test]
    fn variant_names_and_override_keys() {
        let v = variant_values("Size=lg, State=hover").unwrap();
        assert_eq!(v["Size"], "lg");
        assert_eq!(variant_name(v.iter().map(|(k, v)| (k.as_str(), v.as_str()))), "Size=lg, State=hover");
        for bad in ["Button", "Size=", "=lg", "Size=lg, Size=sm", "a=b=c"] {
            assert!(variant_values(bad).is_none(), "{bad}");
        }
        let path = vec![NodeId::new(2, 5), NodeId::new(3, 7)];
        assert_eq!(override_key(&path), "2:5;3:7");
        assert_eq!(parse_override_key("2:5;3:7"), Some(path));
        assert_eq!(parse_override_key("2:5;"), None);
        assert_eq!((override_key(&[]), parse_override_key("")), (String::new(), Some(vec![])), "the instance itself");
        for (path, unit) in [
            ("fills.0.color", "fills"),
            ("size.w", "size"),
            ("text.fontSize", "text.fontSize"),
            ("text.runs", "text.characters"),
            ("autoLayout.padding.top", "autoLayout.padding"),
            ("instance.componentId", "instance.componentId"),
            ("text", "text"),
        ] {
            assert_eq!(override_path(path), unit, "{path}");
        }

        let mut i = InstanceData {
            component_id: NodeId::new(2, 1),
            component_properties: BTreeMap::new(),
            overrides: BTreeMap::from([("2:5".into(), vec!["fills".into(), "text.characters".into()])]),
            is_exposed_instance: false,
        };
        i.validate().unwrap();
        i.overrides.insert("2:6".into(), vec!["text.characters".into(), "fills".into()]);
        assert!(i.validate().is_err(), "unsorted");
        i.overrides.insert("2:6".into(), vec!["fill".into()]);
        assert!(i.validate().is_err(), "not a property");
    }
}
