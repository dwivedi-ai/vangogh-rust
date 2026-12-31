# 02 — System Architecture

## Overview

```
┌──────────────────────────────── Browser ────────────────────────────────┐
│                                                                         │
│  Shell (React + TypeScript)                                             │
│  ┌──────────┐ ┌─────────────┐ ┌──────────┐ ┌──────────┐ ┌────────────┐  │
│  │ Toolbar  │ │ Layers/Pages│ │ Design / │ │ Command  │ │ Dialogs,   │  │
│  │          │ │ / Assets    │ │ Prototype│ │ palette  │ │ menus, etc │  │
│  └────┬─────┘ └──────┬──────┘ └────┬─────┘ └────┬─────┘ └─────┬──────┘  │
│       └──────────────┴─────────────┼────────────┴─────────────┘         │
│                                    ▼                                    │
│              @vangogh/engine (generated TS bindings + view models)          │
│                 commands ▼               ▲ change events / queries      │
│  ════════════════════════ WASM boundary ═════════════════════════════   │
│  Engine (Rust → wasm32)                                                  │
│  ┌──────────┐ ┌────────┐ ┌────────┐ ┌───────┐ ┌────────┐ ┌───────────┐   │
│  │ commands │→│  doc   │→│ scene  │→│layout │ │  text  │ │ render    │   │
│  │ registry │ │ ops/undo│ │ derive │ │       │ │        │ │ (Skia)    │──┼─► <canvas> WebGL2
│  └──────────┘ └────────┘ └────────┘ └───────┘ └────────┘ └───────────┘   │
│  ┌──────────────────────────┐  ┌──────────────────────────────────────┐  │
│  │ editor: tools, hit-test, │  │ io: file format, SVG/PNG/PDF, paste  │  │
│  │ snapping, selection      │  │                                      │  │
│  └──────────────────────────┘  └──────────────────────────────────────┘  │
│                                                                         │
│  Web Workers: image decode, font parsing, export, search index          │
└─────────────────────────────────────────────────────────────────────────┘
            ▲  ops · drafts · runs · comments (WebSocket)   ▲ REST: projects, files, blobs
            ▼                                                ▼
┌──────────── vangogh-server (native Rust, same crates) — LOCAL from Phase 1, cloud later ───────────┐
│ workspace: projects → files (folders + .vangogh files)   ·   document actors (authoritative doc)   │
│ per project folder: sessions · comments · runs · skills ·  headless render/export · thumbnails    │
│ vangogh-ai: agent runtime (context, tools, scopes, drafts) ──► claude-adapter sidecar ──► claude CLI │
│                                                          (cloud: Anthropic API)                  │
└──────────────────────────────────────────────────────────────────────────────────────────────────┘
```

## Why a Rust/WASM engine

| Concern | TypeScript-only engine | Rust engine → WASM + native |
|---------|------------------------|-----------------------------|
| Per-frame work on 100k nodes (culling, hit-test, layout, snapping) | GC pauses, object overhead, hard to keep memory compact | Compact structs, no GC, SIMD available, predictable frame times |
| Rendering fidelity | CanvasKit via JS (good), but every draw call crosses JS↔WASM | Skia called directly from Rust, no per-draw boundary crossing |
| Server and agents | Needs Node + CanvasKit shims and a JSDOM-ish environment | Same crates compile natively. Fast headless render, export, and validation |
| Multiplayer validation | Server reimplements or shares TS | Server runs the *identical* op-apply and validation code |
| Desktop app | Electron | Tauri with the native engine (optional) |
| Iteration speed | Fast (hot reload) | Slower (compile times); mitigated by keeping UI in TS |
| Hiring and onboarding | Easy | Needs Rust engineers for the engine team |
| Bundle | Smaller JS + ~7 MB CanvasKit | ~6–9 MB WASM (≈3 MB gzipped incl. Skia), cached by service worker |

**Precedent:** Figma's editor is C++ compiled to WASM with a TS/React UI. Penpot moved its renderer
to Rust + Skia compiled to WASM. We follow the same split.

**Rule of thumb for the boundary:** anything that runs **per pointer-move or per frame**, or
touches **many nodes**, lives in Rust. Anything that is **application UI** (forms, lists, menus,
dialogs, panels) lives in TS/React.

## Repository layout (monorepo)

