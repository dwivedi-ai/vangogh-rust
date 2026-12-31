use crate::effect::{Effect, MAX_EFFECTS};
use crate::fractional::FractionalIndex;
use crate::ids::NodeId;
use crate::paint::{Color, Paint};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use ts_rs::TS;
use vangogh_geometry::{Affine, Size};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum NodeKind {
    Document,
    Page,
    Frame,
    Group,
    Rectangle,
    Ellipse,
    Text,
    /// A straight line from its local origin to (size.w, 0); its direction comes from the transform.
    Line,
    /// A regular polygon (`polygon.pointCount` corners) stretched to fill its box.
    Polygon,
    /// A star (`polygon.pointCount` points, `polygon.innerRadius`) stretched to fill its box.
    Star,
    /// A vector network (`vector`): pen paths, flattened shapes, imported SVG paths.
    Vector,
    /// A live boolean of its children's shapes (`boolean.op`), drawn with its own paints.
    BooleanOp,
    /// A section (Figma): a named, coloured area that organizes frames and other layers on a
    /// page. Only on pages or in other sections; resizing it doesn't touch what it holds.
    Section,
    /// An export area (Figma's slice): not drawn; exporting it renders what lies inside it.
    Slice,
    /// The file's design-system definitions (D27): at most one, a child of the document root
    /// beside the pages (not a page: `Doc::pages` leaves it out). Holds variable collections,
    /// styles, and library components copied into the file (D31).
    Definitions,
    /// A variable collection (`variableCollection`); its children are its variables.
    VariableCollection,
    /// A variable (`variable`), in its collection.
    Variable,
    /// A paint, text, effect or grid style (`style`).
    Style,
    /// A main component (`component`): a frame whose layers its instances copy.
    Component,
    /// A set of variant components (`component`: the set's properties).
    ComponentSet,
    /// An instance of a component (`instance`); its layers are materialized copies (D28).
    Instance,
}

impl NodeKind {
    /// Whether a node of this kind may contain a child of kind `child`. (Rules that depend on
    /// more than kinds — one `Definitions`, no component inside a component or instance, only
    /// materialized layers in instances — are the document store's.)
    pub fn accepts_child(self, child: NodeKind) -> bool {
        use NodeKind::*;
        if child.is_definition() {
            return match self {
                Document => child == Definitions,
                Definitions => matches!(child, VariableCollection | Style),
                VariableCollection => child == Variable,
                _ => false,
            };
        }
        match self {
            Document => child == Page,
            // Library components copied into the file (D31).
            Definitions => matches!(child, Component | ComponentSet),
            VariableCollection | Variable | Style => false,
            Page | Section => !matches!(child, Document | Page),
            // Sections live only on pages and in other sections.
            Frame | Group => !matches!(child, Document | Page | Section),
            // Variants only.
            ComponentSet => child == Component,
            // No main component inside a main or an instance (Figma).
            Component | Instance => !matches!(child, Document | Page | Section | Component | ComponentSet),
            // Shapes combine; text needs glyph outlines and containers have no single outline.
            BooleanOp => matches!(child, Rectangle | Ellipse | Polygon | Star | Line | Vector | BooleanOp),
            Rectangle | Ellipse | Text | Line | Polygon | Star | Vector | Slice => false,
        }
    }

    pub fn is_container(self) -> bool {
        use NodeKind::*;
        matches!(
            self,
            Document
                | Page
                | Frame
                | Group
                | BooleanOp
                | Section
                | Definitions
                | VariableCollection
                | Component
                | ComponentSet
                | Instance
        )
    }

    /// Nodes that live on a canvas (have geometry).
    pub fn is_scene(self) -> bool {
        !matches!(self, NodeKind::Document | NodeKind::Page) && !self.is_definition()
    }

    /// Design-system definitions that aren't drawn: the `Definitions` root, collections,
    /// variables and styles. (Components are scene nodes, wherever they live.)
    pub fn is_definition(self) -> bool {
        matches!(self, NodeKind::Definitions | NodeKind::VariableCollection | NodeKind::Variable | NodeKind::Style)
    }

    /// Frames and the kinds that are frames with more to them (components, sets, instances):
    /// fills, clipping, auto layout, layout grids, guides and per-side strokes.
    pub fn is_frame_like(self) -> bool {
        matches!(self, NodeKind::Frame | NodeKind::Component | NodeKind::ComponentSet | NodeKind::Instance)
    }

    /// Top-level frames and device screens can live directly under either.
    pub fn is_screen_parent(self) -> bool {
        matches!(self, NodeKind::Page | NodeKind::Section)
    }

    /// Boxes with corners: rectangles and frame-likes (corner radius and smoothing, per-side
    /// strokes).
    pub fn is_rect_like(self) -> bool {
        self == NodeKind::Rectangle || self.is_frame_like()
    }
}

/// Device class of a screen (a top-level frame), shown in its screen header.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum Device {
    Desktop,
    Tablet,
    Phone,
    Custom,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ScreenMeta {
    pub device: Device,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub preset_id: Option<String>,
    /// The screen this one was duplicated from as a device variant.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub variant_of: Option<NodeId>,
    /// The app route it was captured from ("/pricing"): Lens screens; Interact opens the live
    /// app there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub route: Option<String>,
}

/// How a mask layer masks the layers above it in its parent (Figma's mask types).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum MaskType {
    /// The mask's opacity (fills, strokes, effects, transparency) shows the layers through.
    #[default]
    Alpha,
    /// The mask's outline: everything inside its shape shows, whatever its paint.
    Vector,
    /// The mask's brightness: white shows, black hides.
    Luminance,
}

/// How a boolean group combines its children (Figma's four operations).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum BooleanOperation {
    /// Everything any child covers.
    #[default]
    Union,
    /// The bottom child minus all the others.
    Subtract,
    /// Only where every child overlaps.
    Intersect,
    /// Where an odd number of children overlap.
    Exclude,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct BooleanData {
    pub op: BooleanOperation,
}

