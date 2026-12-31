# A waiting suggestion froze the page for a minute (2026-12-21)

## What happened

A file with 10,275 layers had a waiting Codex suggestion (1,662 changes; 25,740 staged ops
with the derived ones). Opening the file froze the tab for 60 s; clicks did nothing. A
headless Chrome profile put 59.2 s of it in the canvas engine's `setPreview`.

## Cause

`vangogh_set_preview` (crates/vangogh-wasm) split the ops into "sets on layers the document
has" and "the rest", and applied the sets after the rest, so drags could re-send positions
cheaply. That reorders a suggestion:

- The suggestion set a property on layer 98:211 and later deleted it. Moved after the delete,
  the set was refused, so the whole sets transaction failed.
- `apply_lenient` then applied every set as its own transaction: 12,194 transactions at about
  5 ms each (each derives geometry across the document): 59 s.
- Even when nothing is refused, a different order is a different result: the result differed
  from the suggestion's own in 104 layers. A main's layer hidden before an instance of the main
  is made keeps its place in the instance; hidden after, it keeps the place the instance's own
  layout gave it. The one-by-one fallback lost more: 1,708 layers differed.

## Fix

- The ops keep their order. Only the property sets that end the list are per-frame; a drag
  lists its moves first, then the positions (`reparentOps`, `duplicateOps`).
- A reused preview must set again exactly the same properties (layer and path) as the last
  call; before, the same layers were enough, so a dropped change stayed drawn.
- A refused op is skipped: the ops before it go in as one transaction and the rest is tried
  again. Each refusal costs one pass, not each op.

Tests that failed before the fix (crates/vangogh-wasm/src/tests.rs): the hidden layer keeps its
place (40 px off before), set-then-delete in one pass (51 before), one refused change costs one
more pass (51 before), a dropped change isn't drawn (stayed blue before).

## Measured

| | Before | After |
|---|---|---|
| Native replay, that file and suggestion (read only) | 58.6 s, 1,708 layers wrong | 0.41 s, exact |
| Same, after a person deletes a layer the suggestion edits | 61 s | 0.56 s |
| Made-up file (10k layers) in Chrome, `setPreview` during load | 15.7 s (worst task 16.1 s) | 0.9 s |
| Made-up file, canvas after load | | identical to before, pixel for pixel |
| Drag a column into another screen, `setPreview` per frame | 0.22 ms | 0.28–0.34 ms |
| Alt-drag a copy into another screen, per frame | 3.4 ms | 3.5 ms |

The "after" Chrome runs used the dev build (Vite, React in development mode).

## What else was slow, and its fix (2026-12-22)

The first version of this note said a drag into another frame had "frames of 300 ms and more".
That was wrong: it was measured with software drawing. On the real GPU the release had a median
of 16.7 ms, 95% of frames within 67 ms, and a worst of about 300 ms.

1. **Vector outlines** were computed again for every layer on every frame. The renderer keeps
   them until the layer's network or box changes (`VECTOR_PATHS`, crates/vangogh-render).
2. **Live auto layout** sent a whole chain of frames as JSON on every pointer move (637 KB on the
   test file). The layout module keeps the chain; a move sends the layers that changed
   (`Subtree`, crates/vangogh-layout-web; `KeptChains`, relayout.ts).
3. **An edit in a main component** copied every instance of every main around it anew. What
   changed now travels through nested mains as a delta, like it did for direct instances
   (`nested_delta`, crates/vangogh-doc/src/instances.rs). A component set brings its variants'
   instances up to date only when its name changes: nothing else of it is theirs.
4. **A shown suggestion** was one preview with everything else: sent whole and built whole when an
   agent staged a step, when anyone edited anything, and on every move of a drag that changes the
   tree. The engine now keeps it as a document of its own (`Suggestion`, crates/vangogh-wasm).
   Steps staged later go on top. An edit that touches none of its layers is applied to it too;
   any other edit builds it again, so it is always what its ops make of the document. A drag is a
   small preview on top of it.
5. **The outlines over a suggestion** covered the changes of all pages on every page (wrong, and
   slow), and were drawn again on every move of a drag. They show the page's own, and are drawn
   again when the suggestion or the document changes.

A waiting suggestion isn't restaged on the server as people edit, and needs no fix: accepting it
replays its own ops on the document as it is then and lays it out there (`Draft`,
crates/vangogh-doc/src/draft.rs).

## Measured (2026-12-22)

Made-up file: 10,179 layers, 65 components, 3,353 instances, with a script-made suggestion
(no AI). Chrome on the laptop's GPU. The rows marked * ran on battery, which is about 30% slower
than on mains; before and after ran in the same state.

| | Before | After |
|---|---|---|
| Drag a column into another screen, 95% of frames within | 67 ms | 17 ms |
| Alt-drag a copy, 95% of frames within | 33 ms | 17 ms |
| Edit in a main component, median (worst) of 40 * | 3.45 ms (9.7 ms), measured a day earlier | 0.19 ms (2.6 ms) |
| Edit a main placed in another with 5,000 instances (budget: 16 ms) | 51–63 ms | 11.7 ms |
| Live run of 85 steps, page blocked in all * | 18.8 s, up to 390 ms a step | 6.5 s, about 80 ms a step |
| Edit outside the suggestion shown, page blocked * | 1,030 ms | 175 ms |
| Edit of a layer the suggestion changes, page blocked * | 1,050 ms | 810 ms |
| Drag a layer into a screen over the suggestion, 95% of frames within * | 367 ms | 17–33 ms |
| The same drag, page blocked in all * | 14.0 s | 0.35 s |

Drawn pixels: a suggestion kept through edits, or built up over a live run, is identical to the
one after a reload and to the old build's (600,850 pixels, 0 differ).

Firefox 162 (headless, its own profile): draws the same, two layers dragged and a copy
Alt-dragged at 33 ms or better for 95% of frames, an edit outside the suggestion 117 ms at worst,
Review opens.

Checks: all performance budgets, the tests of the document, engine, renderer, layout, commands
and server crates, all web tests, eight browser suites (draft-hits, large-review, move, components,
autolayout, ai, interact-ai, parity), 10,000 random edit sequences over nested
components, and 900 random edits under a suggestion compared with building it again.

## Open issues (accepted by the owner on 22 December, to fix later)

1. **A drag starts with one pause** of about 93 ms on the 10,179-layer file: the chain is sent once
   and the engine builds the lifted layers' preview once.
2. **Changing a layer the suggestion itself changes** still builds the suggestion again: about
   810 ms on this file, on battery. The editor refuses such an edit by hand while the After view
   shows, so it comes from an agent or another tab.
3. **The selection box sits a little off** after a drop into a screen whose layout the suggestion
   changes. Likely: the engine lays the screen out again, the editor's own copy of the After view
   doesn't. The old build does the same.
4. **Undoing a drop of two layers selects one of them.** The old build does the same.
5. **Edges of small shapes can shimmer faintly on heavy pages.** One-pixel rows differ (up to 47 of
   255) between the engine's two ways to draw a frame: directly, or through its off-screen snapshot
   when a page is heavy. Frames near the 8 ms limit can alternate. Not the surface's orientation,
   the level of detail or rounding; the cause isn't known.
6. **An override edited on an instance inside a main** still builds that main's instances again
   whole, so it is slower than other edits in a main.

Not tested: the owner's own file with this build, and a run with a real AI.
