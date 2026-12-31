//! The UI IR: a stable, serializable, platform-neutral description of a design subtree
//! (docs/12 F14).
//!
//! The IR sits between the document and the emitters: `Document → lower() → IrDocument →
//! emit()`. It is what later AI codegen consumes and refines instead of guessing from pixels, so
//! it is **public and versioned** ([`IR_FORMAT`]). Changes are additive within a format version.
//!
//! Conventions:
//! - Lengths are CSS pixels (`f64`); colors are sRGB floats 0–1 ([`Color`]); angles are degrees.
//! - Every node carries its **computed** box ([`IrLayout::bounds`], relative to its parent IR
//!   node) *and* the layout intent that produced it (auto layout, sizing, constraints), so an
//!   emitter can write responsive code while a checker can verify positions.
//! - Values that a design token may drive are [`StyleValue`]s: either a raw value or a token
//!   reference with its resolved fallback.
//! - JSON is camelCase; enums are lowercase/camelCase strings; tagged unions use `"type"`.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use ts_rs::TS;
use vangogh_schema::{Color, NodeId};

/// Format tag written into every [`IrDocument`].
pub const IR_FORMAT: &str = "vangogh-ir/1";

/// The IR of one design subtree (a screen, a frame or a single layer).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct IrDocument {
    /// Always [`IR_FORMAT`].
    pub format: String,
    /// The root. Its `bounds` start at (0, 0); its own canvas position and rotation are dropped.
    pub root: IrNode,
    /// The components the tree's instances show (without a code link), each lowered from its main
    /// component (every variant of a set): what code generates as its own components.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub components: Vec<IrComponentDef>,
}

impl IrDocument {
    /// The definition an instance refers to.
    pub fn definition(&self, c: &IrComponent) -> Option<&IrComponentDef> {
        let source = c.source?;
        self.components.iter().find(|d| d.source == source)
    }
}

/// What a node is, from a UI point of view.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum IrKind {
    /// A horizontal or vertical auto-layout container (flexbox, `HStack`/`VStack`, `Row`/`Column`).
    Stack,
    /// A grid auto-layout container.
    Grid,
    /// A box: a frame or group without auto layout (children positioned absolutely), or a
    /// rectangle / ellipse ([`IrNode::shape`]).
    Box,
    /// A text layer ([`IrNode::text`]).
    Text,
    /// A layer whose top fill is an image ([`IrNode::image`]).
    Image,
    /// Vector geometry: lines, polygons, stars and vector networks ([`IrNode::vector`]).
    Vector,
    /// An instance of a component ([`IrNode::component`]). Its children are the expanded
    /// instance, for emitters that cannot reference the component's code.
    ComponentRef,
}

/// The outline of a [`IrKind::Box`] or [`IrKind::Image`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum IrShape {
    /// A (rounded) rectangle: [`IrStyle::corner_radius`].
    #[default]
    Rectangle,
    /// An ellipse filling the box.
    Ellipse,
}

/// One node of the IR tree.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct IrNode {
    /// The document node this was lowered from.
    #[ts(type = "string")]
    pub source: NodeId,
    pub kind: IrKind,
    /// The layer name (unsanitized; emitters derive identifiers from it).
    pub name: String,
    pub layout: IrLayout,
    pub style: IrStyle,
    /// Box and image outline.
    #[serde(default)]
    pub shape: IrShape,
    /// Accessibility role and label, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub semantics: Option<IrSemantics>,
    /// Text content (`Text` nodes).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub text: Option<IrText>,
    /// Geometry (`Vector` nodes).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub vector: Option<IrVector>,
    /// The image (`Image` nodes).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub image: Option<IrImage>,
    /// The referenced component (`ComponentRef` nodes).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub component: Option<IrComponent>,
    /// In a component definition: the component properties that set this layer's text or
    /// visibility.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub bind: Option<IrBind>,
    /// A mask layer: not drawn itself, it masks the siblings above it (up to the next mask).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub mask: Option<IrMaskKind>,
    /// Hints for the developer (emitted as comments) and for AI refinement.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<IrNote>,
    /// Children in paint order (first = bottom). Hidden layers are not lowered.
    #[serde(default)]
    pub children: Vec<IrNode>,
}

impl IrNode {
    /// Whether a fill covers the layer's whole shape opaquely. A drop shadow is cast from what the
    /// layer draws, cut out under its shape (vangogh-render `image_filter`): a shadow cast from
    /// the shape alone is the same only then.
    pub fn opaque(&self) -> bool {
        self.style.fills.iter().any(|f| match f {
            IrPaint::Solid { color } => color.value().a >= 1.0,
            IrPaint::Gradient { stops, .. } => !stops.is_empty() && stops.iter().all(|s| s.color.a >= 1.0),
            IrPaint::Image { .. } => false,
        })
    }

