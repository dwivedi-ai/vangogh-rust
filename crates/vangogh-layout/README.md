# vangogh-layout

vanGogh's layout engine ([docs/07](../../docs/old-docs/07-layout-engine.md)): Figma-style auto layout
(horizontal / vertical stacks with wrap, and grids), constraints, and the CSS mapping used for
handoff. Standalone (no dependencies), deterministic `f64`, incremental. The API and the semantics
are documented in the crate docs (`cargo doc -p vangogh-layout --open`, or `src/lib.rs`).

```rust
let mut tree = LayoutTree::new(root)?;   // LayoutNode { id, style, measure, children }
tree.compute();                          // full layout the first time
tree.layout(id);                         // Layout { x, y, width, height, first_baseline, last_baseline }
tree.set_style(id, style)?;              // or set_measure / set_constraint_edit
tree.compute();                          // recomputes only what depends on the change
apply_constraints(old_parent, new_parent, child, constraints); // P4.1 resize math
css::to_html(&tree, tree.root());        // the docs/07 CSS mapping, as HTML
```

## Tests

| Command | What |
|---|---|
| `cargo test -p vangogh-layout` | unit tests per semantic (`tests/semantics.rs`), incremental relayout (`tests/incremental.rs`), constraint math and grid placement / track sizing (in `src/`), property tests (`tests/proptests.rs`), doctest |
| `PROPTEST_CASES=300000 cargo test --release -p vangogh-layout --test proptests` | longer property runs (random trees: no NaN / negative sizes; Fill children exactly fill a fixed container; incremental relayout equals a full layout, bit for bit; RTL is the exact mirror of LTR) |
| `cargo test -p vangogh-layout --test conformance -- --ignored --nocapture` (or `tests/conformance/run.sh`) | **CSS conformance**: every fixture in `tests/conformance/fixtures.rs` is laid out by the engine and, through `css::to_html`, by headless Chrome (`google-chrome --headless=new`; `VANGOGH_CHROME` overrides, Playwright's cached Chromium is the fallback). Every box's `getBoundingClientRect()` must match within 0.5 px. The page and a report land in `target/tmp/vangogh-layout-conformance/`. |
| `cargo bench -p vangogh-layout` | criterion: 10k-node nested auto layout, full and incremental |

**When to run the conformance suite.** It is `#[ignore]`d (it needs Chrome) and CI does not run
it, so run it by hand after any change to the layout engine (`src/flex.rs`, `src/grid.rs`,
`src/constraints.rs`, `src/measure.rs`, `src/tree.rs`), to `css::to_html` or to the fixtures, and before
claiming a layout behavior matches CSS. Update the "Last results" line below when you do.

Last results (2026-10-15, this machine): conformance **98/98 fixtures (46 LTR, their 46 RTL mirrors,
6 mixed-direction), 522 boxes, max deviation 0.015625 px** (Chrome's 1/64 px layout unit).
Bench (2026-10-08; 10 101 nodes, 5 levels): full layout **3.2 ms**; one leaf text changes width
**9.7 µs**; one card toggles visibility **8.0 µs**; page width change re-wrapping every section
**74 µs** (docs/14 budget for incremental relayout: 4 ms). RTL (2026-10-15) left `vangogh-bench`'s
`relayout` unchanged (interleaved before/after runs within noise).

## Right to left

`LayoutStyle::direction` (`Direction::Ltr` | `Rtl`, default LTR) is CSS `direction` for the
children an auto-layout container places. There is no `Inherit`: the caller resolves it (the
node's own setting, else its nearest ancestor's, else LTR) and passes every node its resolved
value. An RTL container lays out as the mirror image of the same container in LTR with its left /
right padding (and inside stroke) and its children's left / right margins swapped — which is what
Chrome does:

| | RTL |
|---|---|
| Horizontal stack | flows from the right inset; `start` / `end` / `center` / `space-between` mirrored |
| Vertical stack | cross-start is the right edge (`start` hugs the right inset); wrapped columns advance leftwards |
| Grid | column 0 is the rightmost, explicit column lines count from the right, `start` in a cell is its right edge; `GridGeometry::columns` stays in column order with physical left edges |
| Padding, strokes, margins | physical (`left` / `right`), as Figma and CSS's physical properties store them |
| Absolute children, children of plain frames | unchanged: Figma constraints are physical (Left / Right), like CSS `left` / `right` |
| Sizes, y, baselines, paint order | unchanged |

`css::to_html` writes `direction` where it differs from the parent's. A property test checks that
flipping every direction and swapping every left / right side mirrors each in-flow child exactly.

## Deviations from CSS

Figma semantics that CSS cannot express, and combinations the conformance suite therefore
excludes. `css::to_html` emits the closest CSS; real export must special-case these.

| Case | Engine (Figma semantics) | CSS |
|---|---|---|
| Negative gap | Items overlap by the gap | `gap` cannot be negative (export needs negative margins); `to_html` clamps to 0 |
| Fill on an axis where the parent hugs (Figma's UI forbids it) | Main axis: behaves like Hug. Cross axis: stretches to the line sized by the other items (and its own content) | `flex: 1 1 0` inside a `max-content` container uses the browser's intrinsic flex sizing; results differ |
| Baseline of a container | First item **that has a baseline**, in flow order (Figma: "first text descendant"); plain frames recurse into their children | The start-most item's baseline, synthesized from its border box if it has none; absolutely positioned children never provide one |
| Container without any baseline in a baseline row | Its bottom edge (synthesized) | Synthesized from its first item |
| Wrapping text as a grid item spanning Hug tracks, or a Hug flex item | One size contribution: the max-content size | Some steps use the min-content size (longest word), so spanning / shrinking cases can differ |
| Vertical wrap with a hugging width | Width = sum of the column lines | Chrome's intrinsic width of `column wrap` containers ignores the wrapping |
| Hug row with a Fill-height child whose width depends on its height (e.g. a vertical wrap) | Width measured with its content height | Chrome re-lays it out after stretching |
| Hug on nodes without content (shapes, plain frames), Fill on the root or under a non-auto-layout parent | Act as Fixed | Would collapse to 0 / not apply; `to_html` emits px |
| Hug child with a MinMax / Scale constraint | Content size, anchored at the (scaled) start | Same in `to_html` (`left` only), but not what `left` + `right` would do |
| Strokes in layout with a Center / Outside container stroke | Only the inside part insets the content; the rest is paint-only | `border` of the inside part (what `to_html` emits) |
| `Scale` constraint against a zero-size stored parent | Behaves like `Min` | Percentages of 0 |
| Hidden children | Keep their stored rect (still laid out internally) | `display: none` has no box |
| Text | Measured by the caller's `Measure` (vangogh-text) | The browser's font engine; export emits real text |
| Direction `inherit` | Not a value: the caller resolves it per node | `direction` inherits; `to_html` states it only where it changes |
| Text direction inside a leaf (bidi, alignment) | The caller's `Measure` / renderer; layout only mirrors box placement | The inherited `direction` also aligns inline text |
| Rounding | Unrounded `f64`; the caller snaps | Chrome rounds to 1/64 px |

Kept on purpose because CSS does it (and Figma output must match handoff): an `fr` factor sum
below 1 leaves space unused; `space-between` with one item, or with negative free space, packs at
the start; `center` overflows on both sides; Fixed and Hug items never shrink (`flex-shrink: 0`).

## Grid track sizing: own implementation, not Taffy

Evaluated `taffy` 0.14: it computes in `f32` (breaks `f64` determinism), and its grid drives child
layout through its own tree traits, sizing modes and caches, so our Figma-semantics items would
need a second representation and a second dirty-tracking scheme. Our tracks are only `px`,
`max-content` and `minmax(0, fr)`, for which CSS Grid § 11 reduces to ~150 lines (`src/grid.rs`),
verified against Chrome by the conformance suite. Details in the crate docs and docs/07.
