# 03 — Document Model

The document model is the most important design decision in the system. Multiplayer, undo,
plugins, code export, and AI editing all depend on it. It lives in `vangogh-schema` (types) and
`vangogh-doc` (store, ops, validation).

## Core shape

A document is a **flat, normalized map of nodes keyed by ID**. Tree structure is expressed by
`parent` pointers and a **fractional index** string for sibling order. Nothing else is structural.

```rust
pub struct Document {
    pub format: String,                        // "vangogh/0"
    pub nodes: CowMap<NodeId, Arc<Node>>,      // everything: root, pages, layers, and the design
                                               // system (Definitions subtree, D27)
    pub derived: Option<u32>,                  // derive rules the stored geometry is current with
}

pub struct NodeId { pub session: u32, pub counter: u32 }   // "12:345" — unique without coordination
pub struct FractionalIndex(String);                        // e.g. "a0", "a0V", "a1" — insert between any two
```

Why this shape:

- **Flat map.** O(1) lookup, trivially diffable, easy to sync property by property.
- **Parent pointer + fractional index.** Reordering or reparenting is one `set`/`move` op that
  touches one node. Two users inserting siblings concurrently never conflict.
- **Session-scoped IDs.** Every client gets a session number from the server (or a random one
  offline), so it can mint IDs without round-trips.

## Node types

| Type | Purpose | Children |
|------|---------|----------|
| `Document` | Root | Pages, and at most one `Definitions` |
| `Definitions` | The file's design system (D27): not a page, not drawn; `Doc::pages()` leaves it out | Collections, styles, library components (D31) |
| `VariableCollection` | Modes and settings (`variableCollection`) | Variables |
| `Variable` | Type, value per mode (literal or alias), scopes, code syntax (`variable`) | — |
| `Style` | Paints, text settings, effects or grids (`style`) | — |
| `Page` | Infinite canvas; background color; flow starting points | Top-level nodes |
| `Frame` | Container with fills, clipping, auto layout, layout grids, constraints for children. A top-level frame is a **screen** and carries `screen: { device: Desktop \| Tablet \| Phone \| Custom, preset_id, variant_of: Option<NodeId> }` | Any |
| `Group` | Transparent grouping; bounds = union of children; no own fills | Any |
| `Section` | Large organizational region on canvas (not a layout container); dev status | Any top-level-ish |
| `Rectangle`, `Ellipse` (with arc data), `Polygon`, `Star`, `Line` | Parametric shapes | — |
| `Vector` | Vector network (see Geometry) | — |
| `BooleanOp` | Union / subtract / intersect / exclude of children, evaluated live | Shapes/vectors |
| `Text` | Rich text (see [09](09-text-and-typography.md)) | — |
| `Component` | Main component: a frame plus `component` (description, links, property definitions) | Any but mains (none nested, Figma) |
| `ComponentSet` | Variant components; declares their properties; a variant's values are its name (`Size=lg, State=hover`) | Components |
| `Instance` | A frame plus `instance` (componentId, property values, overrides) | Its **materialized** layers (D28), each with `instanceSource`; slot frames hold the instance's own |
| `Slice` | Export region | — |

Images are **paints** (fills) on shapes, not node types, which matches Figma's model. Video fill is P2.

## Properties as traits (mixins)

Nodes are a common header plus optional property groups. In Rust this is a `Node { header,
kind: NodeKind }` enum whose variants embed the trait structs they support.

