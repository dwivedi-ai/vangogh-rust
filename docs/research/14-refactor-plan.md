# 14 — The refactor plan

*2026-11-19, revised 2026-11-20 after the owner's direction (one repo; team-ready but no team features; Lens
redefined; swarm and providers). Durations are rough, for one developer working with agents.*

## Why it lags (ranked; all confirmed in code)

| # | Layer | Cause | Evidence | Fix |
|---|---|---|---|---|
| 1 | Build | The daily server is a debug build: `pnpm dev:server` = `cargo run` with no `[profile.dev]` optimisation; the old runtime notes show a debug build in daily use | `package.json:9`, `Cargo.toml` | `[profile.dev.package."*"] opt-level = 2` (or 3) and/or a release dev server |
| 2 | Server | Every edit fsyncs the op log and writes history synchronously while holding the document lock; snapshots serialise and fsync three times under the same lock; the socket handles commands serially | `docs.rs:1130-1172, 607-635`; `fs.rs:186`; `ws.rs:469` | Group commit in local mode (reuse `docs.rs:1179`); clone (CoW) under the lock, serialise and write outside; history on a blocking thread |
| 3 | Canvas | The viewport lives in a persisted React store: every wheel event re-renders ~20 overlays and writes localStorage; no per-frame batching | `CanvasViewport.tsx:217, 329-341`; `store.ts:190` | Split stores; viewport out of React; rAF batching; one CSS transform for overlays |
| 4 | AI ↔ UI | Each streamed token is its own broadcast; the client rebuilds the runs Map; canvas root, transcript and top bar re-render | `ai.rs:1382`; `sync.ts:291` | Batch deltas (30–50 ms); per-run selectors; memoize transcript |
| 5 | Drag | Properties panel re-renders per frame; JSON into wasm per move; a second wasm module rebuilds a document per auto-layout preview call | `RightPanel.tsx:638`; `relayout.ts:84`; `layout-web lib.rs:26-45` | Narrow selectors; one preview channel per frame; layout in the main engine |
| 6 | Review | With a suggestion open, every edit recomputes the whole draft preview and clones the document in wasm | `review.ts:41-43`; `vangogh-wasm main.rs:628-634` | Incremental preview |
| 7 | Background | Home polls two whole-workspace scans every 15 s under global locks; editor loads each document twice; AI snapshots and lint on async threads | `queries.ts:128`; `status.rs:33-65`; `EditorPage.tsx:234`; `agent.rs:1038` | Event-driven status cache; drop the extra fetch; blocking threads |
| 8 | Core | Per-Set node clone + JSON field round trip + full validate; derived ops in transactions; O(n²) undo merge | `doc.rs:819-866`; `history.rs:88-93` | Typed Set fast path; derived-op separation; coalescing merge |

## Why it misbehaves

- AI runs are unlimited with no read timeout; a hung stream blocks the session; failure or cancel discards staged
  work (`ai.rs:259, 1312, 1639`; `agent.rs:38`).
- Six document copies in the browser; previews don't measure text so layers jump on commit; chains over 4,000 nodes
  lose live reflow.
