# 08 — Decision review: which design decisions were right

*2026-11-20. Every doc in [`../old-docs/`](../old-docs/README.md) read; the decision log D1–D46 is in
[`../old-docs/02-architecture.md`](../old-docs/02-architecture.md). Verdicts weigh the code audits (02–06). Verified
by hand in the code: the commit/fsync lock, local mode skipping group commit, the debug server build,
`--ai-unlimited` defaulting to true, drafts dropped on failure, the global measurer, `vangogh-commands` → Skia, the
empty migrations list, layout-web rebuilding a Doc per call, the 12 shared-fixture pairs, the O(n²) undo merge.*

## The headline

The data-model decisions (D4, D24, D27, D9) are excellent. Most failures trace back to **one decision that was
never written down**: the three planned crates `vangogh-scene`, `vangogh-editor` and `vangogh-text`
(old-docs/02, repository layout) were never built. Without them, derived state was pushed into the document
(D15, D28, D29) and interaction logic into TypeScript (D13, D16, D17). On top of that, D8's optimistic local apply
was dropped because "over loopback the server's ack is immediate", which measurement does not support.

Verdict scale: **Right** · **Right, misexecuted** (idea sound, implementation diverged) · **Wrong** (the idea) ·
**Premature** · **Undecided**.

## D1–D46

| ID | Decision | Verdict | Reason |
|---|---|---|---|
| D1 | Rust engine, WASM + native | Right | One engine for server, CLI, AI and native export. The browser barely uses it for *editing* (see D8, D17). |
| D2 | Skia behind a `Renderer` trait | Right | WASM and native draw the same pixels. Cost: ~3.8 MB gzip engine. |
| D3 | React/TS shell | Right | — |
| D4 | Flat node map, fractional index, 4 op kinds | Right, load-bearing | Diffable, ready for property-level LWW; undo property tests pass. |
| D5, D43 | Server-authoritative property LWW, no CRDT | Right | The server validates and rejects cycles; one actor per file is enough. |
| D6 | Types defined once in `vangogh-schema`, exported to TS | Right | Covers types only, not logic (see D13, D17). |
| D7 → D28 | Virtual instances replaced by materialized ones, propagated in the same transaction | Wrong as storage | A main-component edit costs instances × layers ops in the transaction, the undo inverse, the op log and broadcasts. Breaks old-docs/01 principle 1 and old-docs/03's "derived scene (never persisted)". Keep the materialized *view*; don't log propagation as authored ops. |
| D8 | Local server hosts documents; browser applies optimistically | Right, misexecuted | Hosting is right. Dropping optimistic apply rested on a false premise: commit holds the document Mutex across the op-log fsync and a synchronous history write (`docs.rs:1130-1172`), and `pnpm dev:server` is an unoptimized build. |
| D9 | AI acts only through command tools on a scoped draft | Right, load-bearing | No back doors; enforced by the scope-fuzz gate. |
| D10 | claude-adapter locally, Anthropic API hosted | Right seam | The provider trait is clean. Extend it to multiple providers ([`12-swarm-and-providers.md`](12-swarm-and-providers.md)). The adapter is personal-use and costs 1–2 s plus ~1k tokens per request. |
| D11 | Copy Figma's IA and UI3 | Right | Lowers switching cost. "Every deviation is a bug" is a costly product call, not an architecture flaw. |
| D12, D18, D22, D23, D26, D30 | Figma-parity data details (vector networks, fractional key growth, server fonts, typed text lengths, graphics model, REST-shaped schema) | Right | Well reasoned and cheap. |
| D13 | Rich text: base style + UTF-16 runs; rules in Rust **and** TS | Right model, misexecuted | Rules duplicated (`richText.ts`, 654 lines) because the browser can't call Rust commands. |
| D14 | SkParagraph measurement and rounding | Right idea, misexecuted wiring | Measurer is a process-global `OnceLock` (`vangogh-doc/src/layout.rs:35`); `vangogh-commands` depends on Skia. |
| D15 | Layout results stored and appended to the same transaction | Right, misexecuted | Storing geometry is fine. Logging it as authored ops makes transactions, undo, the log and broadcasts grow with layout fan-out. |
| D16 | Second wasm module (layout-web) for previews | Right goal, wrong mechanism | Rebuilds a Doc from JSON per call and never measures text (`layout-web/src/lib.rs:6, 26`): previews jump on commit. |
| D17 | Hit testing in TS; no `vangogh-editor` | Wrong | Breaks old-docs/02's own boundary rule. Speed is fine (≤1 ms); the problem is a second geometry implementation (~4–5k LOC) tied to Rust by 12 `*.shared.test.ts` pairs. |
| D19 | Raster/PDF export native, SVG in the browser | Right | The SVG path is one more TS geometry copy. |
| D20 | Skia only; no backward-compat before v1 | Right | The backward-compat exemption must end at the first public release. |
| D21 | Selection changes are undo steps, kept by the server | Right semantics | Costs a round trip per click; revisit where it lives when D42 lands. |
| D24 | CowMap copy-on-write | Right, load-bearing | Drafts went from 38 ms to 2.4 µs. |
| D25 | Session resume, stored conversations, streamed draft deltas | Right | — |
| D27 | Design-system definitions as nodes | Right, load-bearing | Undo, sync and attribution for free. |
| D29 | Resolved variable values stored | Right, misexecuted | Same as D15: a mode switch rewrites every bound property inside one user transaction. |
| D31, D32 | Copy-in libraries; verify before show | Right | — |
| D33–D35 | Restore semantics, reference DS, JSON canonical | Right | Chosen 2026-10-15 (old HANDOFF:588), but old-docs/02 still says "Waiting on the user". |
| D36–D39 | Self-hostable team server, explicit move/copy, private drafts, BYO API key | Right direction, Premature | Teams aren't needed yet. |
| D40, D45 | Storage and version-store traits | Seam right; Postgres impl Premature | The traits are the modularity; Postgres and auth are compiled in by default. |
| D41 | Durable before ack, with group commit | Right, misexecuted | Local mode bypasses the group-commit actor (`docs.rs:497-503`). |
| D42 | Optimistic apply in the browser via `vangogh-sync` | Right, unbuilt | `vangogh-wasm` doesn't link `vangogh-commands`. |
| D44, D46 | Auth, presence | Premature (auth) / reuse (presence) | Not reachable from the web UI. Presence becomes the participant model for AI agents ([`11-backend-frontend.md`](11-backend-frontend.md)). |

