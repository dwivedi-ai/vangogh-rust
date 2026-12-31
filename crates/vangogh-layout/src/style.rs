//! Input types: the per-node [`LayoutStyle`] and the container [`AutoLayout`] settings.
//!
//! All lengths are CSS pixels as `f64`. Inputs are expected to be finite; the tree sanitizes
//! non-finite values to `0.0` (and negative sizes, gaps of tracks, spans, … where a negative value
//! has no meaning) when a style is inserted, so the solver never sees NaN.

/// A value per axis. `x` is the horizontal axis (width), `y` the vertical axis (height).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Axes<T> {
    /// Horizontal axis (width / left–right).
    pub x: T,
    /// Vertical axis (height / top–bottom).
    pub y: T,
}

impl<T> Axes<T> {
    /// Both axes.
    pub const fn new(x: T, y: T) -> Self {
        Self { x, y }
    }

    /// The value for `axis`.
    pub fn get(&self, axis: Axis) -> &T {
        match axis {
            Axis::X => &self.x,
            Axis::Y => &self.y,
        }
    }

    /// Mutable access to the value for `axis`.
    pub fn get_mut(&mut self, axis: Axis) -> &mut T {
        match axis {
            Axis::X => &mut self.x,
            Axis::Y => &mut self.y,
        }
    }
}

impl<T: Copy> Axes<T> {
    /// The same value on both axes.
    pub const fn splat(v: T) -> Self {
        Self { x: v, y: v }
    }

    /// The value for `axis` (copied).
    pub fn on(&self, axis: Axis) -> T {
        *self.get(axis)
    }
}

/// An axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Axis {
    /// Horizontal.
    X,
    /// Vertical.
    Y,
}

impl Axis {
    /// The other axis.
    pub const fn cross(self) -> Axis {
        match self {
            Axis::X => Axis::Y,
            Axis::Y => Axis::X,
        }
    }
}

/// A value per side (top, right, bottom, left — CSS order).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Sides<T> {
    /// Top side.
    pub top: T,
    /// Right side.
    pub right: T,
    /// Bottom side.
    pub bottom: T,
    /// Left side.
    pub left: T,
}

impl<T: Copy> Sides<T> {
    /// The same value on every side.
    pub const fn all(v: T) -> Self {
        Self { top: v, right: v, bottom: v, left: v }
    }

    /// `vertical` on top/bottom, `horizontal` on left/right (CSS two-value shorthand).
    pub const fn symmetric(vertical: T, horizontal: T) -> Self {
        Self { top: vertical, right: horizontal, bottom: vertical, left: horizontal }
    }

    /// The start side of `axis` (left for X, top for Y).
    pub fn start(&self, axis: Axis) -> T {
        match axis {
            Axis::X => self.left,
            Axis::Y => self.top,
        }
    }

    /// The end side of `axis` (right for X, bottom for Y).
    pub fn end(&self, axis: Axis) -> T {
        match axis {
            Axis::X => self.right,
            Axis::Y => self.bottom,
        }
    }
}

impl Sides<f64> {
    /// `start + end` along `axis`.
    pub fn sum(&self, axis: Axis) -> f64 {
        self.start(axis) + self.end(axis)
    }

    /// The sides as a container with direction `dir` sees them, start first: under RTL `left`
    /// holds the right side (the inline start) and `right` the left side.
    pub(crate) fn start_first(self, dir: Direction) -> Sides<f64> {
        match dir {
            Direction::Ltr => self,
            Direction::Rtl => Sides { top: self.top, right: self.left, bottom: self.bottom, left: self.right },
        }
    }

    pub(crate) fn add(&self, o: &Sides<f64>) -> Sides<f64> {
        Sides {
            top: self.top + o.top,
            right: self.right + o.right,
            bottom: self.bottom + o.bottom,
            left: self.left + o.left,
        }
    }
}

/// A 2D size.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Size {
    /// Width.
    pub width: f64,
    /// Height.
    pub height: f64,
}

impl Size {
    /// A size.
    pub const fn new(width: f64, height: f64) -> Self {
        Self { width, height }
    }

    /// The extent along `axis`.
    pub fn on(&self, axis: Axis) -> f64 {
        match axis {
            Axis::X => self.width,
            Axis::Y => self.height,
        }
    }
}

/// A 2D point.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Point {
    /// Horizontal coordinate.
    pub x: f64,
    /// Vertical coordinate.
    pub y: f64,
}