Cargo workspace plus a pnpm workspace in one repo, orchestrated by `just` or Turborepo.

```
vangogh/
├─ crates/                      # Rust
│  ├─ vangogh-schema/              # Node/property/op/command types (serde). Emits JSON Schema + TS types
│  ├─ vangogh-geometry/            # Affine transforms, bounds, paths, vector networks, corner smoothing (kurbo)
│  ├─ vangogh-doc/                 # Document store, ops, transactions, undo/redo, validation, query engine
│  ├─ vangogh-layout/              # Constraints, auto layout (flex + grid), layout-grid snapping data
│  ├─ vangogh-text/                # Font registry, shaping, paragraph layout, text editing model
│  ├─ vangogh-scene/               # Derived scene: instance expansion, variable/style resolution, layout application, dirty tracking
│  ├─ vangogh-render/              # Renderer trait + Skia backend, picture/tile caching, overlays, export rasterization
│  ├─ vangogh-editor/              # Tools (state machines), hit-testing, snapping, selection, viewport, gestures
│  ├─ vangogh-commands/            # Command registry: high-level typed commands → transactions
│  ├─ vangogh-io/                  # File format, SVG import/export, PDF/PNG export, clipboard formats
│  ├─ vangogh-codegen/             # Design → UI IR → CSS/Tailwind/React/SwiftUI/Compose emitters
│  ├─ vangogh-lint/                # Machine-checkable design rules (tokens, contrast, semantics)
│  ├─ vangogh-sync/                # Multiplayer protocol, client reconciliation, server apply (shared)
│  ├─ vangogh-wasm/                # WASM bindings (C ABI exports + generated TS glue)
│  ├─ vangogh-ai/                  # Agent runtime: providers (claude-adapter / Anthropic API), context builder, tool executor, runs
│  ├─ vangogh-server/              # Local server (Phase 1): workspace, project folders, docs, sessions, comments, runs, skills, AI; cloud multiplayer later
│  └─ vangogh-cli/                 # Headless: open, render, export, validate, run command scripts
├─ packages/                    # TypeScript
│  ├─ engine/                   # Typed wrapper around WASM; event bus; view-model selectors
│  ├─ ui/                       # Design-system components for the shell (inputs, color picker, menus)
│  ├─ shell/                    # Panels, toolbar, layers tree, properties, command palette
│  └─ sdk/                      # Public plugin / agent API (wraps commands + queries)
├─ apps/
│  ├─ web/                      # Vite + React app (editor, file browser, prototype player)
│  └─ desktop/                  # (later) Tauri app using the native engine
├─ fixtures/                    # Benchmark and golden-test documents
└─ docs/
```

## Key technology choices

| Area | Choice | Notes / alternatives |
|------|--------|----------------------|
| Engine language | Rust (stable) | — |
| Renderer | **Skia** via `skia-safe` (WebGL2 in browser, GPU/CPU raster native) | Alternative to watch: **Vello** (wgpu/WebGPU compute). Behind a `Renderer` trait so it can be swapped |
| WASM toolchain | `wasm32-unknown-emscripten` (needed by Skia) | Emscripten exports a C ABI. TS glue is generated from `vangogh-schema` |
| Geometry | `kurbo` (curves, flattening, arc length), Skia PathOps (booleans, stroke-to-path) | `lyon` not needed with Skia |
| Spatial index | `rstar` (R-tree), incremental updates | Per-page index |
| Layout | Custom Figma-semantics solver in `vangogh-layout`; evaluate **Taffy** for grid tracks | See [07](07-layout-engine.md) |
| Text | Skia `textlayout` (SkParagraph: HarfBuzz shaping, ICU bidi and line breaking) | Alternative: Parley + swash. See [09](09-text-and-typography.md) |
| Serialization | `serde`. JSON for debug/interchange, `postcard`/`bincode` for file and wire | Schema-versioned with migrations |
| Schema → TS | `schemars` (JSON Schema) + `ts-rs` or `specta` (TS types) | One source of truth for types |
| Shell UI | React 19 + TypeScript, Vite, Radix primitives, CSS variables | Keep UI state minimal (Zustand) |
| Server | `axum` + `tokio`. **Local:** project folders are the source of truth + a rebuildable SQLite index. **Cloud (later):** Postgres + S3-compatible store | Local server ships in Phase 1 |
| AI provider | **claude-adapter** sidecar (local, Messages API look-alike over Claude Code) / Anthropic API (cloud) | See [17](17-claude-adapter-integration.md) |
| Shell data | TanStack Router + TanStack Query over server REST/WS | See [15](15-app-shell-and-navigation.md) |
| Desktop | Tauri | Later, optional |
| Testing | `cargo test`, `proptest`, `insta`, golden images; Vitest + Playwright | See [14](14-quality-performance-testing.md) |

