//! Auto layout, layout-child properties and constraints (docs/07, Figma's model).
//!
//! Layout results are **stored**: every transaction that touches an auto-layout frame (or a
//! layer inside one) is followed, in the same transaction, by the ops that move and resize its
//! layers to where `vangogh-layout` puts them (decision D15 in docs/02). Readers — renderers, export,
//! hit testing, the AI outline — just read `transform` and `size`.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// Largest padding, gap or track size accepted (px).
pub const MAX_LAYOUT_PX: f64 = 100_000.0;
/// Most grid tracks per axis.
pub const MAX_GRID_TRACKS: usize = 256;

/// Direction of an auto-layout frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum LayoutMode {
    /// Children flow left to right (a row).
    #[default]
    Horizontal,
    /// Children flow top to bottom (a column).
    Vertical,
    /// Children are placed in grid cells (`grid` tracks).
    Grid,
}

/// Distribution along the main axis (CSS `justify-content`); also the alignment of wrapped lines.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum MainAlign {
    #[default]
    Start,
    Center,
    End,
    /// Figma's gap "Auto": free space goes between the children (`space-between`).
    SpaceBetween,
}

/// Alignment on the cross axis (CSS `align-items` / `align-self`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum CrossAlign {
    #[default]
    Start,
    Center,
    End,
    /// First text baselines line up (horizontal layouts; elsewhere it acts as start).
    Baseline,
}

/// How a layer is sized on one axis (Figma's "resizing").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum Sizing {
    /// Keeps its size.
    #[default]
    Fixed,
    /// Sizes to its content: an auto-layout frame to its children plus padding, text to its text.
    Hug,
    /// Takes the space its auto-layout parent has left on the main axis, or stretches on the
    /// cross axis. Only for children of auto-layout frames.
    Fill,
}

/// How a layer follows its parent frame when the frame is resized (per axis).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum Constraint {
    /// Left (horizontal) or top (vertical): keeps its distance to that edge.
    #[default]
    Min,
    /// Right or bottom: keeps its distance to that edge.
    Max,
    /// Left & right or top & bottom: keeps both distances, so it stretches.
    Stretch,
    /// Keeps its offset from the parent's center.
    Center,
    /// Position and size scale with the parent.
    Scale,
}

/// Constraints of a layer inside a frame without auto layout (or an absolute child).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Constraints {
    #[serde(default)]
    pub horizontal: Constraint,
    #[serde(default)]
    pub vertical: Constraint,
}

/// Padding inside an auto-layout frame, px.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Padding {
    #[serde(default)]
    pub top: f64,
    #[serde(default)]
    pub right: f64,
    #[serde(default)]
    pub bottom: f64,
    #[serde(default)]
    pub left: f64,
}

impl Padding {
    pub const fn all(v: f64) -> Padding {
        Padding { top: v, right: v, bottom: v, left: v }
    }
    pub const fn symmetric(vertical: f64, horizontal: f64) -> Padding {
        Padding { top: vertical, right: horizontal, bottom: vertical, left: horizontal }
    }
    pub fn values(&self) -> [f64; 4] {
        [self.top, self.right, self.bottom, self.left]
    }
}

/// One grid track (a column or a row).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export)]
pub enum GridTrack {
    /// A fixed size in px.
    Fixed { size: f64 },
    /// A share of the space left over (CSS `fr`).
    Fr { fr: f64 },
    /// As large as its largest item (CSS `max-content`).
    Hug,
}

/// Columns, rows and gaps of a grid auto layout.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct GridTracks {
    #[serde(default)]
    pub columns: Vec<GridTrack>,
    #[serde(default)]
    pub rows: Vec<GridTrack>,
    #[serde(default)]
    pub column_gap: f64,
    #[serde(default)]
    pub row_gap: f64,
}

