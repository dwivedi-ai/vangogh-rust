# 03 — Audit: React app, UI kit and e2e

*Read-only audit, 2026-11-19, commit `c278e85`. Scope: `apps/web/src` outside `editor/canvas`, `packages/ui`,
`apps/web/e2e`, build config.*

Size: `apps/web/src` ≈58k lines of TS. Outside canvas: 39.6k production, 10.0k test; canvas 8.4k. The flat
`editor/*.ts(x)` top level alone holds 12.5k production lines in ~90 files. `packages/ui` is small (1.3k) and clean.

## Top five findings

1. **Every editor-store change does a synchronous localStorage write and notifies the whole app.** `useEditor` is
   wrapped in `persist` (`store.ts:189-396`) and holds viewport, hover, selection, measuring and aiHighlight.
   zustand's persist runs `setItem()` (JSON.stringify + localStorage.setItem) on every `set`, not only when a
   persisted field changes (zustand `middleware.mjs:358-368`). Panning calls `setViewport` per pointermove and wheel
   event (`CanvasViewport.tsx:340, 671`). Fix: move transient fields into an unpersisted store. Confidence: high
   that it happens, medium on cost.
2. **The Properties panel re-renders the whole Design tab on every drag frame.** It subscribes to
   `usePreview((s) => s.overrides)` and builds a new `nodes` array each render (`RightPanel.tsx:638-640`)
   **(verified)**, feeding `DesignTab` (`:360`) and ~15 unmemoized sections. The preview store changes per
   pointermove (`gestures.ts:154`, `SmartHandles.tsx:120`) even when the dragged layer isn't selected. Fix: select
   only the selected ids' overrides with `sameItems`, throttle per frame. Confidence: high.
3. **The AI transcript re-renders on every streamed event.** The sync client builds a new `runs` Map per event and
   copies the events array per text delta (`packages/engine/src/sync.ts:291-297, 459-463`). Subscribers to the whole
   map: `SessionsSection.tsx:49` (used at `:90`, `:747`), `TopBar.tsx:108`, `LeftRail.tsx:24`,
   `SessionContinuity.tsx:22`, `review.ts:31`, `ReviewPanel.tsx:189`. `SessionView` (`SessionsSection.tsx:742-790`)
   rebuilds `items` and re-renders every `RunMessages` (each recomputing `liveSteps`/`liveText` over all events) and
   the 300-line Composer (`:349-650`). Nothing is memoized. Confidence: medium-high.
4. **TS duplicates Rust logic in ~4–5k lines.** 12 `*.shared.test.ts` parity pairs (constraints, scale, shape paths,
   SVG path, text length, export bounds, screens and others). Explicit mirrors: `richText.ts` (654, ":5 TS mirror of
   vangogh_schema::text"), `vector.ts` (515), `vectorPath.ts` (301), `shapePaths.ts` (174), `layout.ts` (209, "mirror
   the Rust side"), `scale.ts`, `masks.ts`; client SVG export (`export/`, ~960 lines, polygon-clipping at
   `shapes.ts:20-34`) while the server already renders PNG/PDF with Skia. Inspect shows both server codegen
   (`CodeSection.tsx:7`) and a separate TS CSS generator (`RightPanel.tsx:584-617` `cssFor`, `effects.ts:187`), which
   can disagree. Confidence: high.
5. **Each editor open downloads the full document twice.** `useDocument(fileId)` (`EditorPage.tsx:234`,
   `queries.ts:90`, staleTime Infinity) is called only so the server marks the file opened (`api.rs:133-139`); the
   WebSocket welcome then sends it again; nothing reads the REST copy. **(verified)** Confidence: high.

## How it works

- **Shell.** `main.tsx` wraps QueryClient, TooltipProvider, ServerGate and the router. Routes: `/`, `/starred`,
  `/projects/$id`, `/activity`, `/trash`, `/files/$id/screens`, `/settings/$section`, and a lazy full-screen
  `/files/$fileId` editor with `session`/`screen`/`node`/`revert`/`version` search params.
- **Stores.** 24 zustand stores outside canvas plus 7 in canvas; five persisted (`useApp`, `useEditor`, `useView`,
  `useRenderSettings`, `useKeymap`). `useEditor` has ~50 fields (chrome, viewport, page/selection/hover/expanded,
  editing modes, AI-session UI, panel flags). The rest are one per dialog or feature.
- **Document.** `FileSession` (`doc/session.ts:68`) wraps the engine's SyncClient and exposes two external stores
  (doc snapshot; activity = runs and pending requests). It's a module singleton (`useFileSync.ts:22`) read through
  `useDoc` (172 call sites) and `useActivity`. `docSnapshot()` overlays decisions still in their commit window, or a
  version preview (`useFileSync.ts:62-89`).
- **Writes.** `run()` (`actions.ts:200-230`) sends `session.exec` with undoGroup/mergeKey and the current selection.
  Gestures preview in `usePreview` and commit once. Selection changes go to the server as undo steps
  (`selectionSteps.ts:1-16`).
- **Server data.** react-query with a keys table (`queries.ts:7-48`) plus ~10 ad-hoc keys; WebSocket-driven
  invalidation (`comments.ts:193`, `versions.ts:202`, `libraries/status.ts:89`, `lens.ts:57`) and a debounced
  `refetchAfterEdits` (`queries.ts:592-602`).
- **Source of truth.** Server owns the document; zustand owns selection, page, viewport (selection *history* is on
  the server); localStorage owns preferences; react-query owns lists.

## Other lag causes

- `MissingFontsButton` (`TopBar.tsx:489`) runs `usedFamilies` over `subtree(ROOT_ID)` on every transaction
  (`MissingFonts.tsx:18-27, 41-45`). Medium.