| Trait | Fields (abridged) | Applies to |
|-------|-------------------|------------|
| **Header** | `id, kind, parent, index, name, visible, locked, created_by` | All |
| **Transform** | `transform: Affine (relative to parent)`, `size: (w, h)` | All scene nodes |
| **Blend** | `opacity, blend_mode, is_mask, mask_type (alpha / vector / luminance)` | All scene nodes |
| **Geometry** | `fills: Vec<Paint>, strokes: Vec<Paint>, stroke_weight (uniform or per side), stroke_align (inside/center/outside), stroke_cap, stroke_join, miter_limit, dash_pattern` | Shapes, frames, text, vectors |
| **Corners** | `corner_radius (uniform or 4 values), corner_smoothing (0–1)` | Rect, frame, component, instance, polygon, star |
| **Effects** | `effects: Vec<Effect>` (drop shadow, inner shadow, layer blur, background blur; noise, texture, glass later) | All scene nodes |
| **Container** | `clips_content, layout_grids, auto_layout: Option<AutoLayout>, expanded (UI only)` | Frame, component, instance, section |
| **LayoutChild** | `sizing_h / sizing_v (fixed / hug / fill), align_self, absolute_position, grid placement, min/max w/h, constraints (h, v)` | Children of frames |
| **Export** | `export_settings: Vec<ExportSetting>` | All scene nodes |
| **Prototype** | `reactions: Vec<Reaction>, overflow_scroll, fixed_on_scroll` | Frames and descendants |
| **Bindings** | `boundVariables {propPath → variable}`, `styles {fill, stroke, text, effect, grid}`, `explicitVariableModes {collection → mode}` (also on pages) | All scene nodes (styles may bind their own values) |
| **Component** | `component {description, documentationLinks, componentPropertyDefinitions}`; layers of a main: `componentPropertyReferences {visible, characters, mainComponent, slot}` | Component, ComponentSet |
| **Instance** | `instance {componentId, componentProperties, overrides {"a;b": [paths]}, isExposedInstance}`; its layers: `instanceSource [ids]` | Instance |
| **Library** | `library {fileKey, key, version}` (D31) | Definitions items, library components |
| **Semantics** | `semantics {role, level, label, description, alt, intent, codeLink}` (see [12](12-ai-native-foundations.md)), `layoutDirection` (ltr/rtl, absent = inherit) | All scene nodes |
| **PluginData** | `Map<namespace, Map<key, String>>` | All |

### Paint

```rust
pub enum Paint {
    Solid    { color: Color, opacity: f32, visible: bool, blend: BlendMode },
    Gradient { kind: Linear | Radial | Angular | Diamond, stops: Vec<Stop>, transform: Affine, .. },
    Image    { hash: AssetHash, scale_mode: Fill | Fit | Crop | Tile, transform: Affine,
               filters: ImageFilters /* exposure, contrast, saturation, temperature, tint, highlights, shadows */, .. },
    Video    { .. } // P2
}
pub struct Color { r: f32, g: f32, b: f32, a: f32 }   // linear-light floats; doc has a color profile (sRGB | Display P3)
```

### Geometry (vectors)

- Parametric shapes store parameters (e.g. star `point_count`, `inner_radius`) and generate paths.
- `Vector` stores a **vector network**: vertices, segments (with tangent handles), and regions
  (with fill rules and per-region fills), as in Figma. This is more flexible than SVG paths.
  Vertices can be shared by more than two segments.
- Per-vertex corner radius, stroke cap per endpoint (arrows), and handle mirroring modes
  (none / angle / angle+length).
- Derived: `fill_geometry` and `stroke_geometry` paths are computed and cached, not stored.
- **As built (P3.1, `vangogh-schema/src/vector.rs`):** `Node.vector = { vertices: [{x, y, mirror?}], segments:
  [{start, end, tangentStart, tangentEnd}], regions: [{windingRule, loops: [[segment…]]}] }` in the
  layer's local pixels. Tangents are offsets from their vertex (both zero = straight). Strokes follow
  chains (end point → junction), fills use the regions, or every chain implicitly closed when there are
  none. The stored network's bounds are (0,0)–size; resizing stretches it (decision D12). Per-vertex
  radius, per-end caps and per-region fills are not stored yet.

## Operations

There are only **four op kinds**. Everything else, including high-level commands, compiles to these.

```rust
pub enum Op {
    Create { id: NodeId, node: Node },                         // parent + index are inside node header
    Delete { id: NodeId },                                     // deletes subtree
    Set    { id: NodeId, path: PropPath, value: Value },       // property-level, e.g. "fills", "auto_layout.gap"
    Move   { id: NodeId, parent: NodeId, index: FractionalIndex },
}
// Variables, styles and components are nodes too (D27): the same four kinds cover them.

pub struct Transaction {
    pub id: TxId,
    pub ops: Vec<Op>,
    pub actor: Actor,          // User(id) | Plugin(id) | Agent(id, run_id) | System
    pub label: String,         // "Align left", "Paste", "Apply auto layout"
    pub origin: Origin,        // Local | Remote | Undo | Redo | Migration
    pub timestamp: i64,
}
```

### Rules

- **Property granularity.** `Set` targets a property path. Lists that people edit as a unit
  (`fills`, `effects`, `stops`) are replaced whole. This keeps semantics simple and conflict
  resolution predictable.
- **Validation** before apply: type check against schema, ranges (opacity 0–1), structural
  validity (no cycles on `Move`, allowed parent/child kinds, instances' children not directly
  editable), and referenced IDs exist.
- **Inverse ops** are computed at apply time and stored with the transaction for undo.
- **Invariants checker** (debug builds and tests) verifies the whole document after every
  transaction.

### Undo / redo