    /// The mask showing the child `c`: the nearest mask painted before it (vangogh-render
    /// `draw_siblings`: each mask shows the layers above it, up to the next mask). A first-on-top
    /// stack paints its children last to first. A mask shows nothing of itself.
    pub fn mask_for(&self, c: &IrNode) -> Option<&IrNode> {
        if c.mask.is_some() {
            return None;
        }
        let i = self.children.iter().position(|k| std::ptr::eq(k, c))?;
        let reverse = self.layout.auto_layout.as_ref().is_some_and(|al| al.reverse_z);
        if reverse {
            self.children[i + 1..].iter().find(|k| k.mask.is_some())
        } else {
            self.children[..i].iter().rev().find(|k| k.mask.is_some())
        }
    }

    /// Visit this node and its descendants in pre-order.
    pub fn walk<'a>(&'a self, f: &mut impl FnMut(&'a IrNode)) {
        f(self);
        for c in &self.children {
            c.walk(f);
        }
    }

    /// Number of nodes in the subtree.
    pub fn len(&self) -> usize {
        1 + self.children.iter().map(IrNode::len).sum::<usize>()
    }

    /// Always false: a node counts itself.
    pub fn is_empty(&self) -> bool {
        false
    }

    /// Whether some child is positioned absolutely (the node is their containing block).
    pub fn has_absolute_children(&self) -> bool {
        self.children.iter().any(|c| c.layout.position == IrPosition::Absolute)
    }
}

// ---------------------------------------------------------------------------------------------
// Values
// ---------------------------------------------------------------------------------------------

/// A style value: raw, or bound to a design token (a variable, docs/08).
///
/// Token names are the document's variable names (`"color/action/primary"`); each emitter maps
/// them to its platform with `vangogh_tokens`' names — the variable's code syntax when it has one,
/// else derived (`var(--color-action-primary, #1473E6)`, `Color.colorActionPrimary`,
/// `VanGoghTheme.colors.colorActionPrimary`), the same names a token export of the file uses.
/// `fallback` is the token's value in the layer's modes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum StyleValue<T> {
    Raw {
        value: T,
    },
    Token {
        name: String,
        fallback: T,
        /// The exported token is a bare number. Length consumers supply the unit.
        #[serde(default, skip_serializing_if = "is_false")]
        unitless: bool,
        /// Platform names the variable's author set (Figma's `codeSyntax`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        code_syntax: Option<IrCodeSyntax>,
    },
}

/// A variable's own platform names (Figma's `codeSyntax`); unset ones are derived from its name.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct IrCodeSyntax {
    /// A CSS custom property (`--brand-bg` or `var(--brand-bg)`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub web: Option<String>,
    /// A SwiftUI member (`Color.brandBg`: the last `.` segment).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub ios: Option<String>,
    /// A Compose member (`BrandTheme.colors.brandBg`: the last `.` segment).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub android: Option<String>,
}

impl<T: Copy> StyleValue<T> {
    /// A raw value.
    pub const fn raw(value: T) -> Self {
        StyleValue::Raw { value }
    }

    /// The resolved value (the fallback of a token).
    pub fn value(&self) -> T {
        match self {
            StyleValue::Raw { value } | StyleValue::Token { fallback: value, .. } => *value,
        }
    }

    /// The token name, if bound.
    pub fn token(&self) -> Option<&str> {
        match self {
            StyleValue::Raw { .. } => None,
            StyleValue::Token { name, .. } => Some(name),
        }
    }

    /// The same binding with the value mapped (e.g. folding opacity into a color).
    pub fn map(&self, f: impl FnOnce(T) -> T) -> Self {
        match self {
            StyleValue::Raw { value } => StyleValue::Raw { value: f(*value) },
            StyleValue::Token { name, fallback, code_syntax, unitless } => StyleValue::Token {
                name: name.clone(),
                fallback: f(*fallback),
                unitless: *unitless,
                code_syntax: code_syntax.clone(),
            },
        }
    }
}

/// A rectangle (`x`, `y` relative to the parent IR node's top-left border edge).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct IrRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// A point (in local pixels of the node unless stated otherwise).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct IrPoint {
    pub x: f64,
    pub y: f64,
}

/// A value per axis (`x` = horizontal / width, `y` = vertical / height).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct IrAxes<T> {
    pub x: T,
    pub y: T,
}

impl<T: Copy> IrAxes<T> {
    pub const fn splat(v: T) -> Self {
        IrAxes { x: v, y: v }
    }
}

/// A value per side (CSS order).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct IrSides<T> {
    pub top: T,
    pub right: T,
    pub bottom: T,
    pub left: T,
}

impl<T> IrSides<T> {
    /// Top, right, bottom, left.
    pub fn as_array(&self) -> [&T; 4] {
        [&self.top, &self.right, &self.bottom, &self.left]
    }
}