## Runtime data flow

### 1. Input → command → transaction

```
pointer/keyboard (DOM)  ──► engine.input(event)          [Rust: active tool state machine]
                              │ during drag: preview ops (ephemeral, not in undo)
                              ▼ on commit
                         Transaction { ops[], actor, label }
panel edit (React)      ──► engine.exec("node.setFill", args) ──► Transaction
plugin / script / agent ──► same exec() API
```

- Every mutation path ends in `doc.apply(transaction)`.
- `apply` validates, records the inverse for undo, bumps versions, marks dirty nodes, and emits a
  `ChangeSet`.

### 2. Change propagation

```
ChangeSet ──► scene.invalidate(dirty)    ──► relayout affected subtrees
                                          ──► re-expand affected instances
                                          ──► re-resolve variables/styles
          ──► spatial index update
          ──► renderer.invalidate(regions)  ──► next rAF frame draws
          ──► JS: onChange(changeSummary)  ──► React selectors re-read only what changed
          ──► sync: outbound op queue (when multiplayer is on)
```

### 3. Frame loop

`requestAnimationFrame` → `engine.frame(now)` → (layout if dirty) → render scene layer (cached) →
render overlay layer (selection, guides, handles, cursors) → present.

## The WASM ↔ JS boundary

Keep it **narrow and coarse-grained**. Crossing it is cheap, but chatty APIs and large copies are not.

| Direction | Mechanism |
|-----------|-----------|
| JS → Rust input events | Packed struct written into shared memory. One call per event |
| JS → Rust commands | `exec(name, argsBytes)` with postcard-encoded args (JSON in debug builds) |
| Rust → JS change notifications | Callback with a compact `ChangeSummary` (dirty node IDs, which property groups changed, selection changed) |
| JS → Rust reads for panels | `query(viewModelName, args)` returns small view models (e.g. "properties of current selection, with mixed values") rather than raw nodes |
| Large data (export bytes, thumbnails) | Transferred as `Uint8Array` views or handed to workers |

React panels never hold copies of the document. They subscribe to **view models** keyed by
selection and change version, using `useSyncExternalStore`.

## Threads and workers

- **Main thread:** engine + rendering (like Figma), for lowest input latency.
- **Server:** one actor per open document. The AI runtime runs alongside it, so AI work never
  blocks the browser.
- **Workers:** image decode (`createImageBitmap`), font file parsing, PNG/PDF export of large
  frames, full-text search indexing, file save compression.
- **WASM threads** (SharedArrayBuffer) require COOP/COEP headers. We set them from day one so we
  can parallelize layout and export later.
- Revisit an OffscreenCanvas + worker renderer if main-thread contention becomes a problem.

## Security model (initial)

- Plugins run in a sandbox (iframe + postMessage, or QuickJS-in-WASM) with access only through
  `@vangogh/sdk`. They never touch engine memory directly.
- User content (SVG import, pasted HTML) is parsed in Rust with strict parsers. No DOM injection.
- Server validates every op with the same `vangogh-doc` validation code that the client uses.

## Decision log

