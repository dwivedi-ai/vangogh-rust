//! Variables (design tokens; docs/08, decisions D27/D29/D30). A collection is a
//! `VariableCollection` node in the document's `Definitions` subtree and its variables are its
//! children (`Variable` nodes); the node's `name` is the collection's or variable's name, slashes
//! making groups (`color/bg/surface`). The data blocks mirror Figma's REST shapes
//! (`/v1/files/:key/variables/local`) field for field; enum values are camelCase like every other
//! vanGogh enum (`resolvedType: "color"` ↔ Figma's `"COLOR"`).

use crate::ids::NodeId;
use crate::paint::Color;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use ts_rs::TS;

/// A mode of a collection (Figma's `modeId`, e.g. `"1:0"`). Minted from the editing session's id
/// counter like node ids, so concurrent sessions never collide, but it names no node.
pub type ModeId = NodeId;

/// Figma's limits: modes per collection, characters of a mode name, variables per collection.
pub const MAX_MODES: usize = 40;
pub const MAX_MODE_NAME: usize = 40;
pub const MAX_VARIABLES_PER_COLLECTION: usize = 5000;
/// Longest string value, in bytes.
pub const MAX_STRING_VALUE: usize = 16 * 1024;

/// A collection's mode (Figma: `{modeId, name}`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct VariableMode {
    pub mode_id: ModeId,
    pub name: String,
}

/// A variable collection (on `VariableCollection` nodes; its variables are the node's children).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CollectionData {
    /// At least one; the order is the order of the mode columns.
    pub modes: Vec<VariableMode>,
    /// One of `modes`: what layers without an explicit mode for this collection use.
    pub default_mode_id: ModeId,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden_from_publishing: bool,
}

impl CollectionData {
    pub fn has_mode(&self, mode: ModeId) -> bool {
        self.modes.iter().any(|m| m.mode_id == mode)
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.modes.is_empty() || self.modes.len() > MAX_MODES {
            return Err(format!("a collection has 1–{MAX_MODES} modes"));
        }
        for (i, m) in self.modes.iter().enumerate() {
            if m.name.trim().is_empty() || m.name.chars().count() > MAX_MODE_NAME {
                return Err(format!("mode names are 1–{MAX_MODE_NAME} characters, not blank"));
            }
            if self.modes[..i].iter().any(|o| o.mode_id == m.mode_id) {
                return Err(format!("mode {} is listed twice", m.mode_id));
            }
            if self.modes[..i].iter().any(|o| o.name == m.name) {
                return Err(format!("two modes are named {:?}", m.name));
            }
        }
        if !self.has_mode(self.default_mode_id) {
            return Err(format!("the default mode {} is not one of the collection's modes", self.default_mode_id));
        }
        Ok(())
    }
}

/// The type of a variable's values (Figma's `resolvedType`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum VariableType {
    Boolean,
    Float,
    String,
    Color,
}

/// Tag of an alias value (Figma's `"VARIABLE_ALIAS"`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum AliasType {
    VariableAlias,
}

/// A value that refers to another variable (Figma: `{type: "VARIABLE_ALIAS", id}`). It resolves
/// in the target's own collection's mode for the layer (docs/08 § Resolution).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[ts(export)]
pub struct VariableAlias {
    #[serde(rename = "type")]
    pub kind: AliasType,
    pub id: NodeId,
}

impl VariableAlias {
    pub fn to(id: NodeId) -> VariableAlias {
        VariableAlias { kind: AliasType::VariableAlias, id }
    }
}

/// One mode's value of a variable: a literal of the variable's type, or an alias.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(untagged)]
#[ts(export)]
pub enum VariableValue {
    Alias(VariableAlias),
    Color(Color),
    Boolean(bool),
    Float(f64),
    String(String),
}

impl VariableValue {
    /// The alias target, if this is an alias.
    pub fn alias(&self) -> Option<NodeId> {
        match self {
            VariableValue::Alias(a) => Some(a.id),
            _ => None,
        }
    }
}