// ---------------------------------------------------------------------------------------------
// Layout
// ---------------------------------------------------------------------------------------------

/// How a node is placed in its parent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum IrPosition {
    /// The IR root.
    Root,
    /// In the parent's auto-layout flow (flex or grid).
    Flow,
    /// Positioned by constraints against the parent's box (`position: absolute`): children of
    /// frames without auto layout, of groups, and absolute children of auto layouts.
    Absolute,
}

/// Effective sizing on one axis (docs/07). Lowering normalizes combinations that act as
/// something else (Fill outside an auto layout → Fixed; Hug on a shape → Fixed; main-axis Fill
/// in a parent that hugs → Hug), so emitters can map these literally.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum IrSizing {
    /// Keep the designed size (`bounds`).
    Fixed,
    /// Size to content (auto-layout containers and text).
    Hug,
    /// Take the free main-axis space / stretch on the cross axis / stretch to the grid area.
    Fill,
}

/// Constraint on one axis for absolutely positioned nodes (docs/07 § Constraints).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum IrConstraint {
    /// Left / top.
    #[default]
    Min,
    /// Right / bottom.
    Max,
    /// Left and right / top and bottom (stretches).
    MinMax,
    /// Keeps its offset from the center.
    Center,
    /// Scales with the parent.
    Scale,
}

/// Auto-layout direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum IrLayoutMode {
    Horizontal,
    Vertical,
    Grid,
}

/// Main-axis distribution (`justify-content`; `align-content` for wrapped lines).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum IrMainAlign {
    Start,
    Center,
    End,
    SpaceBetween,
}

/// Cross-axis / in-cell alignment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum IrAlign {
    Start,
    Center,
    End,
    /// First baselines (horizontal stacks only; elsewhere it acts as `start`).
    Baseline,
}

/// Main-axis spacing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum IrGap {
    /// A fixed gap (may be negative: items overlap).
    Fixed { value: StyleValue<f64> },
    /// "Auto": free space goes between items (`justify-content: space-between`).
    Auto,
}

/// A grid track size.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum IrTrack {
    /// Fixed px (`<length>`).
    Fixed { value: f64 },
    /// A share of the leftover space (`minmax(0, <n>fr)`).
    Fr { value: f64 },
    /// Size to the largest item (`max-content`).
    Hug,
}

/// Grid tracks and gaps.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct IrGridTracks {
    pub columns: Vec<IrTrack>,
    pub rows: Vec<IrTrack>,
    pub column_gap: StyleValue<f64>,
    pub row_gap: StyleValue<f64>,
}

/// A container's auto layout (docs/07 `AutoLayout`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct IrAutoLayout {
    pub mode: IrLayoutMode,
    /// Flow into multiple lines (stacks only).
    pub wrap: bool,
    /// Main-axis gap (stacks).
    pub gap: IrGap,
    /// Gap between wrapped lines.
    pub cross_gap: StyleValue<f64>,
    pub padding: IrSides<StyleValue<f64>>,
    /// Stacks: `justify-content`. Grids: default horizontal in-cell alignment (`justify-items`).
    pub main_align: IrMainAlign,
    /// Stacks: `align-items`. Grids: default vertical in-cell alignment (`align-items`).
    pub cross_align: IrAlign,
    /// Alignment of wrapped lines (`align-content`).
    pub wrap_content_align: IrMainAlign,
    /// The container's stroke insets content like a CSS border; children's outside strokes take
    /// space like margins.
    pub strokes_in_layout: bool,
    /// Canvas stacking: first child on top (paint order only).
    pub reverse_z: bool,
    /// Tracks (grids only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub grid: Option<IrGridTracks>,
}

/// One axis of a grid placement as designed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct IrGridLine {
    /// 0-based start track, or `None` for auto-placement.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub start: Option<u32>,
    /// Tracks spanned (≥ 1).
    pub span: u32,
}

/// A grid child's placement: as designed, and the resolved cell (CSS sparse row-major
/// auto-placement, as vangogh-layout computes it).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct IrGridItem {
    pub column: IrGridLine,
    pub row: IrGridLine,
    /// Resolved 0-based column.
    pub resolved_column: u32,
    /// Resolved 0-based row.
    pub resolved_row: u32,
}

