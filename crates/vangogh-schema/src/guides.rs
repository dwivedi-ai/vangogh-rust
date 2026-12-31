//! Guides and layout grids (P4.5a, P4.5b; Figma's rulers' guides and "layout guides").
//!
//! A guide is a line a page or a frame keeps: vertical (`x`) or horizontal (`y`), at an offset
//! from the page's origin or the frame's top-left. Layout grids are a frame's columns, rows or
//! uniform grid, drawn over it and snapped to; they don't place anything (that is auto layout).

use crate::paint::Color;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// Most guides a page or frame keeps.
pub const MAX_GUIDES: usize = 1_000;
/// Most layout grids on a frame.
pub const MAX_LAYOUT_GRIDS: usize = 16;
/// Largest guide offset or grid size (px).
pub const MAX_GUIDE_PX: f64 = 1_000_000.0;

/// Which way a guide runs: `x` = a vertical line at x = offset; `y` = a horizontal one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum GuideAxis {
    X,
    Y,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Guide {
    pub axis: GuideAxis,
    /// From the page's origin, or the frame's top-left (px).
    pub offset: f64,
}

/// What a layout grid draws (Figma: Grid, Columns, Rows).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum GridPattern {
    /// Uniform squares of `size`.
    Grid,
    Columns,
    Rows,
}

/// Where columns or rows sit: across the frame (stretch) or as fixed-size tracks at the start
/// (left/top), centre or end (right/bottom).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum GridAlign {
    #[default]
    Stretch,
    Start,
    Center,
    End,
}

/// One layout grid of a frame.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LayoutGrid {
    pub pattern: GridPattern,
    /// Columns or rows: how many (`None` = Figma's Auto: as many as fit). Unused by `grid`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub count: Option<u32>,
    #[serde(default)]
    pub align: GridAlign,
    /// A column's width or row's height (fixed alignments and Auto), or the grid's square size.
    #[serde(default = "ten")]
    pub size: f64,
    /// Space between columns or rows.
    #[serde(default)]
    pub gutter: f64,
    /// Margin from the frame's edges (stretch), or the offset from the aligned edge (start/end).
    #[serde(default)]
    pub margin: f64,
    /// Figma's default: red at 10%.
    #[serde(default = "grid_red")]
    pub color: Color,
    #[serde(default = "yes")]
    pub visible: bool,
}

fn ten() -> f64 {
    10.0
}
fn yes() -> bool {
    true
}
fn grid_red() -> Color {
    Color::rgba(1.0, 0.0, 0.0, 0.1)
}

impl Guide {
    pub fn is_valid(&self) -> bool {
        self.offset.is_finite() && self.offset.abs() <= MAX_GUIDE_PX
    }
}

impl LayoutGrid {
    /// Figma's defaults for a new layout grid of `pattern` (a 10 px uniform grid; 5 stretched
    /// columns or rows with a 20 px gutter and margin).
    pub fn new(pattern: GridPattern) -> LayoutGrid {
        let lines = pattern != GridPattern::Grid;
        LayoutGrid {
            pattern,
            count: lines.then_some(5),
            align: GridAlign::Stretch,
            size: if lines { 64.0 } else { 10.0 },
            gutter: if lines { 20.0 } else { 0.0 },
            margin: if lines { 20.0 } else { 0.0 },
            color: grid_red(),
            visible: true,
        }
    }

    pub fn problem(&self) -> Option<String> {
        let px = |v: f64| v.is_finite() && (0.0..=MAX_GUIDE_PX).contains(&v);
        if !px(self.gutter) || !px(self.margin) {
            return Some("a layout grid's gutter and margin are 0 or more px".into());
        }
        if !(px(self.size) && self.size >= 1.0) {
            return Some("a layout grid's size is at least 1 px".into());
        }
        if self.count.is_some_and(|c| !(1..=1000).contains(&c)) {
            return Some("a layout grid has 1–1000 columns or rows".into());
        }
        if !self.color.is_valid() {
            return Some("layout grid colour channels must be between 0 and 1".into());
        }
        None
    }

    /// The bands (start, length) the grid's columns or rows cover across a frame side of
    /// `extent` px; a uniform grid's are its squares' edges as zero-length bands every `size`.
    /// Mirrors `gridBands` in the web's `canvas/LayoutGrids.tsx` (shared fixture `guides.json`).
    pub fn bands(&self, extent: f64) -> Vec<(f64, f64)> {
        if self.pattern == GridPattern::Grid {
            let n = (extent / self.size).floor().min(10_000.0) as usize;
            return (0..=n).map(|i| (i as f64 * self.size, 0.0)).collect();
        }
        let (g, m) = (self.gutter, self.margin);
        match self.align {
            GridAlign::Stretch => {
                let room = extent - 2.0 * m;
                let count = match self.count {
                    Some(c) => c as f64,
                    // Auto: as many tracks of `size` as fit.
                    None => ((room + g) / (self.size + g)).floor().max(1.0),
                };
                let w = ((room - g * (count - 1.0)) / count).max(0.0);
                (0..count as usize).map(|i| (m + i as f64 * (w + g), w)).collect()
            }
            align => {
                let w = self.size;
                let count = match self.count {
                    Some(c) => c as f64,
                    None => ((extent - m + g) / (w + g)).floor().max(1.0),
                };
                let total = count * w + (count - 1.0) * g;
                let start = match align {
                    GridAlign::Start => m,
                    GridAlign::End => extent - m - total,
                    _ => (extent - total) / 2.0,
                };
                (0..count as usize).map(|i| (start + i as f64 * (w + g), w)).collect()
            }
        }
    }
}