- Draft rebase drops ops silently; whole-draft accept has no stale-suggestion handling (`draft.rs:118`).
- A panic mid-apply leaves a half-changed document (tokio Mutex doesn't poison).
- A socket that falls behind is force-closed and reconnects to a full document (`ws.rs:510`).
- The text measurer is a process global; the undo group is global and can leak (`actions.ts:134`).
- No schema migrations; inconsistent unknown-field handling; a crash between snapshot rename and log truncate can
  replay the log twice (`fs.rs:104, 270-274`).
- The benches can't see any of it (`vangogh-bench` times document ops; `perf.mjs` pans plain rectangles).

## Safety rules for every step

1. Each step is a small PR that leaves `main` green and shippable. No long-lived refactor branch.
2. Refactors and behaviour changes never share a PR.
3. Characterisation tests first where coverage is missing; reuse `undo_props`, layout conformance, render and
   codegen goldens and the e2e suites.
4. Expand → migrate → contract for any API or file-format change.
5. Back up `.dev-workspace` before touching persistence; never change the file format without a migration and a
   fixture.
6. Performance PRs carry before/after numbers from the journey benchmarks. Regressions are reverted first.

## Phase 0 — Foundation (~1 week)

- One repository (this one): GitHub remote, `development` branch, CI actually running, branch protection on `main`
  ([`15-repo-workflow.md`](15-repo-workflow.md)).
- Docs in the repo: as-built `ARCHITECTURE.md`; decision records (ADRs) from the D-log with updated statuses;
  rewrite the ~860 `docs/NN`/D/P references by script.
- Fast dev build profile (minutes; likely the single biggest improvement; needed for honest measurement).
- Tracing: server spans for lock wait, apply, derive, fsync, broadcast (Perfetto-compatible output); browser long
  tasks and React Profiler in dev; a dev HUD with frame time and edit round-trip time.
- Journey benchmarks with recorded baselines: pan/zoom with 50 screens and a selection; drag inside auto layout;
  20× nudge burst; colour scrubbing; typing in a text layer; an AI run streaming while editing; editing with Review
  open; home page with 50 files.
- Characterisation tests: stale-suggestion accept; crash recovery (kill -9); accept/cancel after an error.
- **Exit:** baselines recorded; CI green.

## Phase 1 — Stop the lag and the lost work (~2 weeks)

Each item an independently revertible PR.
- **Server:** fsync, history and snapshot serialisation out from under the lock (group commit locally); batch AI
  text deltas; Skia snapshots and lint on blocking threads; in-memory home status updated by events; drop the
  duplicate document fetch.
- **AI reliability:** default idle/read timeout on the provider stream; keep partial drafts on error or cancel as
  "stopped early"; bounded default budgets (or keep unlimited turns but with a stall guard).
- **Client:** split `useEditor` into persisted preferences / per-file state / transient state; viewport out of React
  with rAF batching and a CSS transform; narrow selectors (Properties panel, AI runs, transcript); all canvas draws
  through `draw()`; test hooks behind a dev flag.
- **Core:** typed fast path for `transform`/`size` Sets; coalescing undo merge; apply to a clone and swap (panic
  safety).
- **Exit:** journey benchmarks meet targets; no e2e regressions. Re-measure before committing to optimistic apply.

## Phase 2 — Shrink and seams (~2 weeks)

- `team` cargo feature (off by default) for the hosted stack: Postgres store, auth, hosted sync, loadtest, deploy;
  keep `DocStore`/`VersionStore`/`BlobStore`/`Identity` traits with local implementations; local mode stops paying
  for the sync core and catch-up window.
- Gate or delete: SwiftUI/Compose emitters; evals into a dev crate; `Provider::Fake` and the MCP fake into test
  support; capture spike modules.
- Delete: dead routes and exports; `RunEvent::ToolStarted`; orphan e2e scripts (or wire them in); `e2e-open.mjs`;
  adapter `examples/`; the regex coverage tests (replace with a typed command/shortcut registry); stub buttons
  (Present, Share, Prototype, Measure) hidden until real.
- Layering checks in CI (crate allowlist; TS import rules); presubmit checks
  ([`07-engineering-practices.md`](07-engineering-practices.md)).
- Schema: real migrations, `vangogh/1`, one unknown-field policy, persisted log positions (closes the crash window).
- **Lens L1 can start here** (backend-only, isolated): run recipes, detection, agent fallback, packaged driver.
- **Exit:** smaller default build; layering enforced; migrations in place. Track LOC, build time, binary and wasm
  size before/after.

## Phase 3 — Engine and protocol: the backend/frontend boundary (~6 weeks)

- `vangogh-text` crate with an injected `TextMeasurer` (removes the global and Skia from commands).
- Derived-op separation (D15/D28/D29): `derived` flag on ops → only authored ops in undo, log and broadcast; the
  materialized instance view becomes `vangogh-scene`.
- The wasm engine becomes the only client document: link `vangogh-commands` (optimistic local apply, D42); expose
  hit test, snapping, bounds, relayout with text measurement, incremental missing-asset queries; delete
  `vangogh-layout-web`, DocMirror's op application, the preview Doc and the TS mirrors one by one (the shared
  fixtures are the parity oracle during migration).
- Split `CanvasViewport` (gesture controller, viewport controller, memoized overlays, engine bridge).
- Server: a per-document actor in local mode; split `ai.rs`, `docs.rs`, `lens.rs` into services (documents, runs, one
  review service, versions, Lens); one async project journal.
- Protocol v1: typed intents up; authored transactions, events and presence down; sequence numbers with resume;
  participants.
- Frontend structure: feature folders; split `actions.ts`, `RightPanel`, `SessionsSection`; one source of truth for
  the open file; scoped undo groups.
- e2e on the Playwright test runner with shared fixtures and one WebSocket client.
- **Exit:** one document copy in the browser; previews land where commits land; protocol typed end to end.

## Phase 4 — Agents platform (~4 weeks, overlapping Phase 3 once the protocol lands)

- One agent loop with pluggable tools (merge `code.rs` and `agent.rs`; `run_task`/`run_code_task`).
- `AgentRuntime` trait: Anthropic, an OpenAI-compatible provider (OpenAI, OpenRouter, Gemini, local), claude-adapter;
  normalised usage.
- Wakes instead of `session_busy`; admission (usage windows, memory guard, swarm budget); adapter concurrency raised.
- Swarm: coordinator, threads as participants, scope leases, rebase that surfaces conflicts, per-agent colours,
  cursors, ghost layers, swarm lanes.
- CLI agents (Claude Code, Codex, Antigravity) through `vangogh-mcp` over HTTP, started by a small launcher; Storm
  optional behind a flag.
- **Exit:** three agents working on disjoint screens, visibly, with no lost work. Details in
  [`12-swarm-and-providers.md`](12-swarm-and-providers.md).

## Phase 5 — Lens v2 (~6–8 weeks; L1 may start in Phase 2)

L1 run anything → L2 copy and every page live → L3 the fix loop with diff and apply (the product) → L4 direct
visual edits → L5 capture with source links and design → code via IR deltas. Details in [`09-lens.md`](09-lens.md).
- **Exit:** 10 real repositories run; comment → fix on a copy → review → apply works end to end.

## Guardrails (continuous)

Presubmit (layering, banned patterns, missing-doc references, file-size warning, test hooks absent from `dist`,
journey and bundle budgets); merge queue or required checks; flags with owners and end dates; small PRs; ADR before
any cross-layer change; fewer parallel agent lanes on core crates.

## Deferred, decided by measurement

- Optimistic local apply is planned in Phase 3, but if Phase 1 makes edit round trips ≤ ~16 ms p95 locally, it can
  move later.
- Taking derived ops fully out of transactions: stage it (flag first) and measure transaction sizes before the
  rest.
