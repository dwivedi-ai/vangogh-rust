//! What lowering needs beyond the document, supplied by the caller: how layers are laid out and
//! how text measures.
//!
//! The design system — variables bound to properties (tokens), semantics, components and
//! instances, content direction — lowering reads from the document itself (`vangogh_schema` D27–D31),
//! so every caller gets it. The [`Provider`] is the layout engine's view: [`DocProvider`] maps the
//! document's auto layout as vanGogh's layout pass does; `&()` / [`NoProvider`] lower stored geometry
//! (no auto layout); tests implement it to set layouts and measures per node.

use vangogh_geometry::Affine;
use vangogh_layout::{
    Axes, LayoutStyle, Measure, Point, Sides, Size, Sizing, Stroke, StrokeAlign as LayoutStrokeAlign,
};
use vangogh_schema::{Node, NodeKind, StrokeAlign, TextResize};

/// A node property a variable may be bound to. [`Prop::path`] is the document property path
/// `boundVariables` keys it by (and `variable.bind` takes).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Prop {
    /// The color of solid fill `i` (index into `fills`).
    Fill(usize),
    /// The color of solid stroke `i`.
    Stroke(usize),
    /// The color of shadow effect `i`.
    EffectColor(usize),
    Width,
    Height,
    CornerRadius,
    Opacity,
    StrokeWeight,
    FontSize,
    LineHeight,
    LetterSpacing,
    /// Auto-layout main-axis gap.
    Gap,
    /// Auto-layout gap between wrapped lines.
    CrossGap,
    /// Auto-layout padding on one side.
    Padding(Side),
    /// Grid column gap.
    GridColumnGap,
    /// Grid row gap.
    GridRowGap,
}

/// A side of a box.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Side {
    Top,
    Right,
    Bottom,
    Left,
}

impl Prop {
    /// The document property path, e.g. `fills.0.color`, `text.fontSize`, `autoLayout.padding.top`.
    pub fn path(&self) -> String {
        match self {
            Prop::Fill(i) => format!("fills.{i}.color"),
            Prop::Stroke(i) => format!("strokes.{i}.color"),
            Prop::EffectColor(i) => format!("effects.{i}.color"),
            Prop::Width => "size.w".into(),
            Prop::Height => "size.h".into(),
            Prop::CornerRadius => "cornerRadius".into(),
            Prop::Opacity => "opacity".into(),
            Prop::StrokeWeight => "strokeWeight".into(),
            Prop::FontSize => "text.fontSize".into(),
            Prop::LineHeight => "text.lineHeight".into(),
            Prop::LetterSpacing => "text.letterSpacing".into(),
            Prop::Gap => "autoLayout.gap".into(),
            Prop::CrossGap => "autoLayout.crossGap".into(),
            Prop::Padding(s) => format!(
                "autoLayout.padding.{}",
                match s {
                    Side::Top => "top",
                    Side::Right => "right",
                    Side::Bottom => "bottom",
                    Side::Left => "left",
                }
            ),
            Prop::GridColumnGap => "autoLayout.grid.columnGap".into(),
            Prop::GridRowGap => "autoLayout.grid.rowGap".into(),
        }
    }

    /// The path of the same value in a style linked to the layer (`style.paints.0.color`,
    /// `style.text.fontSize`): fills and strokes come from a fill style, type from a text style,
    /// shadows from an effect style.
    pub(crate) fn style_path(&self) -> Option<String> {
        Some(match self {
            Prop::Fill(i) | Prop::Stroke(i) => format!("style.paints.{i}.color"),
            Prop::EffectColor(i) => format!("style.effects.{i}.color"),
            Prop::FontSize => "style.text.fontSize".into(),
            Prop::LineHeight => "style.text.lineHeight".into(),
            Prop::LetterSpacing => "style.text.letterSpacing".into(),
            _ => return None,
        })
    }
}