/// What a line or open path end looks like (Figma's start/end points).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum LineCap {
    #[default]
    None,
    /// An open arrowhead (Figma's "Line arrow").
    Arrow,
    /// A filled triangle pointing out of the path ("Triangle arrow").
    TriangleArrow,
    /// A filled triangle pointing back into the path ("Reversed triangle").
    ReversedTriangle,
    /// A filled circle ("Circle arrow").
    CircleArrow,
    /// A filled diamond ("Diamond arrow").
    DiamondArrow,
    /// A half-disc past the end ("Round").
    Round,
    /// A half-square past the end ("Square").
    Square,
}

/// An ellipse's arc (Figma's arc handles): a pie or a ring. Angles in radians from the +x axis,
/// clockwise (y points down); `inner_radius` is the hole's share of the radius (0 = solid).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ArcData {
    #[serde(default)]
    pub starting_angle: f64,
    #[serde(default = "tau")]
    pub ending_angle: f64,
    #[serde(default)]
    pub inner_radius: f64,
}

fn tau() -> f64 {
    std::f64::consts::TAU
}

impl ArcData {
    /// Whether this draws the whole ellipse (no wedge, no hole).
    pub fn is_full(&self) -> bool {
        (self.ending_angle - self.starting_angle).abs() >= std::f64::consts::TAU - 1e-9 && self.inner_radius <= 0.0
    }
}

/// How a layer's pixels combine with what is under it (Figma's layer blend modes).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum BlendMode {
    #[default]
    Normal,
    Darken,
    Multiply,
    ColorBurn,
    Lighten,
    Screen,
    ColorDodge,
    Overlay,
    SoftLight,
    HardLight,
    Difference,
    Exclusion,
    Hue,
    Saturation,
    Color,
    Luminosity,
}

/// Where a stroke sits relative to the shape's edge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum StrokeAlign {
    #[default]
    Inside,
    Center,
    Outside,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum StrokeJoin {
    #[default]
    Miter,
    Round,
    Bevel,
}

/// Ends of open strokes and of each dash.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum StrokeCap {
    #[default]
    None,
    Round,
    Square,
}

/// How strokes are drawn (Figma's stroke settings).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct StrokeStyle {
    /// None = inside for closed shapes, center for lines (which can't be anything else) and vectors.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub align: Option<StrokeAlign>,
    /// Dash and gap lengths in px (empty = solid).
    #[serde(default)]
    pub dashes: Vec<f64>,
    #[serde(default)]
    pub join: StrokeJoin,
    #[serde(default)]
    pub cap: StrokeCap,
    /// Per-side weights (rectangles and frames: Figma's individual strokes). `None` = every side
    /// is `strokeWeight`; when set, `strokeWeight` is the largest of them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub weights: Option<StrokeWeights>,
}

/// Stroke weights per side, px.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct StrokeWeights {
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
    pub left: f64,
}

impl StrokeWeights {
    pub fn max(&self) -> f64 {
        self.top.max(self.right).max(self.bottom).max(self.left)
    }
    pub fn is_uniform(&self) -> bool {
        self.top == self.right && self.right == self.bottom && self.bottom == self.left
    }
}

/// Fewest and most corners/points of a polygon or star.
/// Most paints a layer can have per list (fills, strokes).
pub const MAX_PAINTS: usize = 16;
/// Most dash/gap lengths in a stroke's dash pattern.
pub const MAX_DASHES: usize = 8;
/// Per-side weights and individual dash/gap lengths, in px.
pub const MAX_STROKE_PX: f64 = 1000.0;
/// Shortest dash pattern (sum of its lengths, px): shorter ones cost seconds per draw.
pub const MIN_DASH_PATTERN: f64 = 0.5;
pub const POLYGON_POINTS_MIN: u32 = 3;
pub const POLYGON_POINTS_MAX: u32 = 60;
/// Figma's default star ratio.
pub const STAR_INNER_RADIUS: f64 = 0.382;

/// Corners of a polygon, or points and depth of a star.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PolygonData {
    /// Corners (polygon) or points (star), 3–60.
    pub point_count: u32,
    /// Stars only: inner radius as a share of the outer one, 0–1 (default 0.382).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub inner_radius: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LineData {
    #[serde(default)]
    pub start_cap: LineCap,
    #[serde(default)]
    pub end_cap: LineCap,
}

/// File format of an export setting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum ExportFormat {
    Png,
    Jpg,
    Svg,
    /// Vector PDF (drawn by the local server's Skia renderer).
    Pdf,
}

/// One row of a layer's Export section (Figma): scale × format, plus a file-name suffix.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ExportSetting {
    /// Pixel density, e.g. 1, 2 (`@2x`), 0.5. SVG ignores it (always 1).
    pub scale: f64,
    pub format: ExportFormat,
    /// Appended to the file name, e.g. "-dark" → `Login-dark@2x.png`.
    #[serde(default)]
    pub suffix: String,
}

/// Most export settings a layer may carry.
pub const MAX_EXPORT_SETTINGS: usize = 16;