/// Where a variable may be applied (Figma's `VariableScope`), which pickers offer it. Advisory
/// for the model (Figma doesn't refuse a binding outside its scopes); `variable.bind` checks it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum VariableScope {
    /// Everywhere its type fits; can't be combined with other scopes.
    AllScopes,
    TextContent,
    CornerRadius,
    WidthHeight,
    Gap,
    /// Every fill; can't be combined with the three fill scopes below.
    AllFills,
    FrameFill,
    ShapeFill,
    TextFill,
    StrokeColor,
    StrokeFloat,
    EffectFloat,
    EffectColor,
    Opacity,
    /// The opacity of a colour (Figma, 2026-09).
    ColorOpacity,
    FontFamily,
    FontStyle,
    FontWeight,
    FontSize,
    LineHeight,
    LetterSpacing,
    ParagraphSpacing,
    ParagraphIndent,
    FontVariations,
}

impl VariableScope {
    /// Whether a variable of type `t` may have this scope (Figma's per-type lists; Figma lists
    /// none for booleans, which vanGogh reads as `allScopes` only).
    pub fn fits(self, t: VariableType) -> bool {
        use VariableScope::*;
        match self {
            AllScopes => true,
            AllFills | FrameFill | ShapeFill | TextFill | StrokeColor | EffectColor => t == VariableType::Color,
            TextContent => matches!(t, VariableType::String | VariableType::Float),
            FontFamily | FontStyle | FontVariations => t == VariableType::String,
            CornerRadius | WidthHeight | Gap | StrokeFloat | EffectFloat | Opacity | ColorOpacity | FontWeight
            | FontSize | LineHeight | LetterSpacing | ParagraphSpacing | ParagraphIndent => t == VariableType::Float,
        }
    }
}

/// A variable's name in code per platform (Figma's `codeSyntax`: WEB, ANDROID, iOS).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CodeSyntax {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub web: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub android: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub ios: Option<String>,
}

impl CodeSyntax {
    pub fn is_empty(&self) -> bool {
        *self == CodeSyntax::default()
    }
}

fn all_scopes() -> Vec<VariableScope> {
    vec![VariableScope::AllScopes]
}

/// A variable (on `Variable` nodes, children of their collection).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct VariableData {
    pub resolved_type: VariableType,
    /// A value for every mode of the collection, keyed by mode id.
    pub values_by_mode: BTreeMap<ModeId, VariableValue>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// Absent = `[allScopes]` (Figma's default); `[]` = offered nowhere.
    #[serde(default = "all_scopes")]
    pub scopes: Vec<VariableScope>,
    #[serde(default, skip_serializing_if = "CodeSyntax::is_empty")]
    pub code_syntax: CodeSyntax,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden_from_publishing: bool,
}