- ReviewPanel `RunCard` recomputes `describeChanges` per doc version (`ReviewPanel.tsx:126-130`) with a
  `structuredClone` per changed node (`changes.ts:185, 206`). Medium, while open.
- Selection colours recompute over the selection's subtree per edit (`SelectionColorsSection.tsx:66-73`). Low-medium.
- `VectorSvg` runs `layerToSvg` inside a `useDoc` selector (`RightPanel.tsx:574`). Low.
- Many `useDoc` selectors derive data per transaction (`ComponentSection.tsx:131, 212`; ModePicker `:121, :138`).
- `invalidateFiles` hits 4 prefixes per rename/star (`queries.ts:173-178`); TrashedFile restore invalidates
  everything (`EditorPage.tsx:199`). Low.
- **Not** lag causes: the Layers panel is virtualized with memoized rows (`sections/virtual.ts`,
  `LayersSection.tsx:129`); so is the font list (`TypographySection.tsx:610-683`).

## Bugs and divergence risks

- Three sources of truth for the open file: the route param, `useEditor.fileId` (set in an effect after metadata
  loads, `EditorPage.tsx:252-256`, read in 36 places) and `activeSession().fileId`. During a switch, panels like
  VersionsPanel (`RightPanel.tsx:625`) can see the previous file. Medium-low.
- Undo groups can leak: `openGroup` is global (`actions.ts:134`); a new-text group starts at
  `CanvasViewport.tsx:893` and ends only in `onDone`/`onFinish` (`TextEditor.tsx:708-712`). If the editor unmounts
  without finishing, later commands join the stale step (`actions.ts:214`) and selection steps stop recording
  (`selectionSteps.ts:59`). Medium-low; needs a repro.
- Side effect during render: `setImageFile` (`EditorPage.tsx:232`).
- A failed lazy import of polygon-clipping is cached (`shapes.ts:32`): boolean SVG export stays broken until reload.
- Two different `useActivity` hooks (`queries.ts:569`, `useFileSync.ts:150`).
- `sessionByFile` is persisted and never pruned (`store.ts:388`).
- Hand-written font types make `features`/`axes` optional (`types.ts` ~92-101) while Rust always sends them.
- Mock API (~1.2k lines: `mock.ts` 586, `mockLens.ts` 261, `demo.ts` 92): read-only demo document, ~24 of 121
  endpoints stubbed; used only by `dev:mock` and `shots-lens.mjs`; nothing checks it against the server.

## Junk

- Dead exports: `decidedRuns` (`decisions.ts:173`), `textMenuEnabled` (`textMenu.ts:30`), `sourceLabel`
  (`lib/lens.ts:56`), `bindVariable` (`binding.tsx:31`), `gridEngineReady` (`gridEngine.ts:22`); test-only:
  `clearRunFields`, `setCharacters` (`richText.ts:418, 429`). Every source file is imported somewhere: the junk is
  duplication and scope, not dead files.
- Test hooks in production: `testHooks.ts:101` sets `window.__vangoghTest` unconditionally via a side-effect import
  (`SkiaCanvas.tsx:18`).
- UI with no behaviour: Present and Share are toast stubs (`TopBar.tsx:496-499`) **(verified)**; the Prototype tab is
  a placeholder (`RightPanel.tsx:657`); the Measure tool (`tools.tsx:55`) has no handler (`CanvasViewport.tsx:936`).
  Toolbar-set JSON customization (`toolbar/` + `ToolbarSettings.tsx`) is scope creep.
- 206 files cite `docs/NN` (64), D-numbers (33) or plan ids (344).
- `commandCoverage.test.ts` regex-scans for `command: "x.y"` strings — it proves a string exists, not that a UI
  entry point reaches it. `shortcutCoverage.test.ts` parses `EditorPage.tsx` by indentation (`:33-46`) and breaks on
  any reformat.
- Small duplicates: two `viewState.ts`; `lib/lens.ts` and `editor/lens.ts`; `lib/sessions.ts` and
  `editor/fileSession.ts`; three `clamp01`; a hand-written zip/crc32 (`editor/zip.ts`).
- **e2e**: 47 standalone node scripts (11.3k lines), no test runner, run serially by `scripts/e2e-all.sh`. 31 scripts
  hand-roll the same WebSocket `clientSeq` exec client. 27 copies of `setTimeout(r, 100)` after socket open. Six
  orphans not in package.json (editor-versions, editor-interact, editor-interact-ai, shots, shots-lens, shots-p5;
  ~1.06k lines). Overlapping suites: smoke/arrange/parity/create/move/snap; images/imagery;
  graphics/vectors/shapes/booleans.

## Proposed seams

- Feature folders: `app/` (shell, router, pages); `api/` (http client; `queries.ts` split by domain; mock deleted or
  dev-only); `editor/core/` (session, useFileSync, decisions, action infrastructure; store split three ways:
  persisted preferences / per-file selection / transient viewport and hover); `editor/ai/`; `editor/text/`,
  `editor/paint/`, `editor/geometry/` (to be replaced by engine exports); `editor/io/`; `editor/panels/*`.
- Split `actions.ts` (937: infrastructure vs ~60 selection actions), `RightPanel.tsx` (680), `SessionsSection.tsx`
  (895), `TopBar.tsx` (530).
- Delete: the `useDocument` call, the unconditional testHooks install (env flag), dead exports and stub buttons,
  orphan e2e scripts (or wire them in), the regex coverage tests (use a typed command/shortcut registry), the 31
  WebSocket client copies (fold into `lib.mjs`).