impl Point {
    /// A point.
    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }

    /// The coordinate along `axis`.
    pub fn on(&self, axis: Axis) -> f64 {
        match axis {
            Axis::X => self.x,
            Axis::Y => self.y,
        }
    }
}

/// How a node is sized along one axis (Figma's "resizing" setting).
///
/// This single per-axis setting covers both docs/07's `AutoLayout.sizing` (a container's own
/// Fixed | Hug) and `LayoutChild.sizing` (Fixed | Hug | Fill): Figma stores one value per axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Sizing {
    /// Keep the stored size ([`LayoutStyle::size`]).
    #[default]
    Fixed,
    /// Size to content: an auto-layout container hugs its children (plus padding); a node with a
    /// [`crate::Measure`] (text) uses its measured size. On any other node Hug behaves like Fixed.
    Hug,
    /// Take a share of the parent's free main-axis space (`flex: 1 1 0`) or stretch on the cross
    /// axis (`align-self: stretch`); in a grid, stretch to the grid area. Only meaningful for
    /// children of auto-layout containers; elsewhere it behaves like Fixed. On an axis where the
    /// parent hugs (an invalid combination that Figma's UI prevents), main-axis Fill behaves like
    /// Hug.
    Fill,
}

/// Auto-layout direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LayoutMode {
    /// Children flow left to right (`flex-direction: row`).
    #[default]
    Horizontal,
    /// Children flow top to bottom (`flex-direction: column`).
    Vertical,
    /// Two-dimensional grid ([`AutoLayout::grid`]).
    Grid,
}

/// Inline direction of a container (CSS `direction`): which horizontal edge its flow starts at.
///
/// Only auto-layout containers use it, for the children they place (a horizontal stack's flow,
/// a vertical stack's and a grid's horizontal alignment, a grid's column order). `Inherit` is not
/// a value here: the caller resolves it (the node's own setting, else its nearest ancestor's, else
/// [`Direction::Ltr`]) and passes every node its resolved direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Direction {
    /// Left to right (`direction: ltr`).
    #[default]
    Ltr,
    /// Right to left (`direction: rtl`): the container lays its children out as the mirror image
    /// of the same container in LTR with its left and right padding (and the children's left
    /// and right margins) swapped.
    Rtl,
}

/// Spacing between items along the main axis.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Gap {
    /// A fixed gap in px. May be negative (items overlap), which CSS `gap` cannot express.
    Fixed(f64),
    /// "Auto": free space is distributed between items (`justify-content: space-between`).
    /// The minimum gap is 0 (used for wrapping).
    #[default]
    Auto,
}

impl Gap {
    /// The minimum spacing (`Auto` → 0).
    pub fn min(self) -> f64 {
        match self {
            Gap::Fixed(g) => g,
            Gap::Auto => 0.0,
        }
    }
}

/// Main-axis distribution (`justify-content`). Also used for `wrap_content_align`
/// (`align-content`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MainAlign {
    /// Pack at the start.
    #[default]
    Start,
    /// Center (overflows equally on both sides when content is larger).
    Center,
    /// Pack at the end.
    End,
    /// Distribute free space between items. With one item or no free space it acts as `Start`.
    SpaceBetween,
}

/// Cross-axis alignment of an item (`align-items` / `align-self`; `justify-self` in grids).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Align {
    /// Start edge.
    #[default]
    Start,
    /// Centered.
    Center,
    /// End edge.
    End,
    /// First baselines aligned. Only horizontal flex layouts align baselines; everywhere else
    /// this acts as `Start`. Items without a baseline use their bottom border edge (CSS
    /// synthesized baseline).
    Baseline,
}

/// A grid track size.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Track {
    /// Fixed size in px (CSS `<length>`).
    Fixed(f64),
    /// A share of the leftover space (CSS `minmax(0, <n>fr)`). With an indefinite container size
    /// the fraction is sized to fit the items' content (CSS § 11.7.1).
    Fr(f64),
    /// Size to the largest item in the track (CSS `max-content`).
    Hug,
}

/// Grid tracks and gaps for [`LayoutMode::Grid`]. Implicit tracks (created by placements or
/// auto-flow beyond the defined ones) are [`Track::Hug`].
#[derive(Debug, Clone, PartialEq, Default)]
pub struct GridTracks {
    /// Column tracks, left to right.
    pub columns: Vec<Track>,
    /// Row tracks, top to bottom.
    pub rows: Vec<Track>,
    /// Gap between columns (px, ≥ 0).
    pub column_gap: f64,
    /// Gap between rows (px, ≥ 0).
    pub row_gap: f64,
}