impl VariableData {
    /// Checks that need nothing but the variable itself (value types, scopes). The collection's
    /// modes and alias targets are checked by the document store.
    pub fn validate(&self) -> Result<(), String> {
        if self.values_by_mode.len() > MAX_MODES {
            return Err(format!("a variable has at most {MAX_MODES} values"));
        }
        for v in self.values_by_mode.values() {
            match v {
                VariableValue::Alias(_) => {}
                VariableValue::Color(c) if self.resolved_type == VariableType::Color => {
                    if ![c.r, c.g, c.b, c.a].iter().all(|x| x.is_finite() && (0.0..=1.0).contains(x)) {
                        return Err("colour values are between 0 and 1".into());
                    }
                }
                VariableValue::Float(x) if self.resolved_type == VariableType::Float => {
                    if !x.is_finite() {
                        return Err("number values must be finite".into());
                    }
                }
                VariableValue::String(s) if self.resolved_type == VariableType::String => {
                    if s.len() > MAX_STRING_VALUE {
                        return Err(format!("string values are at most {MAX_STRING_VALUE} bytes"));
                    }
                }
                VariableValue::Boolean(_) if self.resolved_type == VariableType::Boolean => {}
                other => {
                    return Err(format!(
                        "a {:?} variable can't hold {}",
                        self.resolved_type,
                        serde_json::to_string(other).unwrap_or_default()
                    ));
                }
            }
        }
        let mut sorted = self.scopes.clone();
        sorted.sort();
        sorted.dedup();
        if sorted.len() != self.scopes.len() {
            return Err("a scope is listed twice".into());
        }
        if let Some(s) = self.scopes.iter().find(|s| !s.fits(self.resolved_type)) {
            return Err(format!("scope {s:?} doesn't fit a {:?} variable", self.resolved_type));
        }
        if self.scopes.len() > 1 && self.scopes.contains(&VariableScope::AllScopes) {
            return Err("allScopes can't be combined with other scopes".into());
        }
        let fills = [VariableScope::FrameFill, VariableScope::ShapeFill, VariableScope::TextFill];
        if self.scopes.contains(&VariableScope::AllFills) && self.scopes.iter().any(|s| fills.contains(s)) {
            return Err("allFills can't be combined with frameFill, shapeFill or textFill".into());
        }
        let names = [&self.code_syntax.web, &self.code_syntax.android, &self.code_syntax.ios];
        if names.iter().any(|n| n.as_ref().is_some_and(|n| n.trim().is_empty() || n.len() > 256)) {
            return Err("code syntax names are 1–256 bytes, not blank".into());
        }
        if self.description.len() > 4096 {
            return Err("descriptions are at most 4096 bytes".into());
        }
        Ok(())
    }

    /// The variables this one aliases, each once.
    pub fn aliases(&self) -> impl Iterator<Item = NodeId> + '_ {
        let mut seen = vec![];
        self.values_by_mode.values().filter_map(VariableValue::alias).filter(move |id| {
            let new = !seen.contains(id);
            seen.push(*id);
            new
        })
    }
}

/// A property a variable can be bound to from the editor (Figma's bindable fields, docs/08
/// § Bindable properties): the variable type it takes and the scope a variable needs to be offered
/// for it. What `variable.bind` accepts and what pickers filter by; the document store accepts any
/// typed path ([`crate::Node::bindable_types`]), so files from elsewhere load.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BindableField {
    pub resolved_type: VariableType,
    /// `None`: no scope narrows it (booleans, and fields Figma has no scope for).
    pub scope: Option<VariableScope>,
}

impl BindableField {
    /// Whether a variable with `scopes` is offered for this field (`allScopes` everywhere,
    /// `allFills` for the three fill scopes).
    pub fn offers(&self, scopes: &[VariableScope]) -> bool {
        use VariableScope::*;
        match self.scope {
            None => true,
            Some(s) => {
                scopes.contains(&AllScopes)
                    || scopes.contains(&s)
                    || (matches!(s, FrameFill | ShapeFill | TextFill) && scopes.contains(&AllFills))
            }
        }
    }
}