/// Layout of a node: its computed box plus the intent behind it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct IrLayout {
    /// The computed border box, unrotated, relative to the parent IR node (root: at 0, 0).
    pub bounds: IrRect,
    pub position: IrPosition,
    /// Declared bindings are independent of the resolved layout box. A flexible
    /// axis keeps its binding but uses its sizing policy at emission time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub width: Option<StyleValue<f64>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub height: Option<StyleValue<f64>>,
    /// Effective sizing per axis.
    pub sizing: IrAxes<IrSizing>,
    #[serde(default, skip_serializing_if = "axes_none")]
    pub min: IrAxes<Option<f64>>,
    #[serde(default, skip_serializing_if = "axes_none")]
    pub max: IrAxes<Option<f64>>,
    /// Constraints (meaningful for `Absolute`).
    pub constraints: IrAxes<IrConstraint>,
    /// Cross-axis alignment override (stacks) / vertical in-cell alignment (grids).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub align_self: Option<IrAlign>,
    /// Horizontal in-cell alignment override (grids).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub justify_self: Option<IrAlign>,
    /// Placement in a grid parent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub grid: Option<IrGridItem>,
    /// Rotation in degrees, clockwise on screen, about the top-left corner of `bounds`.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub rotation: f64,
    /// Mirrored horizontally (in local space, before the rotation).
    #[serde(default, skip_serializing_if = "is_false")]
    pub flip_x: bool,
    /// Skewed horizontally, in degrees: a point moves right by tan(skew) × its height (in local
    /// space, after the mirroring and before the rotation).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub skew: f64,
    /// Present on auto-layout containers (`Stack`, `Grid`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub auto_layout: Option<IrAutoLayout>,
    /// The content direction where it changes: the root's when right to left, a node's when it
    /// differs from its parent's (`dir="rtl"`; auto layout mirrors, `bounds` are already mirrored).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub direction: Option<IrDirection>,
}

impl IrLayout {
    /// Rotated, mirrored or skewed: drawn through a transform about its top-left corner.
    pub fn transformed(&self) -> bool {
        self.rotation != 0.0 || self.flip_x || self.skew != 0.0
    }

    /// The layer's own transform about its top-left corner: rotation, then skew, then mirroring
    /// (CSS `rotate() skewX() scaleX(-1)`).
    pub fn turn(&self) -> vangogh_geometry::Affine {
        use vangogh_geometry::Affine;
        let skew = Affine { a: 1.0, b: 0.0, c: self.skew.to_radians().tan(), d: 1.0, e: 0.0, f: 0.0 };
        let t = Affine::rotate(self.rotation.to_radians()).mul(&skew);
        if self.flip_x { t.mul(&Affine::scale(-1.0, 1.0)) } else { t }
    }

    /// The bounding box of the turned box `width` × `height`, from its corner: left, top, right,
    /// bottom (left and top are 0 or less).
    pub fn turned_box(&self, width: f64, height: f64) -> [f64; 4] {
        let t = self.turn();
        let corners = [(0.0, 0.0), (width, 0.0), (0.0, height), (width, height)]
            .map(|(x, y)| t.apply(vangogh_geometry::Vec2 { x, y }));
        let (xs, ys) = (corners.map(|p| p.x), corners.map(|p| p.y));
        let min = |v: [f64; 4]| v.into_iter().fold(f64::INFINITY, f64::min);
        let max = |v: [f64; 4]| v.into_iter().fold(f64::NEG_INFINITY, f64::max);
        [min(xs), min(ys), max(xs), max(ys)]
    }

    /// A transformed layer in an auto layout takes the room of its bounding box there, as on the
    /// canvas: what that adds to each side of its own box (top, right, bottom, left; a negative
    /// side gives room back).
    pub fn turned_room(&self) -> [f64; 4] {
        if !self.transformed() || self.position != IrPosition::Flow {
            return [0.0; 4];
        }
        let (w, h) = (self.bounds.width, self.bounds.height);
        let [l, t, r, b] = self.turned_box(w, h);
        let tidy = |v: f64| (v * 1000.0).round() / 1000.0 + 0.0;
        [tidy(-t), tidy(r - w), tidy(b - h), tidy(-l)]
    }
}

/// Content direction (docs/07 RTL).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum IrDirection {
    Ltr,
    Rtl,
}

fn axes_none(a: &IrAxes<Option<f64>>) -> bool {
    a.x.is_none() && a.y.is_none()
}

fn is_zero(v: &f64) -> bool {
    *v == 0.0
}

fn is_false(v: &bool) -> bool {
    !*v
}

fn is_zero_u8(v: &u8) -> bool {
    *v == 0
}

fn is_default<T: Default + PartialEq>(v: &T) -> bool {
    *v == T::default()
}

// ---------------------------------------------------------------------------------------------
// Style
// ---------------------------------------------------------------------------------------------

/// Gradient geometry kinds (Figma's four).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum IrGradientKind {
    Linear,
    Radial,
    Angular,
    Diamond,
}

/// A gradient stop. Paint opacity is folded into the color's alpha.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct IrStop {
    /// 0–1 along the gradient.
    pub position: f64,
    pub color: Color,
}

/// How an image fills its box.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum IrImageScale {
    /// Cover (crop the overflow).
    Fill,
    /// Contain (letterbox).
    Fit,
    /// A cropped part stretched to the box.
    Crop,
    /// Repeat.
    Tile,
}