## Decisions outside the D-log

- **Never building `vangogh-scene`, `vangogh-editor`, `vangogh-text`** (also `packages/shell`, `packages/sdk`):
  **Wrong, and never recorded.** The root cause above; also left text inside `vangogh-render`, pulling Skia into
  commands.
- **Abandoning old-docs/02's WASM boundary** (exec in the browser, view-model queries, "React never holds copies"):
  **Wrong.** Result: ~6 document copies in the browser.
- **"No backward-compat before v1"**: Right while private; now `MIGRATIONS = &[]` and the format is still
  `vangogh/0` although the schema grew a lot (D23, D27–D30).
- **AI defaults** (`--ai-unlimited` true; failed runs drop drafts): **Wrong.** Contradicts old-docs/16's safety model
  (60 calls / 2k ops / 5 min; "staged suggestions stay reviewable").
- **Local-first, one self-contained folder per project**: Right. The SQLite index and postcard/zip container in
  old-docs/03 were never built — fine, but the docs are stale.
- **Parallel agent lanes with file-ownership groups**: Right, misexecuted. Lane B produced strong standalone crates
  (layout 98/98 conformance fixtures; lint; codegen), but no lane owned end-to-end latency, and the hardening item
  "consolidate duplicate derivations" (old ORCHESTRATION:48) never landed.
- **Gates (`gate.sh`, 25/25)**: Right mechanism, wrong measures. Nothing timed edit → ack → repaint; nothing ran a
  release server.
- **HANDOFF-driven "do not re-litigate"**: Right for continuity, harmful for architecture. The D8 deviation and D17
  got locked in with no measurement that would reopen them; docs drifted (old-docs/17 still claims local
  optimistic edits).
- **Building the hosted stack (~15.7k LOC) during Phase 5**: Premature. The orchestration plan put Phase 7 before
  6, and solo use was declared complete at Phase 5.
- **Lens as one-way import; "work on a copy" rejected; ~59 worker-weeks planned on capture speed and fidelity**:
  Wrong for the product. See [`09-lens.md`](09-lens.md).

## Five to reverse or amend now

1. **Build D42 for one user.** Link `vangogh-commands` into `vangogh-wasm`; the browser executes locally, the server
   re-executes and acks canonical ops. Until then: group commit in local mode, fsync and history out from under the
   lock, optimized dev builds (`[profile.dev.package."*"] opt-level = 2`).
2. **Separate authored ops from derived ones (D15, D28, D29).** Only authored ops and overrides go into undo
   inverses, the op log and broadcasts; layout, propagation and resolution results are flagged derived — each
   replica recomputes them and snapshots cache them. Keep "instance sublayers look like nodes" as a read view —
   the planned `vangogh-scene`. Stage it: first a `derived` flag on ops, then fix the O(n²) undo merge
   (`history.rs:88-91`).
3. **One engine in the browser.** The main wasm owns the Doc, layout with real text measurement, hit-test/snapping
   geometry and rich-text rules; TS reads view models. Delete layout-web, DocMirror's op application, the preview
   Doc and, one by one, the shared-fixture pairs. Replace the `OnceLock` measurer with an injected `TextMeasurer`
   in a `vangogh-text` crate.
4. **AI defaults.** Bounded budgets by default (`Budgets::default`, `agent.rs:61`) or at least a read timeout; keep
   the partial draft on failure/cancel as "stopped early"; providers chosen by the user.
5. **Hosted behind a cargo feature, seams kept.** A `team` feature (off by default) gates the Postgres store, auth,
   hosted sync and loadtest; DocStore/VersionStore/provider traits stay in the default build. End the
   no-backward-compat exemption: from the first tag the format is `vangogh/1` and every schema change needs a
   migration.

## Keep through any refactor

- D4 flat node map, 4 ops, fractional indexing (D18), session-scoped ids.
- D24 CowMap; drafts as copy-on-write overlays; per-run undo; actor attribution.
- D9: the command registry is the only way to change a document; AI tools are generated from it.
- D6 schema-generated contracts.
- D1, D2, D19, D20: one Rust + Skia engine, native and wasm; native export.
- D5/D43 server-authoritative property LWW — the seam for collaboration later.
- D27 definitions as nodes, D30 REST shapes, D31 copy-in libraries, D12/D13/D23 data models.
- D32 verify before show, D25 resumable sessions, one folder per project.
- D40/D45 storage traits and D10's provider trait — as interfaces, not their current implementations.