/// What lowering needs beyond the document. All methods default to "none".
pub trait Provider {
    /// The node's layout style: auto layout (containers) plus its own sizing / constraints /
    /// placement as a child. `None` → [`stored_style`] (position from the transform, fixed size,
    /// text sizing from its resize mode, no auto layout). Implementations should start from
    /// [`stored_style`] and override what the node sets, so positions and sizes stay in sync.
    fn layout(&self, node: &Node) -> Option<LayoutStyle> {
        let _ = node;
        None
    }

    /// Intrinsic size (and baselines) of a text node for hugging. `None` → its stored size.
    fn measure(&self, node: &Node) -> Option<Measure> {
        let _ = node;
        None
    }

    /// How many lines a text node shows in its box, truncation included, as vanGogh draws it.
    /// `None` → counted from its line height (exact only for lines that don't wrap).
    fn lines(&self, node: &Node) -> Option<usize> {
        let _ = node;
        None
    }
}

/// Provides nothing: lowering uses stored geometry and raw values.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoProvider;

impl Provider for NoProvider {}
impl Provider for () {}

/// The document model's own layout properties — auto layout (stacks and grids in code), sizing
/// (hug/fill), min/max, constraints, absolute position, self alignment, grid placement, strokes in
/// layout — as vanGogh's layout pass reads them (`vangogh_doc::layout::layout_style`), and text measured
/// like the pass measures it. Position and size stay [`stored_style`]'s (rotation is lowered
/// separately; lowering resolves the content direction itself).
#[derive(Debug, Clone, Copy, Default)]
pub struct DocProvider;

impl Provider for DocProvider {
    fn layout(&self, node: &Node) -> Option<LayoutStyle> {
        let doc = vangogh_doc::layout::layout_style(node);
        Some(LayoutStyle {
            sizing: doc.sizing,
            min: doc.min,
            max: doc.max,
            absolute: doc.absolute,
            constraints: doc.constraints,
            align_self: doc.align_self,
            justify_self: doc.justify_self,
            grid: doc.grid,
            stroke: doc.stroke,
            layout: doc.layout,
            ..stored_style(node)
        })
    }
    fn measure(&self, node: &Node) -> Option<Measure> {
        vangogh_doc::layout::text_measure_of(node)
    }
    fn lines(&self, node: &Node) -> Option<usize> {
        vangogh_doc::layout::text_lines_of(node)
    }
}

/// The layout style the stored document implies: position = the transform's translation, size =
/// the stored size (Fixed), constraints Left/Top, no auto layout. Text hugs per its resize mode
/// (auto width → both axes, auto height → height). The stroke (for strokes-in-layout) is the
/// visible stroke's weight and alignment.
pub fn stored_style(node: &Node) -> LayoutStyle {
    let t: Affine = node.transform;
    let sizing = match node.text.as_ref().map(|t| t.resize) {
        Some(TextResize::AutoWidth) => Axes::splat(Sizing::Hug),
        Some(TextResize::AutoHeight) => Axes::new(Sizing::Fixed, Sizing::Hug),
        _ => Axes::splat(Sizing::Fixed),
    };
    let has_stroke = node.stroke_weight > 0.0 && node.strokes.iter().any(|p| p.visible());
    let align = node.stroke_style.as_ref().and_then(|s| s.align).unwrap_or(match node.kind {
        NodeKind::Line | NodeKind::Vector => StrokeAlign::Center,
        _ => StrokeAlign::Inside,
    });
    LayoutStyle {
        visible: node.visible,
        position: Point::new(t.e, t.f),
        size: Size::new(node.size.w, node.size.h),
        sizing,
        stroke: Stroke {
            widths: Sides::all(if has_stroke { node.stroke_weight } else { 0.0 }),
            align: match align {
                StrokeAlign::Inside => LayoutStrokeAlign::Inside,
                StrokeAlign::Center => LayoutStrokeAlign::Center,
                StrokeAlign::Outside => LayoutStrokeAlign::Outside,
            },
        },
        ..LayoutStyle::default()
    }
}
