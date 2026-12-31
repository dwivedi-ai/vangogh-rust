# 07 — Layout Engine

Crate: `vangogh-layout`. Responsible for **constraints**, **auto layout** (flex-style and grid), and
**layout grids**. Must be fast (incremental), deterministic (same input, same output on every
platform), and **map faithfully to CSS** for handoff and code generation.

## Model

Layout properties live on two traits (see [03](03-document-model.md)):

```rust
pub struct AutoLayout {                      // on a container
    pub mode: Horizontal | Vertical | Grid,
    pub wrap: bool,                          // flex modes only
    pub gap: Spacing,                        // Fixed(f32) | Auto (space-between)
    pub cross_gap: f32,                      // row gap when wrapping
    pub padding: Sides<f32>,
    pub main_align: Start | Center | End | SpaceBetween,
    pub cross_align: Start | Center | End | Baseline | Stretch?,  // Stretch is per child via Fill
    pub wrap_content_align: Start | Center | End | SpaceBetween,   // align-content for wraps
    pub sizing: Axes<Fixed | Hug>,            // container's own sizing
    pub strokes_in_layout: bool,
    pub reverse_z: bool,                     // canvas stacking: first item on top
    pub grid: Option<GridTracks>,            // rows/cols: Fixed(px) | Fr(f32) | Hug, gaps
}

pub struct LayoutChild {                     // on each child
    pub sizing: Axes<Fixed | Hug | Fill>,
    pub min: Axes<Option<f32>>, pub max: Axes<Option<f32>>,
    pub absolute: bool,                      // ignore auto layout, use constraints
    pub constraints: Axes<Min | Max | MinMax | Center | Scale>,
    pub grid_place: Option<GridPlacement>,   // row/col start + span
    pub align_self: Option<Align>,           // grid / cross-axis override (P1)
}
```

## Semantics (one sentence each)

- **Fixed:** the node keeps its stored size.
- **Hug:** a container sizes to its content plus padding. Text with auto width or height hugs its text.
- **Fill:** a child takes an equal share of the remaining main-axis space (like `flex: 1 1 0`) or
  stretches on the cross axis.
- **Gap = Auto:** extra space is distributed between children (`justify-content: space-between`).
- **Min/max** clamp after fill distribution. Freed space is redistributed iteratively (CSS-like).
- **Wrap:** children flow into lines. `cross_gap` separates lines. Fill on the main axis in wrap
  mode fills the line.
- **Absolute children** are skipped by the flow and positioned by constraints relative to the
  container's frame.
- **Hidden children** take no space.
- **Baseline:** horizontal stacks can align the first baselines of text children (and of
  containers via their first text descendant).
- **Grid:** tracks are fixed px, `fr`, or hug (content max). Children are placed by explicit
  placement or auto-flow (row-major). Spans are supported.

## Constraints (non-auto-layout parents)

When a parent **frame** is resized, each child updates per axis:

| Constraint | Effect on resize |
|------------|------------------|
| Left / Top (Min) | Keeps distance to the start edge |
| Right / Bottom (Max) | Keeps distance to the end edge |
| Left & Right (MinMax) | Keeps both distances, so the child stretches |
| Center | Keeps offset from center |
| Scale | Position and size scale proportionally |

Groups are transparent to constraints: their children use the group's parent frame. Constraints
apply only to **user resize** of the parent and are computed as part of the resize transaction
(stored results), whereas auto layout is **continuous** (derived every time). This mirrors Figma
and avoids drift.

## Algorithm

Two-pass, bottom-up measure then top-down arrange, with caching:

1. **Measure (bottom-up):** for each dirty container, compute intrinsic sizes of children (text
   uses `vangogh-text` measurement with the available width), then the container's hug size.
2. **Arrange (top-down):** resolve fill and min/max distribution, alignment, and wrap lines.
   Assign final positions and sizes into the derived scene.
3. **Dirty propagation:** a change marks the node dirty. Dirtiness bubbles up only through
   hugging ancestors (a fixed-size ancestor stops the bubble) and flows down only to fill
   children. This keeps typical edits O(depth + siblings).
4. **Measure cache:** keyed by `(node, available_size, content_version)`.

Implementation choice: write the **flex solver ourselves**. It is small (around 1–2k lines), and
Figma semantics (hug, strokes in layout, canvas stacking, baseline via text descendants) differ
enough from CSS that adapting a general engine costs more than it saves. Evaluate **Taffy** for
grid track sizing in Phase 4. If adopted, wrap it behind our grid API.

## Editing behavior (in `vangogh-editor`)

- **Add auto layout** (`Shift+A`) to a selection: infer direction from arrangement (mostly
  horizontal or vertical), gap from the median spacing, padding from bounds, and order from
  position. Wraps the selection in a new frame if needed.
- Reorder by dragging within a stack, with an insertion line. Dragging out detaches to absolute
  or another parent (Ctrl/Cmd to keep it from snapping into stacks).
- Resizing a hug container on canvas switches it to fixed. Double-clicking a resize handle
  toggles hug.
- Fill on the parent's **main** axis while the parent hugs it would be circular: the command layer
  resolves it (the parent becomes fixed on that axis, like Figma). Fill on the **cross** axis of a
  hugging parent stretches the child to the line the other children size (CSS `align-self:
  stretch`), so the parent keeps hugging.

## Layout grids (visual guides)

- Types: **columns**, **rows**, **uniform grid** (square cells).
- Column/row options: count (or auto), width (for left/center/right alignment), gutter, margin,
  alignment (stretch/left/center/right/top/bottom).
- Multiple grids per frame, styleable (grid styles) and bindable to variables.
- Used by snapping, and children can constrain to grid columns (P2: "snap child to columns" with
  span metadata, which also helps code export).

## CSS mapping (for handoff and code export)

| Ours | CSS |
|------|-----|
| Horizontal / vertical | `display:flex; flex-direction: row/column` |
| Wrap | `flex-wrap: wrap; row-gap` |
| Gap fixed / auto | `gap` / `justify-content: space-between` |
| Padding | `padding` |
| main_align / cross_align | `justify-content` / `align-items` (baseline → `baseline`) |
| Child Fill (main) | `flex: 1 1 0; min-width: 0` |
| Child Fill (cross) | `align-self: stretch` |
| Hug | `width: fit-content` / auto |
| Absolute child | `position: absolute` + insets from constraints |
| Grid | `display:grid; grid-template-*`, `grid-row/column: span n` |
| Min/max | `min-width` / `max-width`… |
| Strokes in layout | `box-sizing` + border vs outline |

A **conformance test suite** renders a set of layouts with our engine and with a headless browser
using the generated CSS, and compares boxes. This keeps "what you design is what ships" honest.

## Decision: grid track sizing without Taffy (P4.3, 2026-10-08)

Implemented in `crates/vangogh-layout` (flex, grid, constraints, CSS mapping, conformance suite;
see its README). **Taffy (0.14) was evaluated and not adopted** for grid track sizing: it computes
in `f32` (we need deterministic `f64`), and its grid drives child layout through its own tree
traits, sizing modes and caches, so our Figma-semantics items (hug, strokes in layout, baselines
via text descendants) would need a second representation and dirty-tracking scheme. Our tracks are
only `Fixed(px)` → `<length>`, `Hug` → `max-content` and `Fr(f)` → `minmax(0, <f>fr)`, for which
CSS Grid § 11 reduces to ~150 lines; the CSS conformance suite (headless Chrome, 44 fixtures,
0.5 px tolerance) verifies them. Intentional deviations from CSS are tabled in the crate README.