/// Placement on one grid axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GridLine {
    /// 0-based start track, or `None` for auto-flow.
    pub start: Option<u32>,
    /// Number of tracks spanned (≥ 1).
    pub span: u32,
}

impl Default for GridLine {
    fn default() -> Self {
        Self { start: None, span: 1 }
    }
}

/// Where a child sits in a grid. The default is auto-flow with span 1 on both axes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct GridPlacement {
    /// Column placement.
    pub column: GridLine,
    /// Row placement.
    pub row: GridLine,
}

/// How a child follows its parent frame when the frame's size changes (per axis).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Constraint {
    /// Left / Top: keep the distance to the start edge.
    #[default]
    Min,
    /// Right / Bottom: keep the distance to the end edge.
    Max,
    /// Left & Right / Top & Bottom: keep both distances (the child stretches).
    MinMax,
    /// Keep the offset of the child's center from the parent's center.
    Center,
    /// Position and size scale with the parent.
    Scale,
}

/// Where a stroke sits relative to the node's bounds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StrokeAlign {
    /// Entirely inside the bounds.
    #[default]
    Inside,
    /// Half inside, half outside.
    Center,
    /// Entirely outside the bounds.
    Outside,
}

/// A node's stroke, as far as layout cares (only used when the parent / the node itself has
/// [`AutoLayout::strokes_in_layout`]).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Stroke {
    /// Per-side widths (Figma's per-side strokes; use [`Sides::all`] for a uniform stroke).
    pub widths: Sides<f64>,
    /// Alignment.
    pub align: StrokeAlign,
}

impl Stroke {
    /// The part of the stroke inside the bounds, per side.
    pub fn inside(&self) -> Sides<f64> {
        let f = match self.align {
            StrokeAlign::Inside => 1.0,
            StrokeAlign::Center => 0.5,
            StrokeAlign::Outside => 0.0,
        };
        scale_sides(&self.widths, f)
    }

    /// The part of the stroke outside the bounds, per side.
    pub fn outside(&self) -> Sides<f64> {
        let f = match self.align {
            StrokeAlign::Inside => 0.0,
            StrokeAlign::Center => 0.5,
            StrokeAlign::Outside => 1.0,
        };
        scale_sides(&self.widths, f)
    }
}

fn scale_sides(s: &Sides<f64>, f: f64) -> Sides<f64> {
    Sides { top: s.top * f, right: s.right * f, bottom: s.bottom * f, left: s.left * f }
}

/// Auto-layout settings of a container (docs/07 `AutoLayout`).
///
/// The container's own sizing (Fixed | Hug per axis) is [`LayoutStyle::sizing`].
#[derive(Debug, Clone, PartialEq, Default)]
pub struct AutoLayout {
    /// Direction or grid.
    pub mode: LayoutMode,
    /// Flow children into multiple lines (flex modes only).
    pub wrap: bool,
    /// Main-axis gap. `Auto` = space-between.
    pub gap: Gap,
    /// Gap between wrapped lines (px, ≥ 0; CSS `row-gap` for horizontal wrap).
    pub cross_gap: f64,
    /// Padding inside the frame.
    pub padding: Sides<f64>,
    /// Main-axis distribution. In grids: the default horizontal alignment of items in their
    /// cells (`justify-items`; `SpaceBetween` → start).
    pub main_align: MainAlign,
    /// Default cross-axis alignment of children. In grids: the default vertical alignment of
    /// items in their cells (`align-items`; `Baseline` → start).
    pub cross_align: Align,
    /// Alignment of wrapped lines inside the container (`align-content`).
    pub wrap_content_align: MainAlign,
    /// When true, the container's own stroke (its inside part) insets the content like a CSS
    /// `border` with `box-sizing: border-box`, and each in-flow child's stroke (its outside part)
    /// takes space like a CSS `margin`. When false, strokes are paint-only (CSS `outline`).
    pub strokes_in_layout: bool,
    /// Canvas stacking: first child on top. Affects paint order only
    /// ([`crate::LayoutTree::paint_order`]); never positions.
    pub reverse_z: bool,
    /// Tracks for [`LayoutMode::Grid`] (ignored by flex modes).
    pub grid: GridTracks,
}