/// Layout grids as markup text (what `get_outline` shows and `markup.apply` reads), comma-separated:
/// `columns 12 stretch gutter 20 margin 20`, `rows auto start size 48 gutter 8 margin 0`,
/// `grid 8`; then the colour (`#FF00001A`) if not the default and `hidden` if hidden.
pub fn grids_css(grids: &[LayoutGrid]) -> String {
    let num = |v: f64| {
        let r = (v * 100.0).round() / 100.0;
        if r.fract() == 0.0 { format!("{}", r as i64) } else { format!("{r}") }
    };
    grids
        .iter()
        .map(|g| {
            let mut s = match g.pattern {
                GridPattern::Grid => format!("grid {}", num(g.size)),
                p => {
                    let name = if p == GridPattern::Columns { "columns" } else { "rows" };
                    let count = g.count.map_or("auto".to_string(), |c| c.to_string());
                    let align = match g.align {
                        GridAlign::Stretch => "stretch",
                        GridAlign::Start => "start",
                        GridAlign::Center => "center",
                        GridAlign::End => "end",
                    };
                    let mut s = format!("{name} {count} {align}");
                    if g.align != GridAlign::Stretch || g.count.is_none() {
                        s += &format!(" size {}", num(g.size));
                    }
                    s + &format!(" gutter {} margin {}", num(g.gutter), num(g.margin))
                }
            };
            if g.color != grid_red() {
                s += &format!(" {}", g.color.to_hex());
            }
            if !g.visible {
                s += " hidden";
            }
            s
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// Parse [`grids_css`]'s format (`""` or `"none"` = no grids).
pub fn parse_grids_css(text: &str) -> Result<Vec<LayoutGrid>, String> {
    let t = text.trim();
    if t.is_empty() || t == "none" {
        return Ok(vec![]);
    }
    t.split(',')
        .map(|part| {
            let words: Vec<&str> = part.split_whitespace().collect();
            let usage = || format!("layout grid {part:?}: use e.g. \"columns 12 stretch gutter 20 margin 20\", \"rows auto start size 48\" or \"grid 8\"");
            let pattern = match words.first().copied() {
                Some("grid") => GridPattern::Grid,
                Some("columns") => GridPattern::Columns,
                Some("rows") => GridPattern::Rows,
                _ => return Err(usage()),
            };
            let mut g = LayoutGrid::new(pattern);
            let num = |w: Option<&&str>| w.and_then(|w| w.parse::<f64>().ok()).ok_or_else(usage);
            let mut i = 1;
            if pattern == GridPattern::Grid {
                g.size = num(words.get(1))?;
                i = 2;
            }
            while i < words.len() {
                match words[i] {
                    "auto" => g.count = None,
                    "stretch" => g.align = GridAlign::Stretch,
                    "start" | "left" | "top" => g.align = GridAlign::Start,
                    "center" => g.align = GridAlign::Center,
                    "end" | "right" | "bottom" => g.align = GridAlign::End,
                    "hidden" => g.visible = false,
                    "size" | "gutter" | "margin" => {
                        let v = num(words.get(i + 1))?;
                        match words[i] {
                            "size" => g.size = v,
                            "gutter" => g.gutter = v,
                            _ => g.margin = v,
                        }
                        i += 1;
                    }
                    w if w.starts_with('#') => g.color = Color::from_hex(w).ok_or_else(usage)?,
                    w => g.count = Some(w.parse::<u32>().map_err(|_| usage())?),
                }
                i += 1;
            }
            match g.problem() {
                Some(p) => Err(p),
                None => Ok(g),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grids_round_trip_as_text() {
        let grids = vec![
            LayoutGrid { count: Some(12), ..LayoutGrid::new(GridPattern::Columns) },
            LayoutGrid {
                count: None,
                align: GridAlign::Start,
                size: 48.0,
                visible: false,
                ..LayoutGrid::new(GridPattern::Rows)
            },
            LayoutGrid { color: Color::from_hex("#0000FF33").unwrap(), ..LayoutGrid::new(GridPattern::Grid) },
        ];
        let css = grids_css(&grids);
        assert_eq!(
            css,
            "columns 12 stretch gutter 20 margin 20, rows auto start size 48 gutter 20 margin 20 hidden, grid 10 #0000FF33"
        );
        assert_eq!(parse_grids_css(&css).unwrap(), grids);
        assert!(parse_grids_css("columns twelve").is_err());
        assert!(parse_grids_css("grid 0").is_err());
        assert_eq!(parse_grids_css("none").unwrap(), vec![]);
    }

    #[test]
    fn columns_stretch_and_align() {
        let cols = LayoutGrid::new(GridPattern::Columns);
        // 5 columns over 1000 px with 20 px gutter and margin: (1000 − 40 − 80) / 5 = 176.
        let b = cols.bands(1000.0);
        assert_eq!(b.len(), 5);
        assert_eq!(b[0], (20.0, 176.0));
        assert_eq!(b[4].0, 20.0 + 4.0 * 196.0);
        let left = LayoutGrid { align: GridAlign::Start, count: Some(3), size: 100.0, ..cols };
        assert_eq!(left.bands(1000.0), vec![(20.0, 100.0), (140.0, 100.0), (260.0, 100.0)]);
        let center = LayoutGrid { align: GridAlign::Center, margin: 0.0, ..left };
        assert_eq!(center.bands(1000.0)[0].0, (1000.0 - 340.0) / 2.0);
        let uniform = LayoutGrid::new(GridPattern::Grid);
        assert_eq!(uniform.bands(25.0), vec![(0.0, 0.0), (10.0, 0.0), (20.0, 0.0)]);
        assert!(LayoutGrid { size: 0.0, ..uniform }.problem().is_some());
    }
}
