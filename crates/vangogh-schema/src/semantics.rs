//! What a layer *means* (docs/12 F9, DIRECTION §6.5 Stage 1): an accessibility role and name, alt
//! text, the designer's intent and the code it maps to, plus the layout direction (RTL). Read by
//! lint (missing names, RTL issues), codegen (ARIA, `alt`, `dir`) and the AI.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// Longest semantics text (label, description, alt, intent, code link), in bytes.
pub const MAX_SEMANTICS_TEXT: usize = 4096;

/// Accessibility roles (the same names as `vangogh_lint::Role` and `vangogh_codegen::IrRole`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum Role {
    Button,
    Link,
    TextField,
    Checkbox,
    Radio,
    Switch,
    Tab,
    MenuItem,
    Slider,
    /// With `level` 1–6.
    Heading,
    Image,
    Icon,
    List,
    ListItem,
    Navigation,
    Header,
    Footer,
    Main,
    Section,
    Dialog,
    Card,
    /// Decorative: hidden from assistive technology.
    Presentation,
}

/// A layer's semantic metadata. Every field is optional; `None` = not said (lint and codegen
/// infer from names and shapes).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Semantics {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub role: Option<Role>,
    /// Heading level 1–6 (headings only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub level: Option<u8>,
    /// Accessible name (`aria-label`), when the visible text doesn't say it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub label: Option<String>,
    /// Longer accessible description (`aria-describedby`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub description: Option<String>,
    /// Alternative text of an image ("" = decorative).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub alt: Option<String>,
    /// What the layer is for, in the designer's words ("primary action of the checkout").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub intent: Option<String>,
    /// The code counterpart: a repository path and/or component, e.g. `src/ui/Button.tsx#Button`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub code_link: Option<String>,
}

impl Semantics {
    pub fn validate(&self) -> Result<(), String> {
        match (self.role, self.level) {
            (_, None) => {}
            (Some(Role::Heading), Some(l)) if (1..=6).contains(&l) => {}
            (Some(Role::Heading), Some(_)) => return Err("a heading's level is 1–6".into()),
            (_, Some(_)) => return Err("only headings have a level".into()),
        }
        let texts = [&self.label, &self.description, &self.alt, &self.intent, &self.code_link];
        if texts.iter().any(|t| t.as_ref().is_some_and(|t| t.len() > MAX_SEMANTICS_TEXT)) {
            return Err(format!("semantics texts are at most {MAX_SEMANTICS_TEXT} bytes"));
        }
        Ok(())
    }
}

/// Direction of a layer's content: text, auto layout flow and alignment (`start`/`end`). A node
/// without one (`None`) inherits its parent's; the root default is left to right.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum LayoutDirection {
    #[default]
    Ltr,
    Rtl,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heading_levels_and_lengths() {
        let mut s = Semantics { role: Some(Role::Heading), level: Some(2), ..Default::default() };
        assert!(s.validate().is_ok());
        s.level = Some(7);
        assert!(s.validate().is_err());
        s.role = Some(Role::Button);
        s.level = Some(1);
        assert!(s.validate().is_err());
        s.level = None;
        s.label = Some("x".repeat(MAX_SEMANTICS_TEXT + 1));
        assert!(s.validate().is_err());
        assert_eq!(serde_json::to_value(Role::TextField).unwrap(), "textField");
    }
}
