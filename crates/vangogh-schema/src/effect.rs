use crate::paint::Color;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// Most effects a layer can have.
pub const MAX_EFFECTS: usize = 8;
/// Largest blur radius / spread / offset an effect may use (px).
pub const MAX_EFFECT_PX: f64 = 1000.0;

/// A layer effect (Figma's Effects section). Shadows follow the layer's visible shape; blur
/// radius is Figma's (≈ twice the Gaussian standard deviation).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(tag = "type", rename_all = "camelCase")]
#[ts(export)]
pub enum Effect {
    #[serde(rename_all = "camelCase")]
    DropShadow {
        color: Color,
        #[serde(default)]
        x: f64,
        #[serde(default)]
        y: f64,
        #[serde(default)]
        blur: f64,
        #[serde(default)]
        spread: f64,
        #[serde(default = "yes")]
        visible: bool,
        /// Figma's "Show behind transparent areas": the shadow also shows through the layer's
        /// translucent parts. Off (the default), the layer's shape cuts it out.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        show_shadow_behind_node: Option<bool>,
    },
    #[serde(rename_all = "camelCase")]
    InnerShadow {
        color: Color,
        #[serde(default)]
        x: f64,
        #[serde(default)]
        y: f64,
        #[serde(default)]
        blur: f64,
        #[serde(default)]
        spread: f64,
        #[serde(default = "yes")]
        visible: bool,
    },
    /// Blurs the layer itself.
    LayerBlur {
        blur: f64,
        #[serde(default = "yes")]
        visible: bool,
    },
    /// Blurs what is behind the layer (frosted glass), seen through its fill.
    BackgroundBlur {
        blur: f64,
        #[serde(default = "yes")]
        visible: bool,
    },
}

fn yes() -> bool {
    true
}

impl Effect {
    pub fn visible(&self) -> bool {
        match self {
            Effect::DropShadow { visible, .. }
            | Effect::InnerShadow { visible, .. }
            | Effect::LayerBlur { visible, .. }
            | Effect::BackgroundBlur { visible, .. } => *visible,
        }
    }

    /// Why the effect is invalid, if it is.
    pub fn problem(&self) -> Option<String> {
        let px = |name: &str, v: f64, min: f64| {
            (!(v.is_finite() && v >= min && v <= MAX_EFFECT_PX))
                .then(|| format!("{name} must be between {min} and {MAX_EFFECT_PX} (got {v})"))
        };
        match self {
            Effect::DropShadow { color, x, y, blur, spread, .. }
            | Effect::InnerShadow { color, x, y, blur, spread, .. } => {
                if !color.is_valid() {
                    return Some("color channels must be between 0 and 1".into());
                }
                px("x", *x, -MAX_EFFECT_PX)
                    .or_else(|| px("y", *y, -MAX_EFFECT_PX))
                    .or_else(|| px("blur", *blur, 0.0))
                    .or_else(|| px("spread", *spread, -MAX_EFFECT_PX))
            }
            Effect::LayerBlur { blur, .. } | Effect::BackgroundBlur { blur, .. } => px("blur", *blur, 0.0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn effects_serialize_and_validate() {
        let e: Effect =
            serde_json::from_str(r#"{"type":"dropShadow","color":{"r":0,"g":0,"b":0,"a":0.25},"y":4,"blur":4}"#)
                .unwrap();
        // Figma's default drop shadow: 0, 4, blur 4, black at 25%.
        let shadow = Effect::DropShadow {
            color: Color::rgba(0.0, 0.0, 0.0, 0.25),
            x: 0.0,
            y: 4.0,
            blur: 4.0,
            spread: 0.0,
            visible: true,
            show_shadow_behind_node: None,
        };
        assert_eq!(e, shadow);
        assert_eq!(
            serde_json::to_value(Effect::LayerBlur { blur: 8.0, visible: false }).unwrap(),
            serde_json::json!({"type":"layerBlur","blur":8.0,"visible":false})
        );
        assert!(e.problem().is_none());
        assert!(Effect::LayerBlur { blur: -1.0, visible: true }.problem().unwrap().contains("blur"));
        assert!(
            Effect::InnerShadow {
                color: Color::rgba(2.0, 0.0, 0.0, 1.0),
                x: 0.0,
                y: 0.0,
                blur: 0.0,
                spread: 0.0,
                visible: true
            }
            .problem()
            .is_some()
        );
    }
}