/// A fill or stroke paint. Invisible paints are dropped during lowering.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum IrPaint {
    /// A solid color; paint opacity is folded into its alpha.
    Solid { color: StyleValue<Color> },
    /// A gradient. Handles are in the node's local pixels: `start` (center for radial, angular
    /// and diamond), `end` (the first axis), `width` (the second axis; unused by linear).
    Gradient { kind: IrGradientKind, start: IrPoint, end: IrPoint, width: IrPoint, stops: Vec<IrStop> },
    /// An image from the project's blob store.
    #[serde(rename_all = "camelCase")]
    Image {
        /// SHA-256 of the file (the blob id).
        hash: String,
        width: u32,
        height: u32,
        scale_mode: IrImageScale,
        /// Tile size as a multiple of the natural size.
        scale: f64,
        opacity: f64,
    },
}

/// Where a stroke sits relative to the edge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum IrStrokeAlign {
    Inside,
    Center,
    Outside,
}

/// Stroke joins.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum IrStrokeJoin {
    Miter,
    Round,
    Bevel,
}

/// Stroke caps (open paths and dashes).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum IrStrokeCap {
    None,
    Round,
    Square,
}

/// A node's stroke.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct IrStroke {
    /// Bottom → top. Never empty.
    pub paints: Vec<IrPaint>,
    pub weight: StyleValue<f64>,
    pub align: IrStrokeAlign,
    /// Dash and gap lengths (empty = solid).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dashes: Vec<f64>,
    pub join: IrStrokeJoin,
    pub cap: IrStrokeCap,
    /// Per-side weights (rectangles and frames; `weight` is the largest). A side of 0 has no stroke.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub weights: Option<IrSides<f64>>,
}

/// How a mask layer masks the layers above it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum IrMaskKind {
    /// Its opacity: fills, gradients' transparency and the layer's opacity show the layers through.
    Alpha,
    /// Its outline: everything inside its shape shows, whatever its paint.
    Vector,
    /// Its brightness: white shows, black hides.
    Luminance,
}

/// An effect (Figma's Effects section). Blur values are Figma's (≈ 2 × Gaussian σ, the CSS
/// `box-shadow` blur radius).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum IrEffect {
    DropShadow {
        color: StyleValue<Color>,
        x: f64,
        y: f64,
        blur: f64,
        spread: f64,
        /// Shown under the layer where it is see-through (Figma's "Show behind transparent
        /// areas"); otherwise the layer's filled outline cuts it out.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        behind: bool,
    },
    InnerShadow {
        color: StyleValue<Color>,
        x: f64,
        y: f64,
        blur: f64,
        spread: f64,
    },
    LayerBlur {
        blur: f64,
    },
    BackgroundBlur {
        blur: f64,
    },
}

/// Layer blend modes (CSS `mix-blend-mode` names).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum IrBlendMode {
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

/// Horizontal text alignment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum IrTextAlign {
    Left,
    Center,
    Right,
    Justify,
}

/// How a text box sizes (Figma's text resizing).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum IrTextResize {
    /// One line per paragraph; the box hugs the text (no wrapping).
    AutoWidth,
    /// Fixed width, wrapping; the height hugs.
    AutoHeight,
    /// Fixed box.
    Fixed,
}

/// Typography of a text node. Its color comes from the node's fills.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct IrTextStyle {
    pub font_family: String,
    /// 1–1000 (400 regular, 700 bold).
    pub font_weight: u16,
    pub font_size: StyleValue<f64>,
    /// Line height in px; `None` = Auto (see [`IrTextStyle::line_box`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub line_height: Option<StyleValue<f64>>,
    /// Letter spacing in px; `None` = 0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub letter_spacing: Option<StyleValue<f64>>,
    /// Set when the design's line height is a percentage of the font size (`line_height` holds
    /// it in px): emitters with relative units keep the percentage.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub line_height_percent: Option<f64>,
    /// Set when the design's letter spacing is a percentage of the font size (1% = 0.01 em;
    /// `letter_spacing` holds it in px).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub letter_spacing_percent: Option<f64>,
    /// Vertical trim to cap height (the box runs from the first line's cap height to the last
    /// line's baseline): CSS `text-box: trim-both cap alphabetic`; native targets have no
    /// equivalent and keep the full line box.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(as = "Option<bool>", optional)]
    pub trim_cap_height: bool,
    pub align: IrTextAlign,
    pub resize: IrTextResize,
    #[serde(default, skip_serializing_if = "is_false")]
    pub italic: bool,
    /// Underline or strikethrough (`None`: neither).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub decoration: Option<IrDecoration>,
    /// Letter case shown (the characters are unchanged).
    #[serde(default, skip_serializing_if = "is_default")]
    pub case: IrTextCase,
    /// OpenType features by tag (`tnum`, `ss01`): 1 = on, 0 = off.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub features: BTreeMap<String, u32>,
    /// Variable font axes other than weight (`wdth`, `opsz`) → value.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub variations: BTreeMap<String, f64>,
    /// Space after each paragraph but the last, px.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub paragraph_spacing: f64,
    /// First-line indent of each paragraph outside lists, px.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub paragraph_indent: f64,
    /// Where the text sits in a fixed box taller than it.
    #[serde(default, skip_serializing_if = "is_default")]
    pub align_v: IrTextAlignV,
    /// Truncation: the most lines shown, the last ending in an ellipsis (`maxLines`, or the lines
    /// that fit a fixed box). `None`: not truncated.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub max_lines: Option<u32>,
}

