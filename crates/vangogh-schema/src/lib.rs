//! The vanGogh document schema.
//!
//! Every type here is the single source of truth for three consumers:
//! Rust (serde), TypeScript (`ts-rs`, exported to `packages/engine/src/generated`) and
//! JSON Schema (`schemars`, used for command/AI tool definitions).
//!
//! JSON uses camelCase field names; enums use lowercase/camelCase string tags.

pub mod component;
pub mod cow_map;
pub mod devices;
pub mod document;
pub mod effect;
pub mod fractional;
pub mod guides;
pub mod ids;
pub mod layout;
pub mod node;
pub mod paint;
pub mod semantics;
pub mod shapes;
pub mod styles;
pub mod text;
pub mod variables;
pub mod vector;

pub use component::{
    ComponentData, ComponentPropertyDefinition, ComponentPropertyReferences, ComponentPropertyType,
    ComponentPropertyValue, DetachedFrom, DocumentationLink, InstanceData, LibraryRef, PreferredValue,
    PreferredValueType, SlotSettings, override_key, override_path, parse_override_key, split_property_key,
    variant_name, variant_values,
};
pub use cow_map::CowMap;
pub use devices::{DEVICE_PRESETS, DevicePreset, default_preset, display_device, preset_by_id, preset_for_width};
pub use document::{ColorProfile, DOCUMENT_FORMAT, Document, DocumentData, EnabledLibrary};
pub use effect::{Effect, MAX_EFFECT_PX, MAX_EFFECTS};
pub use fractional::FractionalIndex;
pub use guides::{
    GridAlign, GridPattern, Guide, GuideAxis, LayoutGrid, MAX_GUIDES, MAX_LAYOUT_GRIDS, grids_css, parse_grids_css,
};
pub use ids::{NodeId, ParseNodeIdError, ROOT_ID};
pub use layout::{
    AutoLayout, Constraint, Constraints, CrossAlign, GridLine, GridTrack, GridTracks, LayoutItem, LayoutMode,
    MAX_GRID_TRACKS, MAX_LAYOUT_PX, MainAlign, Padding, Sizing,
};
pub use node::{
    ArcData, BlendMode, BooleanData, BooleanOperation, Device, ExportFormat, ExportSetting, LineCap, LineData,
    MAX_BINDINGS, MAX_DASHES, MAX_EXPORT_SETTINGS, MAX_PAINTS, MIN_DASH_PATTERN, MaskType, Node, NodeKind,
    POLYGON_POINTS_MAX, POLYGON_POINTS_MIN, PageData, PolygonData, STAR_INNER_RADIUS, ScreenMeta, StrokeAlign,
    StrokeCap, StrokeJoin, StrokeStyle, StrokeWeights, TextAlign, TextData, TextResize,
};
pub use paint::{
    Color, ColorStop, GradientKind, IMAGE_FILTER_NAMES, ImageFilters, ImageScaleMode, MAX_GRADIENT_STOPS,
    MAX_IMAGE_SIDE, Paint, image_placement, is_blob_hash, paints_css, parse_paints_css, split_top_level,
};
pub use semantics::{LayoutDirection, Role, Semantics};
pub use shapes::{
    EndCap, RingRect, cap_path, ellipse_arc_path, polygon_points, side_dash_lines, smooth_rect_path, stroke_ring,
};
pub use styles::{StyleData, StyleRefs, StyleType, TypeStyle};
pub use text::{
    ListKind, MAX_LIST_INDENT, MAX_TEXT_LEN, MAX_TEXT_RUNS, ParagraphStyle, TextAlignV, TextCase, TextDecoration,
    TextDecorationStyle, TextLength, TextRun, TextStyle, VerticalTrim,
};
pub use vangogh_geometry::{Affine, Rect, Size, Vec2};
pub use variables::{
    AliasType, BindableField, CodeSyntax, CollectionData, MAX_MODE_NAME, MAX_MODES, MAX_VARIABLES_PER_COLLECTION,
    ModeId, VariableAlias, VariableData, VariableMode, VariableScope, VariableType, VariableValue, bindable_field,
    check_group_name,
};
pub use vector::{
    HandleMirror, MAX_VECTOR_SEGMENTS, MAX_VECTOR_VERTICES, MAX_VERTEX_RADIUS, VectorNetwork, VectorRegion,
    VectorSegment, VectorVertex, WindingRule,
};
