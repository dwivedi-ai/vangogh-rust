# 02 — Audit: canvas and frame pipeline

*Read-only audit, 2026-11-19, commit `c278e85`. Scope: everything between a pointer event and pixels, and how
document changes reach the renderer: `apps/web/src/editor/canvas/`, `packages/engine/src/`, `crates/vangogh-wasm`,
`crates/vangogh-render`, `crates/vangogh-layout-web`, the wasm build scripts and `apps/web/e2e/perf.mjs`.*

## Top five findings

1. **Every pan, zoom or hover event re-renders the whole overlay tree synchronously and writes localStorage.**
   - `CanvasViewport` subscribes to `viewport` (`CanvasViewport.tsx:217`) although it only reads it inside an
     event handler (`:469`). **(verified)**
   - About 20 overlay components subscribe to `viewport` too: SelectionOverlay.tsx:82, SmartHandles.tsx:27,
     ScreenHeader.tsx:47, Rulers.tsx:30, LayoutGrids.tsx:69, SectionLabels.tsx:18 and others (21 canvas files read
     it). One ScreenHeader renders per screen and per top-level component (`CanvasViewport.tsx:1053-1058`), each
     running `worldBounds` and rendering Radix menus.
   - The wheel handler calls `setViewport` on every event with no rAF coalescing (`CanvasViewport.tsx:329-341`).
     **(verified)**
   - `useEditor` is wrapped in zustand `persist` (`store.ts:190, 381`); persist writes after **every** `set`, so
     `setViewport` and `setHover` stringify and write localStorage each time (confirmed in zustand's middleware
     source in the sibling checkout's node_modules). **(verified)**
   - `perf.mjs` pans a page of plain rectangles with no screens and no selection (`perf.mjs:31-65, 97-119`), so its
     budgets cannot see this.
   - Confidence: high on the mechanism; impact scales with screens and selected layers.
2. **Streaming AI output re-renders the canvas on every token.** Every `ai.event` builds a new `runs` Map and a new
   RunState (`sync.ts:291-297, 401-402`). `CanvasViewport` calls `useReview()` (`:202`) **(verified)**, which
   reaches `useActivity(s => s.runs)` and `pickReviewRun` (`review.ts:31, 58, 61-66`), so the canvas root and all its
   non-memoized overlays re-render per delta. Confidence: high.
3. **While a suggestion is shown, or a decision is in its commit window, every committed edit does full-document
   work.** JS re-runs `previewDraft` over all draft ops (`review.ts:41-43`; `useFileSync.ts:86`); the full op list is
   sent to wasm as JSON (`SkiaCanvas.tsx:297-300, 403-411`); Rust clones the whole Doc because `vangogh_apply` bumps
   `doc_rev` (`main.rs:508`) and preview reuse requires `p.doc_rev == e.doc_rev` (`main.rs:628-634`). Confidence: high.
4. **Per-edit full-page scans and per-pointermove JSON round trips, across two wasm modules.**
   - After every applied transaction: `feedImages`/`feedFonts` (`SkiaCanvas.tsx:353-354`) call `missing_images`,
     `missing_fonts`, `missing_chars`, each walking the whole page subtree and returning JSON
     (`main.rs:256-283, 717-731, 800-819, 826-846`). The engine's `Doc.apply` re-runs `derive` on ops the server
     already derived (`doc.rs:369-393`, called from `main.rs:504`).
   - On every drag move: `setOverrides` stringifies the whole overrides map (`SkiaCanvas.tsx:392-397`); Rust converts
     each patched node to a JSON Value and back (`main.rs:192-208`). Inside auto layout, a subtree of up to 4,000
     nodes is stringified and sent to the second module, which builds and indexes a fresh Doc per call
     (`relayout.ts:84-87`; `layout-web lib.rs:26-45, 63-67`). Alt-drag sends full node copies of the selected subtree
     per move (`movePreview.ts:42-55`); Rust re-serialises them for a cache key (`main.rs:622-624`).
   - Confidence: medium-high.
5. **Document state lives in about six places**, each with its own apply and failure path (see "Doesn't work
   properly").

## How it works

- **Frame loop.** On demand: `draw()` merges requests into one rAF (`SkiaCanvas.tsx:280-290`). Triggers are
  viewport changes, override/preview changes, applied transactions and image/font arrival. During motion the
  engine uses a snapshot with a 150 ms settle (`SkiaCanvas.tsx:23, 364-375`); in Rust, a page whose frame takes more
  than 8 ms is drawn once into a snapshot and pans/zooms move the snapshot (`main.rs:32-36, 212-253`).
- **JS↔wasm boundary.** C ABI with UTF-8 JSON copied into malloc'd memory (`wasm.ts:103-112`). `load` sends the whole
  document (`wasm.ts:129-132`; `toDocument` sorts every node first, `doc.ts:390-394`) on reconnect, version preview
  and apply failure (`SkiaCanvas.tsx:301-315, 345-351`). `apply` sends only the transaction's ops. `setOverrides` and
  `setPreview` resend their entire payload on each change.
- **Layout in the browser.** A second wasm module, `vangogh-layout-web` (wasm-bindgen; `build-layout-wasm.sh:8`),
  loaded at `EditorPage.tsx:245` via `relayout.ts:104-118`. It keeps no document; it builds a scratch Doc per call.
  The main engine (Emscripten; `build-wasm.sh:18`) already links `vangogh-doc`, which includes the layout pass.
- **Mirror updates.** `SyncClient` applies each `applied` transaction to `DocMirror` in place
  (`sync.ts:362-376`); a version gap or apply error closes the socket and the reconnect brings a fresh snapshot
  (`:364-374`); `welcome` replaces the mirror (`:345`); `FileSession` bumps `version` (`session.ts:291-293`); React
  reads through `useSyncExternalStore` selectors (`useFileSync.ts:127-147`); the engine gets the same ops
  (`SkiaCanvas.tsx:344-347`).
- **Optimistic edits and drafts.** No optimistic document writes; the server is authoritative (`sync.ts:136-139`).
  Gestures write `usePreview` overrides (`preview.ts:106-113`) or build preview docs (`movePreview.ts:64-68`), then
  send one command; overrides clear after the ack (`actions.ts:196-229`), which is safe because the server holds
  acks until the matching `applied` is forwarded (`ws.rs:498, 529-532`). AI drafts use `previewDraft` over an O(1)
  layered clone (`draft.ts:24-42`). Accepted decisions show at once as a locally "decided" document
  (`useFileSync.ts:80-89`).
- **Generated types.** `packages/engine/src/generated` is ts-rs output, written as a side effect of `cargo test`
  (`.cargo/config.toml:2-3`) and checked by `gen-contracts.sh`.

## Other lag causes

- Eyedropper hover forces a full redraw that skips the snapshot, plus a synchronous `glReadPixels`
  (`CanvasViewport.tsx:639-643`; `eyedropper.ts:15-17`; `main.rs:653-661`). High.
- Page switches, image arrivals and `refreshFonts` call `e.frame()` directly, bypassing rAF batching; N images can
  draw N frames (`SkiaCanvas.tsx:424-433, 144`). Medium.
- `canvasPoint` calls `getBoundingClientRect` per move, twice for creation tools (`CanvasViewport.tsx:111-114, 446,
  648-649`), right after React changed overlay styles (forced layout). Medium.
- Every overlay render recomputes per-selected-layer corners and the smart row, including on pan
  (`SelectionOverlay.tsx:109-122`; `SmartHandles.tsx:43`). Medium.
- Hit testing falls back to brute force whenever any override exists (`selection.ts:106`). Medium-low.
- The text cache key clones full TextData for every visible text layer per frame; the cache is wiped at 4,096
  entries (`render lib.rs:35, 858`; `memo.rs:14, 33-35`). Medium-low.

## Doesn't work properly

- **Six copies of the document**: server; JS `DocMirror` (mutated in place); layered clones documented as "a
  short-lived view, not a snapshot" (`doc.ts:331-334`) but held for a whole drag (`gestures.ts:81, 105`) or review;
  the wasm Doc; the wasm preview Doc; per-call layout docs; plus `usePreview` overrides. A remote edit mid-drag
  leaves the engine drawing the old preview until the next pointermove (`main.rs:628`). Low-medium.
- **Preview and commit disagree in auto layout.** Neither wasm module measures text; only native crates install a
  measurer (`commands/lib.rs:164`, `capture/project.rs:116`); layout-web says "Text keeps its stored size"
  (`lib.rs:5-6`). Chains over 4,000 nodes silently get no live reflow (`relayout.ts:18, 61`). Medium.
- Engine calls inside store subscriptions are not try/caught (`SkiaCanvas.tsx:362-412`): an engine error is thrown
  into whichever handler triggered it instead of reaching `fail()`. Medium-low.
- Two TS `worldTransform` functions disagree on which kinds count as scene nodes (`doc.ts:285-293` vs
  `geometry.ts:46-57`). Low.
- `viewport`, `handMode`, `zoomHeld` and `tool` are read from the render closure in pointerdown
  (`CanvasViewport.tsx:466-474`): Space-then-click before a re-render can pick the wrong gesture. Low.

## Junk

- Dead: `DocMirror.worldTransform`/`worldBounds` (tests only; the app uses `geometry.ts`); `CanvasEngine.colorSpace`
  (`wasm.ts:181-184`).
- `window.__vangoghTest` installed unconditionally (`SkiaCanvas.tsx:17-18`; `testHooks.ts:100`), pulling the export
  module into the canvas chunk.
- TS re-implementations kept in step by shared fixtures (10 in this scope: vectorPath, shapePaths, constraints,
  scale, resizePlacement, scalePlacement, screens, textLength, listMarkers, layoutGrids) and by hand (`layout.ts:4-7`
  "keep them in step"; `pickOps` `draft.ts:58-63`; `movePreview.ts:4-8`; hit testing `hitIndex.ts:8` "D17: hit
  testing stays in TS", contradicting `selection.ts:12` which promises a Rust `vangogh-editor` R-tree that doesn't
  exist).
- `vangogh-doc` and its layout pass compiled into both wasm modules with two toolchains.
- Orphaned or duplicated doc comments (`doc.ts:223-224`, `sync.ts:43, 213-214`, `SkiaCanvas.tsx:224-228`); a stale
  toast "It arrives with the canvas engine" (`CanvasViewport.tsx:586`) still reachable from four tools.
- `build-wasm.sh:14` sets `ERROR_ON_UNDEFINED_SYMBOLS=0`, hiding link errors.
- `perf.mjs` measures pan/zoom/hover on plain rects, cold load and memory, locally only. Drags, auto-layout
  resize, typing, AI streaming and review previews are not measured.

## Seams

- **Single source of truth**: the wasm engine's Doc becomes the client document. It already applies the server's
  transactions. Expose `hitTest`, `worldBounds`, `relayoutPreview`, `gridGeometry` from it; delete
  `vangogh-layout-web`, the TS geometry/hit-test duplicates and the JS preview clones. Minimum step: make the
  engine a pure renderer that applies server ops without re-deriving them.
- **Split `CanvasViewport`** into a GestureController (plain TS, no React state per move), a ViewportController
  (viewport outside React; pan = one CSS transform on the overlay layer; re-render only on zoom), memoized Overlays
  keyed on selection and document revision, and an EngineBridge (one preview channel, pushed at most once per
  frame).
- **Cheap first steps**: drop the viewport/selection subscriptions in `CanvasViewport`; batch wheel/pointer updates
  per frame; persist only persisted fields and only when they change; narrow the AI-activity selectors; route all
  frames through `draw()`; apply each transaction to the active preview incrementally instead of re-cloning.