| ID | Decision | Status | Rationale |
|----|----------|--------|-----------|
| D1 | Engine in Rust, compiled to WASM (browser) and native (server, CLI, desktop) | **Accepted** (toolchain details confirmed in Phase 0 spike) | Performance, one engine everywhere, shared validation, AI/headless readiness |
| D2 | Renderer: Skia via `skia-safe`, behind a `Renderer` trait | **Accepted** (session 4 spike: skia-safe 0.153 prebuilt for native + wasm32-unknown-emscripten; 1.88 MB gzip module; WASM ≈ native pixels; see TODO P0.8) | Industry-proven 2D fidelity (Chrome, Android, Flutter, Penpot). Vello is the long-term alternative |
| D3 | Shell UI in React + TS | Proposed | UI iteration speed, ecosystem, hiring |
| D4 | Normalized node map + fractional indexing + 4 op kinds (create/delete/set/move) | Proposed | Simple, multiplayer-friendly, diffable, AI-friendly ([03](03-document-model.md)) |
| D5 | Server-authoritative, property-level last-writer-wins multiplayer (Figma-style) | Proposed | Simpler than general CRDTs for a tree with reparenting ([10](10-collaboration-and-persistence.md)) |
| D6 | All types defined once in `vangogh-schema` and exported to JSON Schema and TS | Proposed | Single source of truth for the UI, plugins, and AI tool definitions |
| D7 | Instances stored as overrides and expanded in the derived scene | **Superseded by D28** (materialized instances) | Smaller files, correct propagation ([08](08-components-styles-variables.md)) |
| D8 | A **local `vangogh-server` hosts documents from Phase 1**. The browser is a sync client (optimistic local apply) | **Accepted with a deviation** (Phase 5 gate, 2026-10-09): the server hosts every document and runs the AI; there is **no optimistic local apply in v1** — over loopback the server's ack is immediate, and previews cover gestures in flight. The browser op queue (offline edits) moves to Phase 6 (P6.2) | AI must be a real collaborator (server-side runs, drafts, tracking). The same path becomes cloud multiplayer later |
| D9 | AI runtime lives in the server (`vangogh-ai`) and acts only through generated command tools on a scoped draft | Proposed | Safety (no back doors), tracking, runs survive closed tabs ([16](16-ai-collaboration.md)) |
| D10 | **claude-adapter** is the local AI provider. Anthropic API for hosted/cloud | **Accepted** (Phase 5 gate, 2026-10-09): verified live through claude-adapter (sessions 1–9, `adapter_e2e` in CI); the Anthropic API provider is an equal path — conversations persisted and replayed per session (D25), tested with the fake provider in CI (P2.1.2) | Uses the user's own subscription locally. Same Messages API wire format. Respects the adapter's personal-use terms ([17](17-claude-adapter-integration.md)) |
| D11 | Copy Figma's information architecture and UI3 interface for the base product | **Accepted** | Familiarity. Innovation is focused on AI collaboration ([15](15-app-shell-and-navigation.md)) |
| D12 | Vector networks are stored in local pixels with their bounds at (0,0)–size, and **drawn stretched onto the layer's box** (like polygons/stars). Vector commands re-normalize (moving the layer so nothing shifts) | **Accepted** (session 4, P3.1) | Any resize path (`node.resize`, `node.setGeometry`, raw `size` sets, AI edits) stays correct without each one rewriting the network; what the AI reads (`d=` in the outline) is the network fitted to the size, so reading and writing agree |
| D13 | Rich text: `TextData` keeps its single-style fields as the **base style**; `runs` override fields on ranges whose offsets are **UTF-16 code units**; `paragraphs` holds per-paragraph list settings. Runs stay normalized (sorted, no overlaps, no fields equal to the base, equal neighbours merged); the same editing rules live in Rust (`vangogh_schema::text`) and TS (`editor/doc/richText.ts`) with shared fixtures | **Accepted** (session 5, P3.6) | Old documents read unchanged; UTF-16 is what the browser's editing APIs, JS strings and Figma's plugin API use; normalized runs make equality checks and diffs exact |
| D14 | Text is measured and drawn natively with Skia's paragraph module (SkParagraph) per text paragraph; **Auto line boxes are rounded to whole pixels** (Geist 16 Auto → 19 px, as in Figma); **a set line height (px or %) is exact** and auto widths are the exact advance up to 1/64 px, like the browser (amended S4, s4/render-fix: SkParagraph rounds every line box, so such text is laid out in 1/64 px units); glyphs draw with Chrome's text contrast/gamma (0.2/1.2); the web editor uses the same line heights. Missing families fall back to Geist; Geist lacks italics, so italic is synthesized | **Accepted** (session 5, P3.6; amended 2026-10-16) | One text engine for server measurement, export and the Skia canvas; Auto matches Figma's text boxes; set line heights and widths match the browser (vanGogh Lens: 30.6 px lines drifted, ceiled widths wrapped hugging rows) |
| D15 | Auto layout results are **stored** on the nodes (`transform`, `size`), like Figma's files. `Doc::apply` collects the layers an op can affect, climbs to the top of each auto-layout chain, lays those subtrees out with `vangogh-layout`, and appends the resulting ops to **the same transaction** (`vangogh_doc::layout`). Constraints are applied by the resize commands (`resize_effects`), also as stored results. Text is measured by an installed measurer (Skia, installed by `Registry::standard()`) | **Accepted** (session 6, P4) | Undo, drafts, sync, the op log, renderers, export, hit testing and the AI all see laid-out geometry without knowing about layout; one transaction = one undo step; the web only mirrors ops |
| D16 | Live auto layout in the browser runs **the server's own layout pass**: `crates/vangogh-layout-web` compiles `vangogh_doc::layout` (no Skia) with wasm-bindgen into `apps/web/public/layout/` (`pnpm build:layout`, ~440 KB / 164 KB gzip, lazy). Gesture previews (`usePreview`) send the affected auto-layout chains (with the preview applied) and draw the returned transform/size ops; text keeps its stored size during previews. Without the module, previews don't re-lay out | **Accepted** (session 7, P4.4) | One implementation of the layout semantics (no TS port to keep in step); the preview lands exactly where the commit puts it; no server round trip per pointer move |
| D17 | **Hit testing stays in TypeScript** (`editor/doc/hitIndex`): the TS hit index is the spatial index (incremental: only containers a change set touches are rebuilt), and there is no Rust `vangogh-editor` crate; the planned rstar R-tree is not used | **Accepted** (Phase 5 gate; a5cbd13) | One index serves the canvas, marquee and snapping with no WASM round trip per pointer move; it meets docs/14's budget (≤ 1 ms at 10k and 100k layers, vitest) and its geometry rules are checked against Rust through shared fixtures (H1 D12, H1.MIRR) |
| D18 | Fractional-index keys at open ends step by one unit at a precision set by the key's leading run of `z` (appends) or `0` (prepends): a run of length m allows min(m+1, 4) digits after it. 10k appends → 5-char keys (was 2001); midpoints unchanged, old keys valid | **Accepted** (WP-B, Phase 5 gate, 280fa83) | Append-heavy files (AI building layers one after another) kept growing keys by a character every ~6 appends |
| D19 | **Export paths:** PNG, JPG, Copy as PNG and PDF are rendered natively on the server by vangogh-render (`POST /api/files/:id/export`, `…/export/pdf`; one render at a time, H1.EXPq); SVG export stays in the browser | **Accepted** (Phase 5 gate; c1873a4, 63f5e43) | Raster and PDF output match the canvas pixel for pixel (one Skia renderer) and embed fonts and images the browser may not have; SVG is a document format built from the document itself (reference designs: within 2 % of native, `e2e:skia`) |
| D20 | **Skia is the only canvas renderer** (WASM, D2): the SVG canvas, the renderer setting, `?renderer=` and their settings migrations are deleted; e2e reads positions and pixels through the test hook (`__vangoghTest`); no WebGL2 → a clear message, no fallback. No backward-compatibility code before v1 | **Accepted** (user, 2026-10-09; WP-C C5) | Two renderers doubled every drawing feature and its tests, and the SVG one could never match Skia's text and effects; v1 has no old files or settings to carry |
| D21 | **Selection changes are undo steps** (Figma): the client sends `select {clientSeq, before, selection}` for selections the person makes (not ones a command sets or undo restores); undo/redo of a selection step acks with `restoreSelection` and no `applied`; an edit right after a selection step absorbs it (one ⌘Z covers both). The server keeps each step's selection (single source of truth) | **Accepted** (WP-B B3 a02bc49 + lane A ee2bc4e) | Figma parity; the old client-side selection stack drifted from the server's undo stack |
| D22 | **The browser engine gets its fonts from the server** (`GET /api/fonts/file`), with a per-character fallback chain chosen by script as native text layout does (`/api/fonts/fallback`) | **Accepted** (Phase 5 gate, WP-C C3; 559cba9) | The browser can't read system font files; one source of fonts keeps measurement (server), the canvas and exports identical, and every script draws |
| D25 | **Sessions survive reconnects for 10 minutes** (`/sync?resume=<sid>`: same history and id counter); **AI conversations are stored** (`.vangogh/sessions/<id>.messages.jsonl`) and replayed for stateless providers (Anthropic API, `--anthropic-api-key`) with a cache breakpoint at the end; **`ai.draft` streams deltas** `{from, ops}` (+`base` at the end) | **Accepted** (WP-B B3 c71fab6, 48a747e, 97b1af0) | Undo must survive a network blip (W10); the API path is an equal provider (P2.1.2); full-list rebroadcasts were O(calls×ops) (S12) |
| D26 | Graphics/layout model (WP-D, Phase 5 gate): a shape becomes a vector on its **first point edit** (`vector.setNetwork` converts in place, one undo step); region paint overrides live on `VectorRegion.fills` (`[]` = emptied); shape geometry is defined once in `vangogh_schema::shapes` and shared with TS via `shape-paths.json`; `showShadowBehindNode` defaults off (shadow cut out under the layer, Figma); **guides** live on `PageData` and on frames (`node.setGuides`); **layout grids** are a Node field (`node.setLayoutGrids`); **Section** and **Slice** are NodeKinds (sections only in pages/sections; slices refuse paints/effects and draw nothing); the Slice tool has no key (Figma's S is vanGogh's Select elements) | **Accepted** (WP-D 2052f30, d329732, 3c23dcc) | Figma parity with one shared geometry source; Skia draws everything (D20) |
| D24 | Copy-on-write documents: `Document.nodes` and `Doc`'s child lists are a `CowMap` (ordered map of `Arc` chunks ≤1024 entries shared between clones); nodes are `Arc<Node>`, ops carry `Arc<Node>` (`Op::create`), mutation via `Arc::make_mut`. A draft of a 100k-node doc clones in 2.4 µs (was 38 ms); memory 195 → 104 MiB. `imbl` measured and rejected (random lookups 1.6× slower). Node fields are **not boxed** (904 B/node; memory is within budget, COW doesn't need it) | **Accepted** (WP-B, P0.4.15, 74c2a9b/2edb54d) | Drafts per AI run, previews and undo snapshots were full clones; serialization and contracts unchanged |
| D23 | Text lengths carry their unit: `TextLength` = px **or a percentage of the font size** (Figma's units), one typed value per field (`TextData.lineHeight` — absent = Auto —, `TextData.letterSpacing`, `TextStyle.letterSpacing`). JSON: a plain number is px, `{"value": 150, "unit": "percent"}` a percentage; input also takes `"150%"` / `"24px"` strings. A percentage resolves against **each run's own font size** (line height and letter spacing, 1% = 0.01 em); a px line height is one height for every run. Consumers convert only through the resolvers (`TextLength::px`, `TextData::line_height_px`, `resolve`; TS `lengthPx`/`lineHeightPx`/`resolve`) | **Accepted** (session 12, UF2.8; orchestrator-approved over separate `*Unit` fields) | Old files read and write byte-identical (px stays a plain number); a typed value makes every consumer that read a bare number a compile error in Rust and TS, so no path can treat 150% as 150 px; the shape matches Figma's plugin API, which models know |
| D27 | **Design-system definitions are nodes**: variable collections, variables and styles are nodes of kinds `VariableCollection`/`Variable`/`Style` under one `Definitions` node, a child of the document root beside the pages (at most one; `Doc::pages()` filters to `Page`; whole-file queries, selectors, find/replace and the AI outline walk the pages). Figma-REST JSON (`/variables/local`, `/styles`) is a view over them | **Accepted** (Phase 5 plan; built in 5.1) | Ops, undo, drafts, sync, the op log, attribution, history and per-property LWW for free; a separate store would duplicate every pipeline. Supersedes docs/03's `VariableStore`/`StyleStore` |
| D28 | **Instances are materialized** (D15's pattern): an `Instance` stores its sublayers as real nodes, each with `instanceSource` = source ids from the outermost instance's main down (Figma's `I<inst>;a;b`); overrides are keyed by that path (`instance.overrides {"a;b": [paths]}`), never by child id. Instances hold only materialized layers (slot content excepted); no main inside a main or an instance; no instance cycles; a deleted main leaves its instances working ("missing main" is derived: `Doc::main_component` = `None`). Propagation from the main runs in `Doc::apply`, in the same transaction (5.4) | **Accepted** (schema and structure rules in 5.1) | Render, hit test, layout, lint, codegen, outline, DocMirror and the layers panel keep working on plain nodes. Supersedes D7 (virtual expansion) |
| D29 | **Bindings and modes**: `boundVariables {propPath → variable}` (paths into the node's JSON, `fills.0.color`, `autoLayout.gap`, `style.text.fontSize` on styles) and `explicitVariableModes {collection → mode}`; the resolved value is **stored** on the bound property by a derive pass (order: variables → styles → instances → layout, 5.2); a raw edit of a bound property unbinds it. Types are checked per transaction (`Node::bindable_types`); a variable, style or collection still used can't be deleted | **Accepted** (fields and checks in 5.1; resolution in 5.2) | Every consumer reads resolved values without knowing about variables; docs/08 § Resolution |
| D30 | **Figma-REST round-trippable schema**: field names as Figma's (`componentPropertyDefinitions` with `Name#id` keys, `componentProperties`, `componentPropertyReferences`, `isExposedInstance`, `resolvedType`, `valuesByMode` with `{type: "variableAlias", id}`, `scopes` (all 24), `codeSyntax {web, android, ios}`, `hiddenFromPublishing`, `styles {fill, stroke, text, effect, grid}`, `explicitVariableModes`); enum values camelCase like every vanGogh enum (`instanceSwap` ↔ `INSTANCE_SWAP`); `slot` properties with `slotSettings` are vanGogh's (Figma's Plugin API has them, REST not yet). Plus `semantics {role, level, label, description, alt, intent, codeLink}` and `layoutDirection` (`ltr`/`rtl`, absent = inherit; auto layout mirrors) on scene nodes | **Accepted** (5.1) | The AI and importers speak Figma's shapes; one enum convention in vanGogh; DIRECTION §6.5 Stage 1 |
| D31 | **Local libraries**: publishing snapshots a file's definitions and components (stable key = the item's node id) with a version into `<project>/.vangogh/libraries/<fileId>/<version>.json`; a consumer **copies** used items into its `Definitions`, tagged `library {fileKey, key, version}`; "updates available" = per-item diff; accepting is one undoable transaction | **Accepted** (`library` field in 5.1; 5.9 builds it) | Every project stays self-contained and offline; Phase 6 swaps only the store |
| D32 | **Verify before show**: every AI draft gets a verification record on the staged draft (lint delta, contrast failures, unbound colours introduced, non-library layer share, detached instances), shown as honest numbers with a fixing command each; no silent auto-fix | **Accepted** (5.13) | DIRECTION §5 edge 3 |
| D33 | "Restore this screen": restores the screen's layers from a version, keeps today's component definitions by default, with a preview and per-component opt-in | **Waiting on the user** | DIRECTION §7.4 #8 |
| D34 | Reference design system for the Phase 5 exit (≈30 components; Brand {vanGogh, Site} × Theme {light, dark}, Site imported from `ankit-site`'s Tailwind `@theme`) | **Waiting on the user** | |
| D35 | File container stays JSON canonical (`vangogh/0`), zstd in object storage in Phase 6; no binary container before v1 | **Waiting on the user** | DIRECTION §7.4 #4 |
| D40–D46 | Phase 6: `vangogh-store` storage seam (fs + Postgres/object store), durability before ack with group commit, optimistic client apply via `vangogh-sync` in wasm, property-level LWW server-authoritative concurrency, magic-link/OAuth auth, `VersionStore` (git local, Postgres hosted), ephemeral presence (details in `PLAN-P5-P6.md` §3) | **Planned for Phase 6** | |

## Phase 0 spikes that confirm or refute D1/D2

1. `skia-safe` builds for `wasm32-unknown-emscripten` and draws to a WebGL2 canvas from a Vite app.
2. Measured bundle size (raw and gzip) and cold-start time with a service worker cache.
3. Render 100k rectangles and 5k text nodes with culling at 60 fps on a mid-range laptop.
4. Round-trip a pointer event → Rust hit-test → overlay redraw in under 4 ms.
5. Native build of the same crates renders an identical PNG (golden test parity).
6. **AI loop spike:** `vangogh-server` starts claude-adapter as a sidecar. A run with two tools
   (`serialize_nodes`, `set_properties`) completes a tool round-trip on a draft, and the browser
   shows the ghost change live.

If spike 1 or 2 fails badly, the fallback is **Rust core without the renderer** (doc, layout,
geometry, and hit-testing in Rust via `wasm-bindgen`) plus **CanvasKit from JS** for drawing. The
rest of this plan still holds.