/// Auto layout of a frame (Figma's auto layout).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AutoLayout {
    pub mode: LayoutMode,
    /// Children flow onto new lines when they don't fit (horizontal and vertical only).
    #[serde(default)]
    pub wrap: bool,
    /// Space between children, px (negative overlaps them). Ignored while `mainAlign` is
    /// `spaceBetween` (except as the minimum when wrapping).
    #[serde(default)]
    pub gap: f64,
    /// Space between wrapped lines, px.
    #[serde(default)]
    pub cross_gap: f64,
    #[serde(default)]
    pub padding: Padding,
    #[serde(default)]
    pub main_align: MainAlign,
    #[serde(default)]
    pub cross_align: CrossAlign,
    /// Alignment of wrapped lines inside the frame.
    #[serde(default)]
    pub wrap_align: MainAlign,
    /// Strokes take up space: the frame's (inside) stroke insets its content, children's strokes
    /// push their neighbours. Off = strokes are paint only.
    #[serde(default)]
    pub strokes_in_layout: bool,
    /// Canvas stacking: the first child is drawn on top (Figma's "First on top").
    #[serde(default)]
    pub reverse_z: bool,
    /// Tracks for the grid mode.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub grid: Option<GridTracks>,
}

impl AutoLayout {
    pub fn validate(&self) -> Result<(), String> {
        let ok = |v: f64, neg: bool| v.is_finite() && v.abs() <= MAX_LAYOUT_PX && (neg || v >= 0.0);
        if !ok(self.gap, true) {
            return Err(format!("auto layout gap must be between -{MAX_LAYOUT_PX} and {MAX_LAYOUT_PX} px"));
        }
        if !ok(self.cross_gap, false) {
            return Err(format!("auto layout crossGap must be between 0 and {MAX_LAYOUT_PX} px"));
        }
        if self.padding.values().iter().any(|v| !ok(*v, false)) {
            return Err(format!("auto layout padding must be between 0 and {MAX_LAYOUT_PX} px"));
        }
        if let Some(g) = &self.grid {
            if !ok(g.column_gap, false) || !ok(g.row_gap, false) {
                return Err(format!("grid gaps must be between 0 and {MAX_LAYOUT_PX} px"));
            }
            if g.columns.len() > MAX_GRID_TRACKS || g.rows.len() > MAX_GRID_TRACKS {
                return Err(format!("a grid has at most {MAX_GRID_TRACKS} columns and rows"));
            }
            for t in g.columns.iter().chain(&g.rows) {
                let v = match t {
                    GridTrack::Fixed { size } => *size,
                    GridTrack::Fr { fr } => *fr,
                    GridTrack::Hug => 0.0,
                };
                if !ok(v, false) {
                    return Err("grid track sizes must be finite and non-negative".into());
                }
            }
        }
        Ok(())
    }
}

/// A grid placement on one axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct GridLine {
    /// 0-based first track; omitted = placed automatically.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub start: Option<u32>,
    /// Tracks spanned (≥ 1).
    #[serde(default = "one")]
    pub span: u32,
}

fn one() -> u32 {
    1
}

impl Default for GridLine {
    fn default() -> Self {
        GridLine { start: None, span: 1 }
    }
}

/// How a layer sizes itself and sits in its parent's auto layout. Absent = fixed size, in the
/// flow, no limits.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LayoutItem {
    /// Horizontal resizing. For text, Hug/Fixed follow `text.resize` (auto width = hug).
    #[serde(default)]
    pub sizing_h: Sizing,
    /// Vertical resizing. For text, Hug/Fixed follow `text.resize` (auto width/height = hug).
    #[serde(default)]
    pub sizing_v: Sizing,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub min_w: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub max_w: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub min_h: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub max_h: Option<f64>,
    /// Ignores the parent's auto layout and keeps its own position (Figma's "absolute
    /// position"); it then follows its constraints.
    #[serde(default)]
    pub absolute: bool,
    /// Overrides the parent's cross-axis alignment for this layer (vertical alignment in a grid
    /// cell).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub align_self: Option<CrossAlign>,
    /// Horizontal alignment in a grid cell.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub justify_self: Option<CrossAlign>,
    /// Grid column placement.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub grid_column: Option<GridLine>,
    /// Grid row placement.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub grid_row: Option<GridLine>,
}