/// An underline or strikethrough.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct IrDecoration {
    pub line: IrDecorationLine,
    #[serde(default, skip_serializing_if = "is_default")]
    pub style: IrDecorationStyle,
    /// Underline offset below the baseline, px (`None`: the font's).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub offset: Option<f64>,
    /// Line thickness, px (`None`: the font's).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub thickness: Option<f64>,
}

/// Which line a decoration draws (`none` only in a run, to switch the layer's off).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum IrDecorationLine {
    None,
    Underline,
    Strikethrough,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum IrDecorationStyle {
    #[default]
    Solid,
    Dotted,
    Wavy,
}

/// Letter case transform.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum IrTextCase {
    #[default]
    Original,
    Upper,
    Lower,
    Title,
    SmallCaps,
}

impl IrTextCase {
    /// `s` as this case shows it (`prev`: the character before `s`, for title case). Small caps
    /// keep the characters: fonts draw them (`smcp`).
    pub fn apply(self, s: &str, prev: Option<char>) -> String {
        use vangogh_schema::text::TextCase;
        let case = match self {
            IrTextCase::Original | IrTextCase::SmallCaps => return s.to_string(),
            IrTextCase::Upper => TextCase::Upper,
            IrTextCase::Lower => TextCase::Lower,
            IrTextCase::Title => TextCase::Title,
        };
        vangogh_schema::text::apply_case(s, case, prev)
    }
}

/// Vertical alignment of text in a fixed box.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum IrTextAlignV {
    #[default]
    Top,
    Middle,
    Bottom,
}

/// Line height of "Auto" text, as a multiple of the font size (`vangogh_render::text::AUTO_LINE_HEIGHT`,
/// web `AUTO_LINE_HEIGHT`).
pub const AUTO_LINE_HEIGHT: f64 = 1.2;

impl IrTextStyle {
    /// vanGogh's line box (docs/02 D14): a set line height exactly (30.6 px lines stay 30.6 px
    /// apart, as in vangogh-render and the browser), or Auto = [`AUTO_LINE_HEIGHT`] × the font
    /// size rounded to whole pixels (Geist 16 Auto → 19 px). A line height bound to a token stays
    /// that token.
    pub fn line_box(&self) -> StyleValue<f64> {
        match &self.line_height {
            Some(StyleValue::Raw { value }) => StyleValue::raw(*value),
            Some(token) => token.clone(),
            None => StyleValue::raw((self.font_size.value() * AUTO_LINE_HEIGHT).round()),
        }
    }

    /// The line box of a run of `size` px when it differs from the layer's: Auto and percentage
    /// line heights follow each run's size (a px line height is one height for every run).
    pub fn run_line_box(&self, size: f64) -> Option<f64> {
        if size == self.font_size.value() {
            return None;
        }
        match (self.line_height_percent, &self.line_height) {
            (Some(p), _) => Some(p / 100.0 * size),
            (None, None) => Some((size * AUTO_LINE_HEIGHT).round()),
            (None, Some(_)) => None,
        }
    }
}

/// Visual style of a node. Defaults mean "nothing to draw".
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct IrStyle {
    /// Visible fills, bottom → top. For text: the glyph paints.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fills: Vec<IrPaint>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub stroke: Option<IrStroke>,
    /// Uniform corner radius (already clamped to half the short side).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub corner_radius: Option<StyleValue<f64>>,
    /// Layer opacity; `None` = 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub opacity: Option<StyleValue<f64>>,
    /// `None` = normal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub blend_mode: Option<IrBlendMode>,
    /// Visible effects, bottom → top.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<IrEffect>,
    /// Content outside the box is clipped.
    #[serde(default, skip_serializing_if = "is_false")]
    pub clips_content: bool,
    /// Typography (`Text` nodes).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub text: Option<IrTextStyle>,
}

// ---------------------------------------------------------------------------------------------
// Content
// ---------------------------------------------------------------------------------------------

