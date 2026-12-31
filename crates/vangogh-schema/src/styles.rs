//! Styles (docs/08 § Styles, decisions D27/D30): named, reusable bundles of paints, text
//! settings, effects or layout grids. A style is a `Style` node in the document's `Definitions`
//! subtree (its `name` is the style's name, slashes making groups); layers point at it through
//! their `styles` refs (Figma's `styles: {fill, stroke, text, effect, grid}`) and carry the
//! style's values themselves, so everything that reads a layer sees the styled result. A style may
//! bind variables to its own values (`boundVariables: {"style.text.fontSize": …}`).

use crate::effect::{Effect, MAX_EFFECTS};
use crate::guides::{LayoutGrid, MAX_LAYOUT_GRIDS};
use crate::ids::NodeId;
use crate::node::MAX_PAINTS;
use crate::paint::Paint;
use crate::text::{TextCase, TextData, TextDecoration, TextLength, VerticalTrim};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use ts_rs::TS;

/// What a style holds (Figma's `styleType`). A fill style also styles strokes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum StyleType {
    Fill,
    Text,
    Effect,
    Grid,
}

/// The settings a text style sets (Figma's `TypeStyle` minus colour: a text's colour is its
/// fills, styled by a fill style).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TypeStyle {
    pub font_family: String,
    pub font_weight: u16,
    #[serde(default)]
    pub italic: bool,
    pub font_size: f64,
    /// `None` = Auto.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub line_height: Option<TextLength>,
    #[serde(default)]
    pub letter_spacing: TextLength,
    #[serde(default)]
    pub paragraph_spacing: f64,
    #[serde(default)]
    pub paragraph_indent: f64,
    #[serde(default)]
    pub case: TextCase,
    #[serde(default)]
    pub decoration: TextDecoration,
    #[serde(default)]
    pub vertical_trim: VerticalTrim,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub features: Option<BTreeMap<String, u32>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub variations: Option<BTreeMap<String, f64>>,
}

impl TypeStyle {
    /// The base style of `t`.
    pub fn of(t: &TextData) -> TypeStyle {
        TypeStyle {
            font_family: t.font_family.clone(),
            font_weight: t.font_weight,
            italic: t.italic,
            font_size: t.font_size,
            line_height: t.line_height,
            letter_spacing: t.letter_spacing,
            paragraph_spacing: t.paragraph_spacing,
            paragraph_indent: t.paragraph_indent,
            case: t.case,
            decoration: t.decoration,
            vertical_trim: t.vertical_trim,
            features: t.features.clone(),
            variations: t.variations.clone(),
        }
    }

    /// Set these as `t`'s base style (ranges keep their own overrides).
    pub fn apply_to(&self, t: &mut TextData) {
        t.font_family = self.font_family.clone();
        t.font_weight = self.font_weight;
        t.italic = self.italic;
        t.font_size = self.font_size;
        t.line_height = self.line_height;
        t.letter_spacing = self.letter_spacing;
        t.paragraph_spacing = self.paragraph_spacing;
        t.paragraph_indent = self.paragraph_indent;
        t.case = self.case;
        t.decoration = self.decoration;
        t.vertical_trim = self.vertical_trim;
        t.features = self.features.clone();
        t.variations = self.variations.clone();
    }

    /// The same limits as a text layer's.
    pub fn validate(&self) -> Result<(), String> {
        let mut t = TextData::default();
        self.apply_to(&mut t);
        t.validate()
    }
}

/// A style (on `Style` nodes). The value matching `styleType` is set, and only that one.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct StyleData {
    pub style_type: StyleType,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// Fill styles: the paints, bottom to top.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub paints: Option<Vec<Paint>>,
    /// Text styles.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub text: Option<TypeStyle>,
    /// Effect styles: shadows and blurs, bottom to top.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub effects: Option<Vec<Effect>>,
    /// Grid styles.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub layout_grids: Option<Vec<LayoutGrid>>,
    /// Figma's Hide when publishing: usable in this file, not offered by its library.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden_from_publishing: bool,
}