- Per-user undo stack of transactions with inverses.
- Undo produces a **new** transaction (origin `Undo`) that re-sets the previous values. In
  multiplayer it only reverts your own changes and skips properties others have since changed
  (configurable).
- Interactions coalesce. A drag is one undo step, and typing in a text node coalesces by word or
  pause.
- Selection changes are not undoable by default but are restored with the transaction they
  belonged to.

## Derived scene (never persisted)

`vangogh-scene` turns the document into what the renderer, hit-tester, and inspector use:

1. **Variables, styles and instances are not derived here.** Like auto layout (D15), they are
   stored: `Doc::apply` resolves bound variables (D29), copies style values to their users and
   propagates main components into their materialized instances (D28) in the same transaction,
   in that order, before layout. What follows sees plain nodes.
2. **Layout direction** (`layoutDirection`, inherited) is resolved per node for auto layout.
3. **Layout.** Auto layout and constraints are solved, producing final sizes and positions
   ([07](07-layout-engine.md)).
4. **World transforms and bounds.** Absolute transform, render bounds (including strokes and
   effects), and the spatial index.
5. **Geometry caches.** Fill and stroke paths, boolean results, text layout.

Each stage tracks dirty sets so a change to one node does work proportional to its affected area,
not the document size.

## Querying

`vangogh-doc` ships a query engine used by the UI, plugins, and AI (built in P4.6):

- `find(predicate)`, `children`, `ancestors`, `subtree`, and `query(Query)` (name / kind / text /
  visibility filters plus an optional selector) — what the AI's `find_layers`, vangogh-mcp and
  `vangogh find` use.
- A **selector syntax** (CSS-like, `vangogh_doc::Selector`; `Doc::select(sel, within, limit)`):
  - types `Page Screen Frame Group Rectangle|Rect Ellipse Text Line Polygon Star Vector Boolean
    Shape *`, ids `#3:17`;
  - attributes `[attr]` (set: not false/0/empty), `= != ^= $= *= ~=` with an `i` flag, `< <= > >=`
    for numbers (equal at the panel's two decimals). Shortcuts: `id name kind visible locked
    opacity x y width|w height|h rotation text font fontSize fontWeight fill stroke image
    autoLayout device`; multi-valued ones (fonts and sizes of a text's ranges, fills) match when
    any value does; colors compare as normalized hex. Any other attribute is a property path into
    the layer's JSON (`[text.align=center]`, `[autoLayout.gap>=8]`), fanning out over arrays
    (`[fills.type=image]`); unknown first segments are an error that lists the properties;
  - combinators `A B`, `A > B`, `A + B`, `A ~ B` over document order (bottom to top = auto
    layout flow order); pseudo-classes `:visible :hidden :locked` (ancestors count),
    `:mask :empty :first-child :last-child :only-child :not(…) :is(…) :has(…)` (relative:
    `:has(> Text)`, `:has(+ Rect)`); lists `A, B`.
  - Parse errors carry a byte offset and say what was expected. ~20 ms over 100k layers.
  - Phase 5 adds `Instance`/`Component` types and `component`, `variant.*`, `style`, `var`
    attributes on top of the same engine (5.8). Walks from the root cover the pages only;
    `Definitions` is searched through `within`.
- **Reverse indexes** (`Doc::users_of(&Ref)`, `Doc::refs()`), kept exact by every op: layers by
  font family (base style and ranges) and by image blob; instances by main (`Ref::Component`),
  bindings and aliases by variable (`Ref::Variable`), style links (`Ref::Style`), explicit modes
  by collection (`Ref::Collection`). They also refuse deleting a definition still in use.

## File format

- **Container:** a zip-like archive (`.vangogh`), or a directory form for development.
  - `document.bin`: postcard-encoded document snapshot, schema-versioned header.
  - `blobs/<sha256>`: images and embedded fonts, content-addressed and deduplicated.
  - `thumbnails/`: page and file previews.
  - `meta.json`: human-readable header (name, version, pages, created/updated).
- **JSON form** (`.vangogh.json`) for debugging, diffs, and tests. It round-trips losslessly.
- **Schema versioning:** each release has a schema version. Migrations are ordered pure functions
  `vN → vN+1`, run on load, and tested with fixtures from every previous version.
- **Forward compatibility:** unknown properties are preserved on load and save.

## Copy / paste

- Internal clipboard: a serialized subtree plus referenced styles, variables, and components, with
  an ID remap on paste. Components pasted into another file become remote-library references
  when available, otherwise local copies.
- External formats written: `image/png`, `image/svg+xml`, `text/plain` (text content or names),
  `text/html` with embedded data (so paste between tabs and files works).
- External formats read: images, SVG, plain text (creates a text node), HTML subset (P2).