/// Text content.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct IrText {
    /// The characters, with `\n` between paragraphs / hard line breaks.
    pub content: String,
    /// Ranges styled differently from the layer: sorted, not overlapping, UTF-16 offsets into
    /// `content` (as JavaScript, Swift's `NSString` and Kotlin count). Empty: one style.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub runs: Vec<IrTextRun>,
    /// One per paragraph when some paragraph is a list item; empty otherwise.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub paragraphs: Vec<IrParagraph>,
}

impl IrText {
    /// The text as maximal pieces of one style: `(characters, the run's style or None)`.
    pub fn pieces(&self) -> Vec<(&str, Option<&IrRunStyle>)> {
        let s = self.content.as_str();
        let len = vangogh_schema::text::len16(s);
        let mut out = Vec::with_capacity(self.runs.len() * 2 + 1);
        let mut at = 0usize;
        for r in &self.runs {
            let (a, b) = ((r.start as usize).min(len), (r.end as usize).min(len));
            if a > at {
                out.push((vangogh_schema::text::slice16(s, at, a), None));
            }
            if b > a {
                out.push((vangogh_schema::text::slice16(s, a, b), Some(&r.style)));
            }
            at = at.max(b);
        }
        if at < len || out.is_empty() {
            out.push((vangogh_schema::text::slice16(s, at, len), None));
        }
        out
    }

    /// [`Self::pieces`] split at each paragraph end (`\n`): one list per paragraph, with no empty
    /// pieces (an empty paragraph is an empty list).
    pub fn paragraph_pieces(&self) -> Vec<Vec<(&str, Option<&IrRunStyle>)>> {
        let mut paras: Vec<Vec<(&str, Option<&IrRunStyle>)>> = vec![Vec::new()];
        for (text, style) in self.pieces() {
            for (i, part) in text.split('\n').enumerate() {
                if i > 0 {
                    paras.push(Vec::new());
                }
                if !part.is_empty() {
                    paras.last_mut().expect("one paragraph at least").push((part, style));
                }
            }
        }
        paras
    }

    /// The style of the range holding UTF-16 offset `at` (`None`: the layer's).
    pub fn style_at(&self, at: usize) -> Option<&IrRunStyle> {
        self.runs.iter().find(|r| (r.start as usize) <= at && at < r.end as usize).map(|r| &r.style)
    }

    /// The style of paragraph `i`'s first character, which its list marker takes.
    pub fn marker_style(&self, i: usize) -> Option<&IrRunStyle> {
        let at = *vangogh_schema::text::paragraph_starts(&self.content).get(i)?;
        self.style_at(at)
    }
}

/// A range of a text layer with its own style.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct IrTextRun {
    /// UTF-16 offsets `[start, end)` into the content.
    pub start: u32,
    pub end: u32,
    pub style: IrRunStyle,
}

/// What a run changes, resolved (every value as the run shows it; absent = the layer's).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct IrRunStyle {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub font_family: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub font_weight: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub italic: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub font_size: Option<f64>,
    /// Letter spacing in px at the run's size.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub letter_spacing: Option<f64>,
    /// The run's decoration (a `none` line switches the layer's off).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub decoration: Option<IrDecoration>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub case: Option<IrTextCase>,
    /// The glyph paints of the range (bottom → top).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub fills: Option<Vec<IrPaint>>,
    /// A hyperlink (`https:`, `http:`, `mailto:`) or `#<layer id>`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub link: Option<String>,
    /// Every OpenType feature the range uses (the layer's with the run's on top).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub features: Option<BTreeMap<String, u32>>,
    /// Every variable axis the range uses (the layer's with the run's on top).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub variations: Option<BTreeMap<String, f64>>,
}

/// One paragraph's list settings.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct IrParagraph {
    /// Nesting level 0–8 (list items).
    #[serde(default, skip_serializing_if = "is_zero_u8")]
    pub indent: u8,
    /// The list marker drawn before it (`•`, `1.`, `a.`), when it is a list item.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub marker: Option<String>,
}

/// List content is indented `(indent + 1) ×` this many em of the layer's font size.
pub const LIST_INDENT_EM: f64 = vangogh_schema::text::LIST_INDENT_EM;
/// Space between a list marker and the content, em.
pub const LIST_GAP_EM: f64 = vangogh_schema::text::LIST_GAP_EM;

/// Fill rule of vector fills (SVG `fill-rule`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum IrFillRule {
    Nonzero,
    Evenodd,
}

/// Which design shape a vector came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum IrVectorSource {
    Line,
    Polygon,
    Star,
    Network,
    /// A boolean group: its operands' outlines combined into one path (union with the nonzero
    /// rule, exclude with even-odd; subtract and intersect are approximated, see the node's notes).
    Boolean,
}