/// The field at `path` of a node of `kind`, if a variable can be bound to it there: paints'
/// colours (`fills.0.color`, gradient stops `fills.0.stops.1.color`), stroke colours and weights,
/// corner radius, opacity, visibility, width/height and min/max, auto layout gap and padding,
/// effect colours and numbers, layout grid numbers, text content and font settings — and on a
/// style the same fields of its value (`style.paints.0.color`, `style.text.fontSize`,
/// `style.effects.0.blur`, `style.layoutGrids.0.gutter`).
pub fn bindable_field(kind: crate::NodeKind, path: &str) -> Option<BindableField> {
    use VariableScope::*;
    use VariableType::{Boolean, Color, Float, String};
    let segs: Vec<&str> = path.split('.').collect();
    let num = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let field = |t, scope| Some(BindableField { resolved_type: t, scope });
    let fill_scope = match kind {
        crate::NodeKind::Text => TextFill,
        k if k.is_frame_like() || k == crate::NodeKind::Section => FrameFill,
        _ => ShapeFill,
    };
    let paint = |segs: &[&str], scope: Option<VariableScope>| match segs {
        [i, "color"] | [i, "stops", _, "color"] if num(i) && segs.get(2).is_none_or(|s| num(s)) => field(Color, scope),
        _ => None,
    };
    let effect = |segs: &[&str]| match segs {
        [i, "color"] if num(i) => field(Color, Some(EffectColor)),
        [i, "x" | "y" | "blur" | "spread"] if num(i) => field(Float, Some(EffectFloat)),
        _ => None,
    };
    let grid = |segs: &[&str]| match segs {
        [i, "count" | "size" | "gutter" | "margin"] if num(i) => field(Float, None),
        [i, "color"] if num(i) => field(Color, None),
        _ => None,
    };
    let text = |segs: &[&str], content: bool| match segs {
        ["characters"] if content => field(String, Some(TextContent)),
        ["fontFamily"] => field(String, Some(FontFamily)),
        ["fontWeight"] => field(Float, Some(FontWeight)),
        ["fontSize"] => field(Float, Some(FontSize)),
        ["lineHeight"] => field(Float, Some(LineHeight)),
        ["letterSpacing"] => field(Float, Some(LetterSpacing)),
        ["paragraphSpacing"] => field(Float, Some(ParagraphSpacing)),
        ["paragraphIndent"] => field(Float, Some(ParagraphIndent)),
        _ => None,
    };
    if kind == crate::NodeKind::Style {
        return match segs.as_slice() {
            ["style", "paints", rest @ ..] => paint(rest, None),
            ["style", "text", rest @ ..] => text(rest, false),
            ["style", "effects", rest @ ..] => effect(rest),
            ["style", "layoutGrids", rest @ ..] => grid(rest),
            _ => None,
        };
    }
    if !kind.is_scene() {
        return None;
    }
    let frame = kind.is_frame_like();
    match segs.as_slice() {
        ["fills", rest @ ..] => paint(rest, Some(fill_scope)),
        ["strokes", rest @ ..] => paint(rest, Some(StrokeColor)),
        ["strokeWeight"] => field(Float, Some(StrokeFloat)),
        ["strokeStyle", "weights", "top" | "right" | "bottom" | "left"] => field(Float, Some(StrokeFloat)),
        ["cornerRadius"] if frame || kind == crate::NodeKind::Rectangle => field(Float, Some(CornerRadius)),
        ["opacity"] => field(Float, Some(Opacity)),
        ["visible"] => field(Boolean, None),
        ["size", "w" | "h"] => field(Float, Some(WidthHeight)),
        ["layout", "minW" | "maxW" | "minH" | "maxH"] => field(Float, Some(WidthHeight)),
        ["autoLayout", "gap" | "crossGap"] if frame => field(Float, Some(Gap)),
        ["autoLayout", "padding", "top" | "right" | "bottom" | "left"] if frame => field(Float, Some(Gap)),
        ["autoLayout", "grid", "columnGap" | "rowGap"] if frame => field(Float, Some(Gap)),
        ["effects", rest @ ..] => effect(rest),
        ["layoutGrids", rest @ ..] if frame => grid(rest),
        ["text", rest @ ..] if kind == crate::NodeKind::Text => text(rest, true),
        _ => None,
    }
}

