//! # vangogh-layout
//!
//! vanGogh's layout engine (docs/07): Figma-style **auto layout** (horizontal / vertical stacks with
//! wrap, and grids), **constraints**, and a faithful **CSS mapping** that a conformance suite
//! checks against headless Chrome. Standalone (no dependencies), deterministic, incremental.
//!
//! ```
//! use vangogh_layout::*;
//!
//! let card = LayoutStyle {
//!     sizing: Axes::splat(Sizing::Hug),
//!     layout: Some(AutoLayout {
//!         mode: LayoutMode::Horizontal,
//!         gap: Gap::Fixed(8.0),
//!         padding: Sides::all(12.0),
//!         cross_align: Align::Baseline,
//!         ..AutoLayout::default()
//!     }),
//!     ..LayoutStyle::default()
//! };
//! let title = LayoutNode::new(2, LayoutStyle { sizing: Axes::splat(Sizing::Hug), ..LayoutStyle::default() })
//!     .with_measure(Measure::Static(Measured { first_baseline: Some(15.0), last_baseline: Some(15.0), ..Measured::size(120.0, 20.0) }));
//! let icon = LayoutNode::new(3, LayoutStyle::fixed(16.0, 16.0));
//!
//! let mut tree = LayoutTree::new(LayoutNode::new(1, card).with_children(vec![icon, title])).unwrap();
//! tree.compute();
//! let l = tree.layout(NodeId(1)).unwrap();
//! // The icon has no baseline, so its bottom edge (16) sits on the title's baseline (15):
//! // the line is 16 above + 5 below the baseline.
//! assert_eq!((l.width, l.height), (12.0 + 16.0 + 8.0 + 120.0 + 12.0, 12.0 + 21.0 + 12.0));
//! assert_eq!(tree.layout(NodeId(2)).unwrap().y, 13.0);
//! assert_eq!(tree.layout(NodeId(1)).unwrap().first_baseline, Some(28.0));
//!
//! // Incremental: change one node, recompute only what depends on it.
//! let mut s = tree.style(NodeId(3)).unwrap().clone();
//! s.size.width = 24.0;
//! tree.set_style(NodeId(3), s).unwrap();
//! let stats = tree.compute();
//! assert_eq!(tree.layout(NodeId(1)).unwrap().width, 176.0);
//! assert!(stats.arranged <= 3);
//! ```
//!
//! ## Input model
//!
//! A tree of [`LayoutNode`]s (`id`, [`LayoutStyle`], optional [`Measure`], children). One
//! [`LayoutStyle`] per node holds both docs/07 traits:
//!
//! - **Container** ([`LayoutStyle::layout`] = `Some(`[`AutoLayout`]`)`): mode, wrap, gap
//!   (`Fixed` | `Auto` = space-between), cross gap, padding, main / cross / wrap-content alignment,
//!   strokes in layout, canvas stacking (`reverse_z`, paint order only: [`paint_order`]), grid
//!   tracks (`Fixed(px)` | `Fr(f)` | `Hug`) and gaps.
//! - **Child / own size**: [`LayoutStyle::sizing`] per axis (`Fixed` | `Hug` | `Fill` — one
//!   setting, like Figma, covering the container's own Fixed | Hug too), min / max, `absolute` +
//!   [`LayoutStyle::constraints`], `align_self` / `justify_self`, grid placement, `visible`,
//!   stroke widths, the resolved [`Direction`] (RTL mirrors how a container places its children;
//!   the caller resolves `inherit`), and the stored `position` / `size`.
//! - **Leaves** with a [`Measure`]: a static intrinsic size, or a callback (text) that receives the
//!   definite width / height when the layout has decided them ([`MeasureInput`]). Results are
//!   cached per node; replace the measure ([`LayoutTree::set_measure`]) when what a callback
//!   reads changes.
//!
//! Node kinds follow from the style: auto-layout container; measured leaf; or *plain* (a frame
//! without auto layout, a shape): its children are positioned by constraints.
//!
//! **Groups are transparent.** The document model should not create a layout node with layout
//! semantics for a group: in an auto-layout parent a group is one item, so pass it as a plain
//! node with `Fixed` sizing and its union bounds as `size`, with its children at their stored
//! positions relative to it. Constraints of a group's children refer to the group's nearest frame
//! ancestor; when that frame is resized, compute them with [`apply_constraints`] against the
//! frame's rects (in a coordinate space shared by the frame and the children).
//!
//! ## Output
//!
//! [`Layout`] per node: `x`, `y` relative to the parent's top-left corner (its outer edge; for the
//! root: its stored position), `width`, `height`, and first / last baselines relative to the
//! node's top when known. Hidden nodes keep their stored position and their own size.
//!
//! ## Semantics (docs/07)
//!
//! - **Fixed** keeps the stored size; **Hug** sizes a container to content + padding (a measured
//!   leaf to its measurement); **Fill** takes an equal share of the free main-axis space
//!   (`flex: 1 1 0`) or stretches on the cross axis. Min / max clamp after distribution; violations
//!   are frozen and the remaining space redistributed (CSS Flexbox § 9.7). Fixed and Hug items
//!   never shrink (overflow is allowed, as in Figma).
//! - **Wrap** breaks lines greedily by hypothetical sizes + the minimum gap; Fill fills its line;
//!   cross-axis Fill stretches to its line; lines are aligned by `wrap_content_align`.
//! - **Baseline** alignment (horizontal stacks) aligns first baselines; containers report the first
//!   baseline of their first descendant that has one (Figma's "first text descendant"); items
//!   without a baseline align their bottom edge.
//! - **Absolute** children are skipped by the flow and positioned by constraints relative to the
//!   container's frame. **Hidden** children take no space.
//! - **Grid**: CSS grid track sizing for `px` / `max-content` / `minmax(0, fr)` tracks, explicit
//!   placement and row-major sparse auto-flow, spans (see the `grid` module docs).
//! - **RTL** ([`Direction::Rtl`]): a container lays out as the mirror image of itself in LTR with
//!   its left / right insets and its children's left / right margins swapped (CSS `direction:
//!   rtl`); constraints, sizes and baselines are unaffected. See the README's "Right to left".
//! - **Strokes in layout**: the container's inside stroke insets content like a CSS border; each
//!   child's outside stroke takes space like a margin.
//! - Combinations Figma's UI forbids are still defined: main-axis Fill in a hugging parent acts as
//!   Hug; Fill under a non-auto-layout parent (or on the root) acts as Fixed; Hug on a node that
//!   cannot hug (a shape, a plain frame) acts as Fixed.
//!
//! ## Constraints (P4.1)
//!
//! [`apply_constraints`]`(old_parent, new_parent, child, constraints) -> Rect` is the pure resize
//! math (Min / Max / MinMax / Center / Scale per axis; see [`constraints`](crate::apply_constraints)
//! for the table). The command layer calls it when the user resizes a non-auto-layout frame and
//! stores the result. The engine applies the same math continuously, relative to *stored* sizes,
//! wherever a frame's computed size can differ from its stored size (a plain frame that is Fill in
//! an auto layout; absolute children of a hugging auto-layout frame), so there is no drift. Callers
//! that persist computed frame sizes must persist the children's computed rects with them.
//!
//! ## Algorithm and incremental relayout
//!
//! Two passes with caching, per docs/07 § Algorithm:
//!
//! 1. **Measure** (bottom-up, on demand): a node's border-box size given the sizes its parent
//!    imposes (`known` width / height). Cached per node, keyed by `(node, known sizes, content
//!    version)`; the version is implicit — invalidating a node clears its entries.
//! 2. **Arrange** (top-down): resolve fill, min/max, wrap and alignment; assign rects; descend only
//!    into children that are dirty or whose size changed. Unchanged subtrees keep their layouts
//!    (positions are parent-relative, so moving a subtree costs nothing).
//!
//! **Dirty propagation**: a content change marks the node and walks up, clearing caches, while the
//! parent's measurement can depend on the child's content — i.e. through hugging ancestors; it
//! stops at the first ancestor whose size cannot change (a "relayout boundary": Fixed, or Fill in
//! a fixed parent, or constraint-sized). A style change also re-arranges the parent. Relayout roots
//! are processed deepest first, and a root whose *baselines* changed (its size cannot) re-arranges
//! its parent too. Typical edits cost O(depth + siblings): a one-leaf edit in a 10k-node nested
//! document takes ≈ 10 µs (budget 4 ms; `cargo bench -p vangogh-layout`). A property test checks that
//! incremental relayout always equals a full layout, bit for bit.
//!
//! ## Determinism and rounding
//!
//! Plain `f64` arithmetic in a fixed order (no parallelism, no hash-order dependence, no fused
//! multiply-add), so the same input gives the same output on every platform, native and WASM.
//! **No pixel snapping**: results are unrounded; the renderer / exporter snaps if it wants to
//! (e.g. round edges, not sizes, so adjacent boxes stay adjacent). Non-finite inputs are sanitized
//! to 0 and negative sizes clamped to 0.
//!
//! ## Grid track sizing: why not Taffy
//!
//! Evaluated `taffy` 0.14 for grid track sizing (P4.3). Not adopted: (1) it computes in `f32`,
//! which breaks our `f64` determinism and loses precision on large canvases; (2) its grid
//! algorithm drives child layout through its own tree traits (`LayoutPartialTree`,
//! `LayoutGridContainer`, its sizing modes and caches), so our flex items with Figma semantics
//! (hug, strokes in layout, baselines via text descendants) would have to be re-expressed behind
//! its protocol with a second cache and dirty tracking; (3) we need only `px` / `max-content` /
//! `minmax(0, fr)` tracks, for which CSS Grid § 11 reduces to ~150 lines that the conformance
//! suite verifies against Chrome; (4) no new dependency in the WASM bundle.
//!
//! ## CSS
//!
//! [`css::to_html`] is the docs/07 CSS mapping as code; the conformance suite (`tests/conformance`)
//! lays out ≥ 25 fixtures with the engine and with Chrome and compares every box within 0.5 px.
//! Intentional deviations (Figma semantics CSS cannot express) are listed in the crate README.

#![warn(missing_docs)]

mod constraints;
pub mod css;
mod flex;
mod grid;
mod measure;
mod style;
mod tree;

pub use constraints::{Rect, apply_constraint_axis, apply_constraints};
pub use grid::{GridCell, GridGeometry, grid_positions};
pub use measure::{Measure, MeasureFn, MeasureInput, Measured};
pub use style::{
    Align, AutoLayout, Axes, Axis, Constraint, Direction, Gap, GridLine, GridPlacement, GridTracks, LayoutMode,
    LayoutStyle, MainAlign, Point, Sides, Size, Sizing, Stroke, StrokeAlign, Track,
};
pub use tree::{ConstraintEdit, Layout, LayoutError, LayoutNode, LayoutStats, LayoutTree, NodeId, paint_order};