/// Vector geometry as SVG path data in the node's local pixels (0, 0)–(width, height) of the
/// designed size; stretch it to the box when the box differs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct IrVector {
    pub source: IrVectorSource,
    /// Path that receives the fills (`None`: nothing to fill, e.g. a line).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub fill_path: Option<String>,
    pub fill_rule: IrFillRule,
    /// Path the stroke follows (`None`: no geometry).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub stroke_path: Option<String>,
    /// The size the paths were drawn for.
    pub width: f64,
    pub height: f64,
    /// End caps (arrowheads, round and square ends) at the open ends, placed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub caps: Vec<IrCap>,
}

/// An end cap's outline in the node's local pixels: filled with the stroke's paint, or (an open
/// line arrow) stroked at the stroke's weight with round joins and ends.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct IrCap {
    pub path: String,
    pub filled: bool,
}

/// An image (`Image` nodes).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct IrImage {
    /// Blob id (SHA-256) in the project's blob store.
    pub hash: String,
    /// Natural size.
    pub width: u32,
    pub height: u32,
    pub scale_mode: IrImageScale,
}

/// A component property value on an instance.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum IrPropValue {
    Text {
        value: String,
    },
    Number {
        value: f64,
    },
    Boolean {
        value: bool,
    },
    /// A variant option (`size=lg`): an enum case in typed languages.
    Variant {
        value: String,
    },
}

/// A component reference (an instance).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct IrComponent {
    /// The component's code name (`Button`).
    pub name: String,
    /// Where its code lives (the code link, `semantics.codeLink` of the main or its set): an
    /// import path, referenced as is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub import: Option<String>,
    /// The main component, or its component set: the key of its [`IrComponentDef`] when the
    /// document generates it (no code link). Emitters that can define components reference it;
    /// the others expand the instance's children.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional, type = "string")]
    pub source: Option<NodeId>,
    /// Property values, by property name: the variant's values and what the instance sets.
    #[serde(default)]
    pub props: BTreeMap<String, IrPropValue>,
}

/// A component generated from its main (a set: every variant), with its properties.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct IrComponentDef {
    /// The main component, or the set.
    #[ts(type = "string")]
    pub source: NodeId,
    /// The component's (set's) name.
    pub name: String,
    /// Its description (a doc comment).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// Properties code exposes, in the design's order: text, boolean and variant properties.
    #[serde(default)]
    pub props: Vec<IrPropDef>,
    /// One per variant (a lone component: one with no values). The first is the default.
    pub variants: Vec<IrVariant>,
}

/// A component property in code.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct IrPropDef {
    /// The property's name in the design (`Label`, `Size`).
    pub name: String,
    pub kind: IrPropKind,
    /// The value instances start with.
    pub default: IrPropValue,
    /// Variant properties: the values, in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
}

/// The kinds of component properties code exposes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum IrPropKind {
    Text,
    Boolean,
    Variant,
}

/// One variant of a component definition.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct IrVariant {
    /// Its variant property values (`{"Size": "lg"}`).
    #[serde(default)]
    pub values: BTreeMap<String, String>,
    /// The variant's main component, lowered.
    pub root: IrNode,
}

/// Component properties wired to a layer of a definition.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct IrBind {
    /// The text property that sets its characters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub text: Option<String>,
    /// The boolean property that shows it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub visible: Option<String>,
}

/// Accessibility roles the emitters understand.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum IrRole {
    Button,
    Link,
    /// A heading ([`IrSemantics::level`], default 2).
    Heading,
    Image,
    TextField,
    List,
    ListItem,
    Navigation,
    Header,
    Footer,
    Main,
    Section,
    /// Interactive widgets drawn by the design, said to assistive technology: ARIA roles on the
    /// web, traits in SwiftUI, semantics roles in Compose.
    Checkbox,
    Radio,
    Switch,
    Tab,
    MenuItem,
    Slider,
    Dialog,
    /// Decorative: hidden from assistive technology.
    Presentation,
}

impl IrRole {
    /// A control drawn from layers: one accessible element, its parts merged.
    pub fn is_widget(self) -> bool {
        matches!(
            self,
            IrRole::Checkbox | IrRole::Radio | IrRole::Switch | IrRole::Tab | IrRole::MenuItem | IrRole::Slider
        )
    }
}

/// Role and label (docs/12 F9 semantics).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct IrSemantics {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub role: Option<IrRole>,
    /// Accessible name (`aria-label`, `accessibilityLabel`, `contentDescription`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub label: Option<String>,
    /// Heading level 1–6.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub level: Option<u8>,
}

/// Kinds of [`IrNote`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum IrNoteCode {
    /// Children are positioned by hand; the frame should use auto layout.
    AbsoluteLayout,
    /// Something the IR cannot carry exactly (e.g. skew).
    Approximation,
    /// Geometry or content that is missing; a placeholder stands in.
    Placeholder,
}

/// A hint attached to a node, emitted as a code comment.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct IrNote {
    pub code: IrNoteCode,
    pub message: String,
}