impl ExportSetting {
    pub fn validate(&self) -> Result<(), String> {
        if !(self.scale.is_finite() && self.scale >= 0.01 && self.scale <= 8.0) {
            return Err("export scale must be between 0.01 and 8".into());
        }
        if self.suffix.chars().count() > 64 || self.suffix.chars().any(|c| c.is_control() || matches!(c, '/' | '\\')) {
            return Err("export suffix must be at most 64 characters, without slashes or control characters".into());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PageData {
    /// The canvas colour the author chose. Without one the editor shows its theme's canvas: the
    /// theme is the editor's, not the document's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub background: Option<Color>,
    /// The page's guides (rulers), from its origin.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub guides: Option<Vec<crate::guides::Guide>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum TextAlign {
    Left,
    Center,
    Right,
    Justify,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum TextResize {
    AutoWidth,
    AutoHeight,
    Fixed,
}

pub use crate::text::TextData;

fn yes() -> bool {
    true
}
fn one() -> f32 {
    1.0
}

/// A node in the document tree. Kind-specific data lives in optional fields
/// (`page`, `text`, `screen`); [`Node::validate`] enforces which kinds may carry what.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Node {
    pub id: NodeId,
    pub kind: NodeKind,
    /// `None` only for the document root.
    pub parent: Option<NodeId>,
    pub index: FractionalIndex,
    pub name: String,
    #[serde(default = "yes")]
    pub visible: bool,
    #[serde(default)]
    pub locked: bool,
    /// Transform relative to the parent.
    #[serde(default)]
    pub transform: Affine,
    #[serde(default)]
    pub size: Size,
    #[serde(default = "one")]
    pub opacity: f32,
    /// Layer blend mode; `None` (omitted) = normal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub blend_mode: Option<BlendMode>,
    #[serde(default)]
    pub fills: Vec<Paint>,
    #[serde(default)]
    pub strokes: Vec<Paint>,
    #[serde(default)]
    pub stroke_weight: f64,
    /// Stroke position, dashes, joins and caps; `None` = Figma's defaults (inside for closed
    /// shapes, center for lines; solid; miter joins; no caps).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub stroke_style: Option<StrokeStyle>,
    #[serde(default)]
    pub corner_radius: f64,
    /// Corner smoothing (Figma's squircle slider, rectangles and frames): 0 = circular corners,
    /// 0.6 = iOS, 1 = fully smoothed. `None` = 0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub corner_smoothing: Option<f64>,
    /// An ellipse's arc (pie / ring). `None` = the whole ellipse.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub arc: Option<ArcData>,
    #[serde(default)]
    pub clips_content: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub page: Option<PageData>,
    /// Document-wide settings (the root only; P3.8b).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub document: Option<crate::document::DocumentData>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub text: Option<TextData>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub screen: Option<ScreenMeta>,
    /// Line ends (line nodes only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub line: Option<LineData>,
    /// Polygon and star geometry (polygon/star nodes only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub polygon: Option<PolygonData>,
    /// The operation of a boolean group (boolean nodes only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub boolean: Option<BooleanData>,
    /// Vertices, segments and regions (vector nodes only), in local pixels.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub vector: Option<crate::vector::VectorNetwork>,
    /// Shadows and blurs (the Effects section), bottom to top. `None` = none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub effects: Option<Vec<crate::effect::Effect>>,
    /// Export settings (the Export section), saved with the layer. `None` = none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub exports: Option<Vec<ExportSetting>>,
    /// This layer is a mask: it isn't drawn itself, it masks the layers above it in its parent
    /// (up to the next mask). `None` = not a mask.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub mask: Option<MaskType>,
    /// Auto layout (frames only): children are placed and sized by it. `None` = free placement.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub auto_layout: Option<crate::layout::AutoLayout>,
    /// How this layer sizes itself (Fixed / Hug / Fill per axis, min/max) and sits in its
    /// parent's auto layout (absolute, alignment, grid cell). `None` = fixed, in the flow.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub layout: Option<crate::layout::LayoutItem>,
    /// How this layer follows its parent frame when the frame is resized. `None` = left/top.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub constraints: Option<crate::layout::Constraints>,
    /// A frame's guides (rulers), from its top-left. `None` = none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub guides: Option<Vec<crate::guides::Guide>>,
    /// A frame's layout grids (columns, rows, uniform grid). `None` = none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub layout_grids: Option<Vec<crate::guides::LayoutGrid>>,
    // --- Design system (Phase 5; D27–D30). Big, rarely set blocks are boxed: they cost a
    // pointer on the layers that don't have them.
    /// A main component's or set's description, links and properties (components and sets).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub component: Option<Box<crate::component::ComponentData>>,
    /// The main component, property values and overrides (instances only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub instance: Option<Box<crate::component::InstanceData>>,
    /// On every materialized layer inside an instance: the ids of the layers it copies, from the
    /// outermost instance's main down through nested instances (Figma's `I<instance>;a;b`). What
    /// overrides are keyed by. `None` on everything else.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub instance_source: Option<Vec<NodeId>>,
    /// The component properties this layer of a main is wired to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub component_property_references: Option<Box<crate::component::ComponentPropertyReferences>>,
    /// Variables bound to this node's properties: property path (`fills.0.color`, `cornerRadius`,
    /// `autoLayout.gap`, `text.fontSize`, `style.text.fontSize` on styles…) → variable. The
    /// property holds the resolved value too (D29).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub bound_variables: Option<BTreeMap<String, NodeId>>,
    /// Styles linked to this layer's paints, text, effects or grids (Figma's `styles`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub styles: Option<Box<crate::styles::StyleRefs>>,
    /// Modes chosen on this page or layer for its subtree: collection → mode (Figma's
    /// `explicitVariableModes`). Collections not listed use the nearest ancestor's choice, then
    /// the collection's default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub explicit_variable_modes: Option<BTreeMap<NodeId, crate::variables::ModeId>>,
    /// Role, accessible name, alt text, intent, code link (docs/12 F9).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub semantics: Option<Box<crate::semantics::Semantics>>,
    /// Content direction; `None` = the parent's (left to right at the top).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub layout_direction: Option<crate::semantics::LayoutDirection>,
    /// Modes and settings (variable collections only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub variable_collection: Option<Box<crate::variables::CollectionData>>,
    /// Type, values per mode, scopes, code syntax (variables only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub variable: Option<Box<crate::variables::VariableData>>,
    /// Type and values (styles only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub style: Option<Box<crate::styles::StyleData>>,
    /// The library item this was copied from (collections, variables, styles, components and
    /// sets in `Definitions`; D31).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub library: Option<Box<crate::component::LibraryRef>>,
    /// The main component this frame was an instance of, until it was detached.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub detached_from: Option<Box<crate::component::DetachedFrom>>,
}

impl Node {
    /// A node with neutral defaults; callers set kind-specific data.
    pub fn new(
        id: NodeId,
        kind: NodeKind,
        parent: Option<NodeId>,
        index: FractionalIndex,
        name: impl Into<String>,
    ) -> Node {
        Node {
            id,
            kind,
            parent,
            index,
            name: name.into(),
            visible: true,
            locked: false,
            transform: Affine::IDENTITY,
            size: Size::default(),
            opacity: 1.0,
            fills: vec![],
            strokes: vec![],
            stroke_weight: 0.0,
            corner_radius: 0.0,
            corner_smoothing: None,
            arc: None,
            clips_content: false,
            page: if kind == NodeKind::Page { Some(PageData::default()) } else { None },
            document: None,
            text: if kind == NodeKind::Text { Some(TextData::default()) } else { None },
            screen: None,
            line: if kind == NodeKind::Line { Some(LineData::default()) } else { None },
            polygon: match kind {
                NodeKind::Polygon => Some(PolygonData { point_count: 3, inner_radius: None }),
                NodeKind::Star => Some(PolygonData { point_count: 5, inner_radius: Some(STAR_INNER_RADIUS) }),
                _ => None,
            },
            boolean: if kind == NodeKind::BooleanOp { Some(BooleanData::default()) } else { None },
            vector: if kind == NodeKind::Vector { Some(crate::vector::VectorNetwork::default()) } else { None },
            exports: None,
            mask: None,
            auto_layout: None,
            layout: None,
            constraints: None,
            guides: None,
            layout_grids: None,
            effects: None,
            stroke_style: None,
            blend_mode: None,
            component: matches!(kind, NodeKind::Component | NodeKind::ComponentSet).then(Default::default),
            instance: None,
            instance_source: None,
            component_property_references: None,
            bound_variables: None,
            styles: None,
            explicit_variable_modes: None,
            semantics: None,
            layout_direction: None,
            variable_collection: None,
            variable: None,
            style: None,
            library: None,
            detached_from: None,
        }
    }

    /// Rewrite every other node this one refers to through `f` (not its own id or parent): its
    /// main and instance-swap property values (`swap`: whether a property key of the instance is
    /// an instance swap — a text value may look like an id), override paths and source path
    /// (instances), bindings, mode choices, style links, aliases, swap defaults and preferred
    /// values, a screen's variant, where it was detached from. What copying nodes between files
    /// or replicas needs.
    pub fn remap_ids(&mut self, f: &dyn Fn(NodeId) -> NodeId, swap: &dyn Fn(&str) -> bool) {
        use crate::component::{ComponentPropertyValue, override_key, parse_override_key};
        let id_text = |s: &mut String| {
            if let Ok(id) = s.parse::<NodeId>() {
                *s = f(id).to_string();
            }
        };
        if let Some(i) = self.instance.as_mut() {
            i.component_id = f(i.component_id);
            for (k, v) in i.component_properties.iter_mut() {
                if let ComponentPropertyValue::String(s) = v
                    && swap(k)
                {
                    id_text(s);
                }
            }
            i.overrides = std::mem::take(&mut i.overrides)
                .into_iter()
                .map(|(k, units)| match parse_override_key(&k) {
                    Some(path) => (override_key(&path.into_iter().map(f).collect::<Vec<_>>()), units),
                    None => (k, units),
                })
                .collect();
        }
        if let Some(path) = self.instance_source.as_mut() {
            path.iter_mut().for_each(|p| *p = f(*p));
        }
        if let Some(b) = self.bound_variables.as_mut() {
            b.values_mut().for_each(|v| *v = f(*v));
        }
        if let Some(m) = self.explicit_variable_modes.take() {
            self.explicit_variable_modes = Some(m.into_iter().map(|(c, mode)| (f(c), mode)).collect());
        }
        if let Some(s) = self.styles.as_mut() {
            for slot in [&mut s.fill, &mut s.stroke, &mut s.text, &mut s.effect, &mut s.grid] {
                *slot = slot.map(f);
            }
        }
        if let Some(v) = self.variable.as_mut() {
            for value in v.values_by_mode.values_mut() {
                if let crate::variables::VariableValue::Alias(a) = value {
                    a.id = f(a.id);
                }
            }
        }
        if let Some(c) = self.component.as_mut() {
            for def in c.component_property_definitions.values_mut() {
                if def.kind == crate::component::ComponentPropertyType::InstanceSwap
                    && let Some(ComponentPropertyValue::String(s)) = def.default_value.as_mut()
                {
                    id_text(s);
                }
                def.preferred_values.iter_mut().for_each(|p| id_text(&mut p.key));
            }
        }
        if let Some(s) = self.screen.as_mut() {
            s.variant_of = s.variant_of.map(f);
        }
        if let Some(d) = self.detached_from.as_mut() {
            d.component_id = f(d.component_id);
        }
    }

    /// Property paths an op may `set`: a field of the node, or of an object nested in one, by its
    /// JSON name. Checked against the node's schema, so a misspelled path (`size.width`, `fill`)
    /// is rejected rather than dropped when the node is read back (H1 R6). Structure (`id`,
    /// `kind`, `parent`, `index`) changes only through create/delete/move.
    pub fn is_settable_path(path: &str) -> bool {
        memo(&SETTABLE, path, || Node::settable_uncached(path))
    }

    fn settable_uncached(path: &str) -> bool {
        static SCHEMA: std::sync::OnceLock<serde_json::Value> = std::sync::OnceLock::new();
        let root = SCHEMA.get_or_init(|| schemars::schema_for!(Node).to_value());
        if matches!(path.split('.').next(), Some("id" | "kind" | "parent" | "index")) {
            return false;
        }
        let mut cur = root;
        path.split('.').all(|seg| field_schema(&root["$defs"], cur, seg).map(|s| cur = s).is_some())
    }

    /// Kind-specific invariants and value ranges. Structural checks (parent exists, no cycles)
    /// live in the document store.
    pub fn validate(&self) -> Result<(), String> {
        self.validate_scene()?;
        self.validate_design_system()
    }

    /// [`Node::validate`] without the design-system fields (components, instances, variables,
    /// styles, bindings): what the geometry passes read. Their checks consult the node's JSON
    /// schema (which paths can be bound or overridden), which the browser's layout module
    /// would otherwise have to carry.
    pub fn validate_scene(&self) -> Result<(), String> {
        use NodeKind::*;
        if self.name.len() > 1024 {
            return Err("name is longer than 1024 bytes".into());
        }
        if !self.index.is_valid() && self.kind != Document {
            return Err(format!("invalid fractional index {:?}", self.index.0));
        }
        if (self.kind == Document) != self.parent.is_none() {
            return Err("only the document root has no parent".into());
        }
        if !self.transform.is_finite() || self.transform.determinant().abs() < vangogh_geometry::MIN_DETERMINANT {
            return Err("transform must be finite and invertible".into());
        }
        if !(self.size.w.is_finite() && self.size.h.is_finite()) || self.size.w < 0.0 || self.size.h < 0.0 {
            return Err("size must be finite and non-negative".into());
        }
        if !(0.0..=1.0).contains(&self.opacity) {
            return Err("opacity must be between 0 and 1".into());
        }
        if self.fills.iter().chain(&self.strokes).any(|p| !p.is_valid()) {
            return Err("paint colors and opacity must be between 0 and 1".into());
        }
        // The same limits as the dedicated commands, so setProperties, paste, markup and loading
        // can't get around them (H1 R3).
        if self.fills.len() > MAX_PAINTS || self.strokes.len() > MAX_PAINTS {
            return Err(format!("at most {MAX_PAINTS} fills and {MAX_PAINTS} strokes per layer"));
        }
        if let Some(p) = &self.polygon {
            if !matches!(self.kind, Polygon | Star) {
                return Err("`polygon` data is only for polygons and stars".into());
            }
            if !(POLYGON_POINTS_MIN..=POLYGON_POINTS_MAX).contains(&p.point_count) {
                return Err(format!("point count is {POLYGON_POINTS_MIN}–{POLYGON_POINTS_MAX}"));
            }
            if p.inner_radius.is_some_and(|r| !(r.is_finite() && r > 0.0 && r <= 1.0)) {
                return Err("a star's inner radius is above 0 and at most 1".into());
            }
        }
        if let Some(fx) = &self.effects {
            if fx.len() > MAX_EFFECTS {
                return Err(format!("at most {MAX_EFFECTS} effects per layer"));
            }
            if let Some(problem) = fx.iter().find_map(Effect::problem) {
                return Err(problem);
            }
        }
        if let Some(st) = &self.stroke_style
            && !st.dashes.is_empty()
        {
            if st.dashes.len() > MAX_DASHES
                || st.dashes.iter().any(|v| !(v.is_finite() && (0.0..=MAX_STROKE_PX).contains(v)))
            {
                return Err(format!("dashes: up to {MAX_DASHES} lengths between 0 and {MAX_STROKE_PX} px"));
            }
            if st.dashes.iter().sum::<f64>() < MIN_DASH_PATTERN {
                return Err(format!("dashes: the lengths must add up to at least {MIN_DASH_PATTERN} px"));
            }
        }
        if !(self.stroke_weight.is_finite() && self.stroke_weight >= 0.0) {
            return Err("strokeWeight must be non-negative".into());
        }
        if !(self.corner_radius.is_finite() && self.corner_radius >= 0.0) {
            return Err("cornerRadius must be non-negative".into());
        }
        if let Some(s) = self.corner_smoothing {
            if !(self.kind == Rectangle || self.kind.is_frame_like()) {
                return Err("corner smoothing is only for rectangles and frames".into());
            }
            if !(s.is_finite() && (0.0..=1.0).contains(&s)) {
                return Err("cornerSmoothing is between 0 and 1".into());
            }
        }
        if let Some(a) = &self.arc {
            if self.kind != Ellipse {
                return Err("`arc` is only for ellipses".into());
            }
            if ![a.starting_angle, a.ending_angle].iter().all(|v| v.is_finite() && v.abs() <= 1e3) {
                return Err("arc angles must be finite radians".into());
            }
            if !(a.inner_radius.is_finite() && (0.0..1.0).contains(&a.inner_radius)) {
                return Err("arc innerRadius is at least 0 and below 1".into());
            }
        }
        if self.page.is_some() != (self.kind == Page) {
            return Err("`page` data is required on pages and only allowed there".into());
        }
        if self.document.is_some() && self.kind != NodeKind::Document {
            return Err("`document` settings are only allowed on the document root".into());
        }
        if let Some(family) = self.document.as_ref().and_then(|d| d.default_font_family.as_deref()) {
            crate::text::check_family(family)?;
        }
        if self.text.is_some() != (self.kind == Text) {
            return Err("`text` data is required on text nodes and only allowed there".into());
        }
        if let Some(t) = &self.text {
            t.validate()?;
        }
        if self.line.is_some() != (self.kind == Line) {
            return Err("`line` data is required on lines and only allowed there".into());
        }
        if self.boolean.is_some() != (self.kind == BooleanOp) {
            return Err("`boolean` data is required on boolean groups and only allowed there".into());
        }
        if self.vector.is_some() != (self.kind == Vector) {
            return Err("`vector` data is required on vectors and only allowed there".into());
        }
        if let Some(v) = &self.vector {
            v.validate()?;
        }
        if let Some(w) = self.stroke_style.as_ref().and_then(|s| s.weights) {
            if !(self.kind == Rectangle || self.kind.is_frame_like()) {
                return Err("per-side stroke weights are only for rectangles and frames".into());
            }
            if [w.top, w.right, w.bottom, w.left].iter().any(|v| !(v.is_finite() && (0.0..=MAX_STROKE_PX).contains(v)))
            {
                return Err(format!("stroke weights must be between 0 and {MAX_STROKE_PX} px"));
            }
        }
        if self.mask.is_some() && !self.kind.is_scene() {
            return Err("documents, pages and definitions can't be masks".into());
        }
        if let Some(al) = &self.auto_layout {
            if !self.kind.is_frame_like() {
                return Err("auto layout is only for frames".into());
            }
            al.validate()?;
        }
        if let Some(l) = &self.layout {
            if !self.kind.is_scene() {
                return Err("documents, pages and definitions have no layout settings".into());
            }
            l.validate()?;
        }
        if self.constraints.is_some() && !self.kind.is_scene() {
            return Err("documents, pages and definitions have no constraints".into());
        }
        if let Some(g) = &self.guides {
            if !self.kind.is_frame_like() {
                return Err("guides are kept by pages and frames".into());
            }
            if g.len() > crate::guides::MAX_GUIDES || !g.iter().all(crate::guides::Guide::is_valid) {
                return Err(format!("at most {} guides, at finite offsets", crate::guides::MAX_GUIDES));
            }
        }
        if let Some(g) = self.page.as_ref().and_then(|p| p.guides.as_ref())
            && (g.len() > crate::guides::MAX_GUIDES || !g.iter().all(crate::guides::Guide::is_valid))
        {
            return Err(format!("at most {} guides, at finite offsets", crate::guides::MAX_GUIDES));
        }
        if let Some(grids) = &self.layout_grids {
            if !self.kind.is_frame_like() {
                return Err("layout grids are only for frames".into());
            }
            if grids.len() > crate::guides::MAX_LAYOUT_GRIDS {
                return Err(format!("at most {} layout grids per frame", crate::guides::MAX_LAYOUT_GRIDS));
            }
            if let Some(p) = grids.iter().find_map(crate::guides::LayoutGrid::problem) {
                return Err(p);
            }
        }
        if self.kind == Slice && (!self.fills.is_empty() || !self.strokes.is_empty() || self.effects.is_some()) {
            return Err("slices draw nothing: no fills, strokes or effects".into());
        }
        if self.screen.is_some() && self.kind != Frame {
            return Err("`screen` metadata is only allowed on frames".into());
        }
        if !self.kind.is_scene() && (!self.fills.is_empty() || !self.strokes.is_empty() || self.effects.is_some()) {
            return Err("documents, pages and definitions have no fills, strokes or effects".into());
        }
        if let Some(ex) = &self.exports {
            if !self.kind.is_scene() {
                return Err("documents, pages and definitions have no export settings".into());
            }
            if ex.len() > MAX_EXPORT_SETTINGS {
                return Err(format!("at most {MAX_EXPORT_SETTINGS} export settings per layer"));
            }
            ex.iter().try_for_each(ExportSetting::validate)?;
        }
        Ok(())
    }

    /// The Phase 5 fields: which kinds may carry what, and each block's own limits. (Whether
    /// the nodes they point at exist and fit is the document store's check.)
    fn validate_design_system(&self) -> Result<(), String> {
        use NodeKind::*;
        let only = |present: bool, ok: bool, what: &str| {
            if present && !ok { Err(format!("`{what}` isn't allowed on a {:?}", self.kind)) } else { Ok(()) }
        };
        let required = |present: bool, kinds: bool, what: &str, on: &str| {
            if present != kinds {
                Err(format!("`{what}` data is required on {on} and only allowed there"))
            } else {
                Ok(())
            }
        };
        required(
            self.component.is_some(),
            matches!(self.kind, Component | ComponentSet),
            "component",
            "components and component sets",
        )?;
        required(self.instance.is_some(), self.kind == Instance, "instance", "instances")?;
        required(
            self.variable_collection.is_some(),
            self.kind == VariableCollection,
            "variableCollection",
            "variable collections",
        )?;
        required(self.variable.is_some(), self.kind == Variable, "variable", "variables")?;
        required(self.style.is_some(), self.kind == Style, "style", "styles")?;
        let scene = self.kind.is_scene();
        only(
            self.instance_source.is_some(),
            scene && !matches!(self.kind, Component | ComponentSet),
            "instanceSource",
        )?;
        only(self.component_property_references.is_some(), scene, "componentPropertyReferences")?;
        only(self.bound_variables.is_some(), scene || self.kind == Style, "boundVariables")?;
        only(self.styles.is_some(), scene, "styles")?;
        only(self.explicit_variable_modes.is_some(), scene || self.kind == Page, "explicitVariableModes")?;
        only(self.semantics.is_some(), scene, "semantics")?;
        only(self.layout_direction.is_some(), scene, "layoutDirection")?;
        only(
            self.library.is_some(),
            matches!(self.kind, VariableCollection | Variable | Style | Component | ComponentSet),
            "library",
        )?;
        only(self.detached_from.is_some(), self.kind == Frame, "detachedFrom")?;
        if self.kind.is_definition() && (self.screen.is_some() || self.transform != Affine::IDENTITY) {
            return Err("definitions have no screen or transform".into());
        }
        // One way to say "none": absent, not empty.
        let empty = [
            ("instanceSource", self.instance_source.as_ref().is_some_and(Vec::is_empty)),
            ("boundVariables", self.bound_variables.as_ref().is_some_and(BTreeMap::is_empty)),
            ("styles", self.styles.as_ref().is_some_and(|s| s.is_empty())),
            ("explicitVariableModes", self.explicit_variable_modes.as_ref().is_some_and(BTreeMap::is_empty)),
            ("componentPropertyReferences", self.component_property_references.as_ref().is_some_and(|r| r.is_empty())),
        ];
        if let Some((what, _)) = empty.iter().find(|(_, e)| *e) {
            return Err(format!("`{what}` is empty: set it to null instead"));
        }
        if let Some(p) = &self.instance_source
            && p.len() > crate::component::MAX_INSTANCE_NESTING
        {
            return Err(format!("instances nest at most {} deep", crate::component::MAX_INSTANCE_NESTING));
        }
        if let Some(b) = &self.bound_variables {
            if b.len() > MAX_BINDINGS {
                return Err(format!("at most {MAX_BINDINGS} variable bindings per node"));
            }
            if let Some(p) = b.keys().find(|p| Node::bindable_types(p).is_empty()) {
                return Err(format!("{p:?} isn't a property a variable can be bound to"));
            }
        }
        if self.styles.as_ref().is_some_and(|s| s.text.is_some()) && self.kind != Text {
            return Err("only text layers take a text style".into());
        }
        if self.styles.as_ref().is_some_and(|s| s.grid.is_some()) && !self.kind.is_frame_like() {
            return Err("only frames take a grid style".into());
        }
        if let Some(c) = &self.component {
            c.validate()?;
        }
        if let Some(i) = &self.instance {
            i.validate()?;
        }
        if let Some(r) = &self.component_property_references
            && let Some((field, key, _)) =
                r.links().find(|(_, k, _)| crate::component::split_property_key(k).0.trim().is_empty())
        {
            return Err(format!("componentPropertyReferences.{field}: {key:?} isn't a property key"));
        }
        if let Some(s) = &self.semantics {
            s.validate()?;
        }
        if let Some(c) = &self.variable_collection {
            c.validate()?;
        }
        if let Some(v) = &self.variable {
            v.validate()?;
        }
        if let Some(st) = &self.style {
            st.validate()?;
        }
        if let Some(l) = &self.library {
            l.validate()?;
        }
        match self.kind {
            VariableCollection | Style | Component | ComponentSet => {
                crate::variables::check_group_name(&self.name, false)?;
            }
            Variable => crate::variables::check_group_name(&self.name, true)?,
            _ => {}
        }
        Ok(())
    }

    /// The variable types that can be bound to property `path` of a node (empty: not bindable).
    /// A path into the node's JSON as its schema describes it, through objects and arrays
    /// (`fills.0.color`, `effects.1.radius`, `autoLayout.padding.top`, `text.fontSize`,
    /// `style.text.fontSize`, `instance.componentProperties.Label#1:2`), ending at a colour, a
    /// number, a string or a boolean.
    pub fn bindable_types(path: &str) -> Vec<crate::variables::VariableType> {
        memo(&BINDABLE, path, || Node::bindable_uncached(path))
    }

    fn bindable_uncached(path: &str) -> Vec<crate::variables::VariableType> {
        use crate::variables::VariableType;
        static SCHEMA: std::sync::OnceLock<serde_json::Value> = std::sync::OnceLock::new();
        let root = SCHEMA.get_or_init(|| schemars::schema_for!(Node).to_value());
        let defs = &root["$defs"];
        if matches!(path.split('.').next(), Some("id" | "kind" | "parent" | "index" | "boundVariables")) {
            return vec![];
        }
        let mut cur = root;
        for seg in path.split('.') {
            let next = if seg.parse::<usize>().is_ok() { item_schema(defs, cur) } else { field_schema(defs, cur, seg) };
            match next {
                Some(s) => cur = s,
                None => return vec![],
            }
        }
        let mut out = vec![];
        leaf_types(defs, cur, &mut out);
        // Ids and enumerations are strings in the schema but not values a variable gives.
        if out.contains(&VariableType::String) && is_constrained_string(defs, cur) {
            out.retain(|t| *t != VariableType::String);
        }
        out
    }
}

thread_local! {
    // Answers per path: walking the JSON schema costs microseconds, and every edit asks.
    static SETTABLE: std::cell::RefCell<std::collections::HashMap<String, bool>> = Default::default();
    static BINDABLE: std::cell::RefCell<std::collections::HashMap<String, Vec<crate::variables::VariableType>>> =
        Default::default();
}

/// `compute(path)`, remembered per thread (forgotten past a few thousand distinct paths).
fn memo<T: Clone>(
    cache: &'static std::thread::LocalKey<std::cell::RefCell<std::collections::HashMap<String, T>>>,
    path: &str,
    compute: impl FnOnce() -> T,
) -> T {
    if let Some(v) = cache.with(|c| c.borrow().get(path).cloned()) {
        return v;
    }
    let v = compute();
    cache.with(|c| {
        let mut c = c.borrow_mut();
        if c.len() >= 4096 {
            c.clear();
        }
        c.insert(path.to_string(), v.clone());
    });
    v
}

/// Most variable bindings on one node.
pub const MAX_BINDINGS: usize = 256;

/// The schema of the items of the arrays `s` describes, through references and optional values.
fn item_schema<'a>(defs: &'a serde_json::Value, s: &'a serde_json::Value) -> Option<&'a serde_json::Value> {
    if let Some(r) = s.get("$ref").and_then(|r| r.as_str()) {
        return item_schema(defs, defs.get(r.strip_prefix("#/$defs/")?)?);
    }
    if let Some(i) = s.get("items").filter(|i| i.is_object()) {
        return Some(i);
    }
    ["anyOf", "oneOf", "allOf"]
        .into_iter()
        .filter_map(|k| s.get(k).and_then(|v| v.as_array()))
        .flatten()
        .find_map(|v| item_schema(defs, v))
}

/// The variable types a value described by `s` can take.
fn leaf_types(defs: &serde_json::Value, s: &serde_json::Value, out: &mut Vec<crate::variables::VariableType>) {
    use crate::variables::VariableType;
    let mut add = |t| {
        if !out.contains(&t) {
            out.push(t);
        }
    };
    if let Some(r) = s.get("$ref").and_then(|r| r.as_str()) {
        let name = r.trim_start_matches("#/$defs/");
        if name == "Color" {
            add(VariableType::Color);
        } else if let Some(d) = defs.get(name) {
            leaf_types(defs, d, out);
        }
        return;
    }
    let types: Vec<&str> = match s.get("type") {
        Some(serde_json::Value::String(t)) => vec![t.as_str()],
        Some(serde_json::Value::Array(ts)) => ts.iter().filter_map(|t| t.as_str()).collect(),
        _ => vec![],
    };
    for t in types {
        match t {
            "number" | "integer" => add(VariableType::Float),
            "string" => add(VariableType::String),
            "boolean" => add(VariableType::Boolean),
            _ => {}
        }
    }
    for k in ["anyOf", "oneOf"] {
        for v in s.get(k).and_then(|v| v.as_array()).into_iter().flatten() {
            leaf_types(defs, v, out);
        }
    }
}

/// A string schema with a fixed set of values or a pattern (enumerations, ids).
fn is_constrained_string(defs: &serde_json::Value, s: &serde_json::Value) -> bool {
    if let Some(r) = s.get("$ref").and_then(|r| r.as_str()) {
        return defs.get(r.trim_start_matches("#/$defs/")).is_some_and(|d| is_constrained_string(defs, d));
    }
    if s.get("enum").is_some() || s.get("const").is_some() || s.get("pattern").is_some() {
        return true;
    }
    ["anyOf", "oneOf"]
        .into_iter()
        .filter_map(|k| s.get(k).and_then(|v| v.as_array()))
        .flatten()
        .filter(|v| v.get("type").and_then(|t| t.as_str()) != Some("null"))
        .any(|v| is_constrained_string(defs, v))
}

/// The schema of property `key` of the objects `s` describes, through references, optional
/// values and unions; `None` when they have no such property.
fn field_schema<'a>(defs: &'a serde_json::Value, s: &'a serde_json::Value, key: &str) -> Option<&'a serde_json::Value> {
    if let Some(r) = s.get("$ref").and_then(|r| r.as_str()) {
        return field_schema(defs, defs.get(r.strip_prefix("#/$defs/")?)?, key);
    }
    if let Some(f) = s.get("properties").and_then(|p| p.get(key)) {
        return Some(f);
    }
    if let Some(f) = s.get("additionalProperties").filter(|a| a.is_object()) {
        return Some(f);
    }
    // Maps keyed by ids (`valuesByMode`, `explicitVariableModes`): the key's pattern is checked
    // when the value is read back.
    if let Some(f) = s.get("patternProperties").and_then(|p| p.as_object()).and_then(|p| p.values().next()) {
        return Some(f);
    }
    ["anyOf", "oneOf", "allOf"]
        .into_iter()
        .filter_map(|k| s.get(k).and_then(|v| v.as_array()))
        .flatten()
        .find_map(|v| field_schema(defs, v, key))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_round_trip_and_defaults_on_read() {
        let n =
            Node::new(NodeId::new(1, 1), NodeKind::Rectangle, Some(NodeId::new(0, 1)), FractionalIndex::first(), "Box");
        let v = serde_json::to_value(&n).unwrap();
        assert_eq!(v["kind"], "rectangle");
        assert_eq!(serde_json::from_value::<Node>(v).unwrap(), n);
        // Hand-written JSON may omit defaulted fields.
        let minimal = serde_json::json!({"id":"1:1","kind":"rectangle","parent":"0:1","index":"V","name":"Box"});
        assert_eq!(serde_json::from_value::<Node>(minimal).unwrap(), n);
    }

    #[test]
    fn validation_catches_kind_mismatches() {
        let mut n =
            Node::new(NodeId::new(1, 1), NodeKind::Rectangle, Some(NodeId::new(0, 1)), FractionalIndex::first(), "Box");
        assert!(n.validate().is_ok());
        n.text = Some(TextData::default());
        assert!(n.validate().is_err());
        n.text = None;
        n.opacity = 1.5;
        assert!(n.validate().is_err());
    }

    #[test]
    fn export_settings_round_trip_and_validate() {
        let mut n =
            Node::new(NodeId::new(1, 1), NodeKind::Frame, Some(NodeId::new(0, 1)), FractionalIndex::first(), "Login");
        assert!(!serde_json::to_value(&n).unwrap().as_object().unwrap().contains_key("exports"));
        n.exports = Some(vec![ExportSetting { scale: 2.0, format: ExportFormat::Png, suffix: "-dark".into() }]);
        let v = serde_json::to_value(&n).unwrap();
        assert_eq!(v["exports"][0]["format"], "png");
        assert_eq!(serde_json::from_value::<Node>(v).unwrap(), n);
        assert!(n.validate().is_ok());
        n.exports.as_mut().unwrap()[0].scale = 0.0;
        assert!(n.validate().is_err());
        n.exports.as_mut().unwrap()[0].scale = 1.0;
        n.exports.as_mut().unwrap()[0].suffix = "a/b".into();
        assert!(n.validate().is_err());
    }

    #[test]
    fn structural_paths_are_not_settable() {
        assert!(Node::is_settable_path("fills"));
        assert!(Node::is_settable_path("text.characters"));
        for p in [
            "size.w",
            "transform.e",
            "page.background",
            "constraints.horizontal",
            "autoLayout.grid.columns",
            "text.features.liga",
        ] {
            assert!(Node::is_settable_path(p), "{p}");
        }
        for p in ["id", "kind", "parent", "index", "parent.x", ""] {
            assert!(!Node::is_settable_path(p), "{p}");
        }
        // Unknown paths fail instead of silently doing nothing (H1 R6).
        for p in ["size.width", "fill", "cornerradius", "fills.0", "name.x", "text.characters.x", "a..b"] {
            assert!(!Node::is_settable_path(p), "{p}");
        }
    }
}