impl StyleData {
    pub fn validate(&self) -> Result<(), String> {
        let present = [
            (StyleType::Fill, self.paints.is_some()),
            (StyleType::Text, self.text.is_some()),
            (StyleType::Effect, self.effects.is_some()),
            (StyleType::Grid, self.layout_grids.is_some()),
        ];
        if present.iter().any(|(t, set)| *set != (*t == self.style_type)) {
            let field = match self.style_type {
                StyleType::Fill => "paints",
                StyleType::Text => "text",
                StyleType::Effect => "effects",
                StyleType::Grid => "layoutGrids",
            };
            return Err(format!("a {:?} style holds `{field}` and nothing else", self.style_type));
        }
        if self.description.len() > 4096 {
            return Err("descriptions are at most 4096 bytes".into());
        }
        if let Some(p) = &self.paints
            && (p.len() > MAX_PAINTS || !p.iter().all(Paint::is_valid))
        {
            return Err(format!("a fill style has at most {MAX_PAINTS} valid paints"));
        }
        if let Some(t) = &self.text {
            t.validate()?;
        }
        if let Some(fx) = &self.effects {
            if fx.len() > MAX_EFFECTS {
                return Err(format!("an effect style has at most {MAX_EFFECTS} effects"));
            }
            if let Some(p) = fx.iter().find_map(Effect::problem) {
                return Err(p);
            }
        }
        if let Some(g) = &self.layout_grids {
            if g.len() > MAX_LAYOUT_GRIDS {
                return Err(format!("a grid style has at most {MAX_LAYOUT_GRIDS} grids"));
            }
            if let Some(p) = g.iter().find_map(LayoutGrid::problem) {
                return Err(p);
            }
        }
        Ok(())
    }
}

/// A layer's style links (Figma's `styles`). The layer stores the style's values too; editing
/// a linked property directly detaches that link.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct StyleRefs {
    /// A fill style styling `fills`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub fill: Option<NodeId>,
    /// A fill style styling `strokes`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub stroke: Option<NodeId>,
    /// A text style (text layers).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub text: Option<NodeId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub effect: Option<NodeId>,
    /// A grid style styling `layoutGrids` (frames).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub grid: Option<NodeId>,
}

impl StyleRefs {
    pub fn is_empty(&self) -> bool {
        *self == StyleRefs::default()
    }

    /// Each link with the style type it needs: (slot name, style, type).
    pub fn links(&self) -> impl Iterator<Item = (&'static str, NodeId, StyleType)> + '_ {
        [
            ("fill", self.fill, StyleType::Fill),
            ("stroke", self.stroke, StyleType::Fill),
            ("text", self.text, StyleType::Text),
            ("effect", self.effect, StyleType::Effect),
            ("grid", self.grid, StyleType::Grid),
        ]
        .into_iter()
        .filter_map(|(slot, id, t)| id.map(|id| (slot, id, t)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paint::Color;

    #[test]
    fn exactly_the_value_of_its_type() {
        let mut s = StyleData {
            hidden_from_publishing: false,
            style_type: StyleType::Fill,
            description: "Brand primary".into(),
            paints: Some(vec![Paint::solid(Color::from_hex("#1473E6").unwrap())]),
            text: None,
            effects: None,
            layout_grids: None,
        };
        s.validate().unwrap();
        let v = serde_json::to_value(&s).unwrap();
        assert_eq!(v["styleType"], "fill");
        assert_eq!(serde_json::from_value::<StyleData>(v).unwrap(), s);
        s.text = Some(TypeStyle::of(&TextData::default()));
        assert!(s.validate().is_err());
        s.style_type = StyleType::Text;
        s.paints = None;
        s.validate().unwrap();
        s.text.as_mut().unwrap().font_size = -1.0;
        assert!(s.validate().is_err());
    }

    #[test]
    fn type_style_round_trips_through_text() {
        let mut t = TextData { font_family: "Geist".into(), font_size: 24.0, font_weight: 600, ..Default::default() };
        let style = TypeStyle::of(&t);
        t.font_size = 12.0;
        style.apply_to(&mut t);
        assert_eq!(TypeStyle::of(&t), style);
    }
}