/// A slash-grouped name of a variable, style or component (`color/bg/surface`): not blank, no
/// empty group, at most 512 bytes. Variables also can't use `.`, `{` or `}` (Figma: they would
/// break alias syntax in token files).
pub fn check_group_name(name: &str, variable: bool) -> Result<(), String> {
    if name.trim().is_empty() || name.len() > 512 {
        return Err("names are 1–512 bytes, not blank".into());
    }
    if name.split('/').any(|seg| seg.trim().is_empty()) {
        return Err(format!("{name:?} has an empty group (\"a//b\", or a leading or trailing \"/\")"));
    }
    if variable && name.contains(['.', '{', '}']) {
        return Err(format!("variable names can't contain '.', '{{' or '}}' ({name:?})"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn mode(n: u32) -> ModeId {
        NodeId::new(1, n)
    }

    #[test]
    fn values_round_trip_in_figma_shapes() {
        let v: VariableData = serde_json::from_value(json!({
            "resolvedType": "color",
            "valuesByMode": {
                "1:1": {"r": 1, "g": 1, "b": 1, "a": 1},
                "1:2": {"type": "variableAlias", "id": "2:7"}
            }
        }))
        .unwrap();
        assert_eq!(v.values_by_mode[&mode(1)], VariableValue::Color(Color::WHITE));
        assert_eq!(v.values_by_mode[&mode(2)], VariableValue::Alias(VariableAlias::to(NodeId::new(2, 7))));
        assert_eq!(v.scopes, vec![VariableScope::AllScopes], "absent scopes = all");
        let back = serde_json::to_value(&v).unwrap();
        assert_eq!(back["valuesByMode"]["1:2"], json!({"type": "variableAlias", "id": "2:7"}));
        assert_eq!(serde_json::from_value::<VariableData>(back).unwrap(), v);
        // Plain literals of every type.
        for (t, lit) in [("float", json!(8.5)), ("string", json!("Inter")), ("boolean", json!(true))] {
            let v: VariableData =
                serde_json::from_value(json!({"resolvedType": t, "valuesByMode": {"1:1": lit}, "scopes": []})).unwrap();
            v.validate().unwrap();
            assert!(v.scopes.is_empty());
        }
    }

    #[test]
    fn validation_catches_type_scope_and_name_mistakes() {
        let mut v = VariableData {
            resolved_type: VariableType::Float,
            values_by_mode: BTreeMap::from([(mode(1), VariableValue::Float(4.0))]),
            description: String::new(),
            scopes: vec![VariableScope::Gap, VariableScope::CornerRadius],
            code_syntax: CodeSyntax { web: Some("--space-1".into()), ..Default::default() },
            hidden_from_publishing: false,
        };
        v.validate().unwrap();
        v.values_by_mode.insert(mode(2), VariableValue::String("x".into()));
        assert!(v.validate().unwrap_err().contains("can't hold"));
        v.values_by_mode.insert(mode(2), VariableValue::Float(f64::NAN));
        assert!(v.validate().is_err());
        v.values_by_mode.insert(mode(2), VariableValue::Float(2.0));
        v.scopes.push(VariableScope::TextFill);
        assert!(v.validate().unwrap_err().contains("doesn't fit"));
        v.scopes = vec![VariableScope::AllScopes, VariableScope::Gap];
        assert!(v.validate().is_err());
        v.scopes = vec![VariableScope::Gap, VariableScope::Gap];
        assert!(v.validate().is_err());

        assert!(check_group_name("color/bg/surface", true).is_ok());
        for bad in ["", " ", "a//b", "/a", "a/", "a.b"] {
            assert!(check_group_name(bad, true).is_err(), "{bad:?}");
        }
        assert!(check_group_name("Body.Large", false).is_ok());
    }

    #[test]
    fn collections_need_a_default_among_unique_modes() {
        let m = |n, name: &str| VariableMode { mode_id: mode(n), name: name.into() };
        let mut c = CollectionData {
            modes: vec![m(1, "Light"), m(2, "Dark")],
            default_mode_id: mode(1),
            hidden_from_publishing: false,
        };
        c.validate().unwrap();
        c.default_mode_id = mode(3);
        assert!(c.validate().is_err());
        c.default_mode_id = mode(1);
        c.modes.push(m(2, "Dim"));
        assert!(c.validate().is_err());
        c.modes[2] = m(3, "Dark");
        assert!(c.validate().is_err());
        c.modes.clear();
        assert!(c.validate().is_err());
    }
}