impl LayoutItem {
    pub fn is_default(&self) -> bool {
        *self == LayoutItem::default()
    }

    pub fn validate(&self) -> Result<(), String> {
        for v in [self.min_w, self.max_w, self.min_h, self.max_h].into_iter().flatten() {
            if !(v.is_finite() && (0.0..=MAX_LAYOUT_PX).contains(&v)) {
                return Err(format!("min/max sizes must be between 0 and {MAX_LAYOUT_PX} px"));
            }
        }
        for (lo, hi, axis) in [(self.min_w, self.max_w, "width"), (self.min_h, self.max_h, "height")] {
            if let (Some(lo), Some(hi)) = (lo, hi)
                && lo > hi
            {
                return Err(format!("min {axis} is larger than max {axis}"));
            }
        }
        for g in [self.grid_column, self.grid_row].into_iter().flatten() {
            if g.span == 0 || g.span as usize > MAX_GRID_TRACKS {
                return Err(format!("grid spans must be between 1 and {MAX_GRID_TRACKS}"));
            }
            if g.start.is_some_and(|s| s as usize >= MAX_GRID_TRACKS) {
                return Err(format!("grid placements must be below track {MAX_GRID_TRACKS}"));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_shapes() {
        let al = AutoLayout {
            mode: LayoutMode::Vertical,
            gap: 8.0,
            padding: Padding::symmetric(12.0, 16.0),
            main_align: MainAlign::SpaceBetween,
            grid: Some(GridTracks {
                columns: vec![GridTrack::Fr { fr: 1.0 }, GridTrack::Fixed { size: 80.0 }, GridTrack::Hug],
                ..Default::default()
            }),
            ..Default::default()
        };
        let v = serde_json::to_value(&al).unwrap();
        assert_eq!(v["mode"], "vertical");
        assert_eq!(v["mainAlign"], "spaceBetween");
        assert_eq!(v["padding"]["left"], 16.0);
        assert_eq!(v["grid"]["columns"][0], serde_json::json!({"kind": "fr", "fr": 1.0}));
        assert_eq!(v["grid"]["columns"][2], serde_json::json!({"kind": "hug"}));
        assert_eq!(serde_json::from_value::<AutoLayout>(v).unwrap(), al);
        // Hand-written JSON may omit everything but the mode.
        let min: AutoLayout = serde_json::from_value(serde_json::json!({"mode": "horizontal"})).unwrap();
        assert_eq!(min, AutoLayout::default());
        let item: LayoutItem = serde_json::from_value(serde_json::json!({"sizingH": "fill"})).unwrap();
        assert_eq!(item.sizing_h, Sizing::Fill);
        assert_eq!(item.sizing_v, Sizing::Fixed);
        assert!(serde_json::to_value(LayoutItem::default()).unwrap().as_object().unwrap().len() == 3);
    }

    #[test]
    fn validation() {
        let mut al = AutoLayout { gap: -20.0, ..Default::default() };
        assert!(al.validate().is_ok());
        al.padding.left = -1.0;
        assert!(al.validate().is_err());
        al.padding.left = 0.0;
        al.gap = f64::NAN;
        assert!(al.validate().is_err());
        al.gap = 0.0;
        al.grid = Some(GridTracks { columns: vec![GridTrack::Fr { fr: -1.0 }], ..Default::default() });
        assert!(al.validate().is_err());
        let mut item = LayoutItem { min_w: Some(10.0), ..Default::default() };
        assert!(item.validate().is_ok());
        item.grid_row = Some(GridLine { start: Some(0), span: 0 });
        assert!(item.validate().is_err());
    }
}