/// Everything layout needs to know about one node.
#[derive(Debug, Clone, PartialEq)]
pub struct LayoutStyle {
    /// Hidden nodes take no space in their parent's layout. They keep their stored position and
    /// are still laid out internally (so they are ready when shown).
    pub visible: bool,
    /// Stored position relative to the parent's top-left. Used by non-auto-layout parents and for
    /// absolute children (through [`LayoutStyle::constraints`]); ignored by auto-layout flow.
    pub position: Point,
    /// Stored size: the size of Fixed axes, and the reference size for constraints (both of this
    /// node as a child and of this node as the frame its children are constrained to).
    pub size: Size,
    /// Per-axis sizing (Fixed / Hug / Fill).
    pub sizing: Axes<Sizing>,
    /// Minimum size per axis (CSS `min-width` / `min-height`; wins over max).
    pub min: Axes<Option<f64>>,
    /// Maximum size per axis.
    pub max: Axes<Option<f64>>,
    /// Ignore the parent's auto-layout flow and position by constraints relative to the parent
    /// frame (`position: absolute`).
    pub absolute: bool,
    /// Constraints used when this node is positioned against its parent frame (absolute children,
    /// and all children of non-auto-layout frames).
    pub constraints: Axes<Constraint>,
    /// Cross-axis alignment override in flex layouts; vertical in-cell alignment in grids.
    pub align_self: Option<Align>,
    /// Horizontal in-cell alignment in grids (CSS `justify-self`). Ignored by flex layouts.
    pub justify_self: Option<Align>,
    /// Grid placement (used when the parent is a grid).
    pub grid: GridPlacement,
    /// Stroke widths (matter only with `strokes_in_layout`).
    pub stroke: Stroke,
    /// `Some` makes this node an auto-layout container.
    pub layout: Option<AutoLayout>,
    /// Resolved inline direction (see [`Direction`]); only matters for auto-layout containers.
    pub direction: Direction,
}

impl Default for LayoutStyle {
    fn default() -> Self {
        Self {
            visible: true,
            position: Point::default(),
            size: Size::default(),
            sizing: Axes::splat(Sizing::Fixed),
            min: Axes::splat(None),
            max: Axes::splat(None),
            absolute: false,
            constraints: Axes::splat(Constraint::Min),
            align_self: None,
            justify_self: None,
            grid: GridPlacement::default(),
            stroke: Stroke::default(),
            layout: None,
            direction: Direction::Ltr,
        }
    }
}

impl LayoutStyle {
    /// A fixed-size node.
    pub fn fixed(width: f64, height: f64) -> Self {
        Self { size: Size::new(width, height), ..Self::default() }
    }

    /// Clamp `v` by this node's min/max on `axis` (min wins over max, like CSS), floored at 0.
    pub fn clamp(&self, axis: Axis, v: f64) -> f64 {
        let mut v = v;
        if let Some(mx) = self.max.on(axis) {
            v = v.min(mx);
        }
        if let Some(mn) = self.min.on(axis) {
            v = v.max(mn);
        }
        v.max(0.0)
    }

    /// Replace non-finite numbers by 0, and clamp values that must not be negative.
    pub(crate) fn sanitize(&mut self) {
        fn f(v: &mut f64) {
            if !v.is_finite() {
                *v = 0.0;
            }
        }
        fn nn(v: &mut f64) {
            if !v.is_finite() || *v < 0.0 {
                *v = 0.0;
            }
        }
        fn opt(v: &mut Option<f64>) {
            if let Some(x) = v {
                if !x.is_finite() {
                    *v = None;
                } else if *x < 0.0 {
                    *x = 0.0;
                }
            }
        }
        fn sides(s: &mut Sides<f64>) {
            nn(&mut s.top);
            nn(&mut s.right);
            nn(&mut s.bottom);
            nn(&mut s.left);
        }
        f(&mut self.position.x);
        f(&mut self.position.y);
        nn(&mut self.size.width);
        nn(&mut self.size.height);
        opt(&mut self.min.x);
        opt(&mut self.min.y);
        opt(&mut self.max.x);
        opt(&mut self.max.y);
        sides(&mut self.stroke.widths);
        self.grid.column.span = self.grid.column.span.max(1);
        self.grid.row.span = self.grid.row.span.max(1);
        if let Some(al) = &mut self.layout {
            if let Gap::Fixed(g) = &mut al.gap {
                f(g);
            }
            nn(&mut al.cross_gap);
            sides(&mut al.padding);
            nn(&mut al.grid.column_gap);
            nn(&mut al.grid.row_gap);
            for t in al.grid.columns.iter_mut().chain(al.grid.rows.iter_mut()) {
                match t {
                    Track::Fixed(v) | Track::Fr(v) => nn(v),
                    Track::Hug => {}
                }
            }
        }
    }
}
