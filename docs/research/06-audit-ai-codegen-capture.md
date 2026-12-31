# 06 — Audit: AI, codegen, lint, capture, MCP

*Read-only audit, 2026-11-19, commit `c278e85`. Scope: `vangogh-ai`, `vangogh-codegen`, `vangogh-lint`,
`vangogh-capture`, `vangogh-mcp`, `tools/claude-adapter`, `tools/vangogh-lens`. Lens and codegen are analysed in
more depth in [`09-lens.md`](09-lens.md) and [`10-codegen.md`](10-codegen.md).*

## Top five findings

1. **Runs have no limits and no read timeout by default; a stalled run can hang forever.** `RunTuning::default` sets
   `unlimited: true` (`vangogh-server/src/ai.rs:259`) and `--ai-unlimited` defaults to true (`main.rs:63`); `ai.rs:937-938`
   swaps in `Budgets::unlimited()`. With unlimited budgets `Budgets::wait` awaits the model with no timer
   (`vangogh-ai/src/agent.rs:38-39`) **(verified)**, disabling the stall guard (`agent.rs:459`). The HTTP client has
   only a connect timeout (`provider.rs:72-75`); the adapter's request timeout is 0 by default (`config.py:40`). A
   hung CLI or SSE stream keeps the run "Running" until cancelled, the session refuses new runs
   (`sessions.rs:563-564`), and it holds one of the adapter's two generating slots (`config.py:34`). The CLI
   `vangogh ai` (`vangogh-cli/src/main.rs:625`) and external/MCP runs (5-minute idle limit, `external.rs:42-46`) are
   bounded — inconsistent.
2. **A provider error or a cancel throws away all staged work.** A mid-run error propagates through `turn?`
   (`agent.rs:473`); `conclude` marks the run Failed and drops the draft — only the Ok branch keeps it
   (`ai.rs:1639-1643`) **(verified)**; cancel sets `entry.draft = None` (`ai.rs:1312`). No retries anywhere
   (`provider.rs:270-278`): deliberate for the adapter, but also on the Anthropic API path. External runs, by
   contrast, keep what they staged on timeout (`external.rs:34`).
3. **Synchronous CPU work on async threads in the request path.** `call_tool` runs inline (`agent.rs:595`): each
   edit plans and applies, then lints the whole top-level screen before and after (`agent.rs:1106-1122`,
   `check.rs:53-89`); `get_snapshot` renders with Skia and encodes a PNG inline (`agent.rs:1038`, `snapshot.rs:30+`);
   Inspect ▸ Code lowers code under the document mutex (`server/src/code.rs:39-45`; its comment "Stored geometry for
   now" is stale). The lint endpoint and end-of-run verify correctly use blocking threads (`lint.rs:116-128`,
   `ai.rs:1753`) — so each edit lints the screen three times.
4. **The agent loop is written twice.** `code.rs:537-744` (the code agent behind "Run AI on all comments")
   re-implements `agent.rs:363-679` (conversation merging, cache breakpoint, budgets, wall clock, tool-use
   summaries, truncation, Closing). The server mirrors it: `run_task` (`ai.rs:1342-1431`) vs `run_code_task`
   (`ai.rs:1435-1552`).
5. **Lens only works from a dev checkout.** The driver path is baked at compile time from `CARGO_MANIFEST_DIR`
   (`vangogh-capture/src/lib.rs:26-30`); `lens.mjs` loads `playwright-core` from the web app's devDependencies
   (`lens.mjs:28-29`; `apps/web/package.json:81`). A packaged server can't run "Open a codebase".

## How it works

- **Reaching Claude.** One `Provider` enum: claude-adapter, Anthropic API, Demo, Fake (`provider.rs:59-70`). Both
  real paths POST `/v1/messages` with SSE (`provider.rs:229-301`). claude-adapter is a vendored Python (uvicorn)
  server spawned with `uv run` in its own process group (`ai.rs:1846-1890`); it waits up to 30 s at boot and is
  never respawned. The adapter runs `claude -p` per conversation and `--resume <id> --fork-session` for follow-ups
  (`runner.py:5-6, 664-683`); vanGogh's tools reach the CLI through an MCP stub that parks inside `tools/call` until
  the next request delivers the result (300 s timeout).
- **Prompt.** System prompt per run: SYSTEM + web guidance + autoloaded skills (design-sense) + a design-system
  digest capped at 32k chars (computed off-lock) + the invoked skill (`agent.rs:683-702`, `ai.rs:782`, `ds.rs:90`).
  First message: an outline of the scope (depth 8 for ≤6 roots, or the whole file at depth 3), style digest,
  comments, task (`context.rs:134-210`) — no overall size cap. The model sees 7 core commands plus
  `find_commands`/`run_command` (`tools.rs:36-47`).
- **Edits become suggestions.** Commands are planned on a `Draft`, scope-checked and applied
  (`agent.rs:1083-1129`); each tool call's ops broadcast as a delta (`ai.rs:1374-1378`); `conclude` runs verify, the
  destructive gate and Apply mode, and saves the draft (`ai.rs:1568-1730`). After `finish`, a "closing" request
  lets Claude Code save its session: one extra model call per run; the next run waits up to 35 s for it
  (`agent.rs:651-665`, `ai.rs:268-299`).
- **Research**: read-only plan → research run pair saving cited notes to `.vangogh/research/` (`research.rs:1-13`;
  UI: Sessions ▸ ＋ ▸ Research… or `/research`). **Outline**: the JSX-like text view of a design used as context
  (`outline.rs`). **Skills**: 20 built-in `SKILL.md` files compiled in (`skills.rs:233+`), `/name` in the composer,
  per-project overrides. **Evals**: 43 JSON cases checked against the staged draft (`evals.rs:1079-1123`), `vangogh
  eval`. **Lens/capture**: see [`09-lens.md`](09-lens.md).

## Feature reality check

| Feature | Entry point | Production LOC (approx.) |
|---|---|---|
| AI design agent | Web composer → ws → `start_run`; CLI `vangogh ai` | ~5.3k vangogh-ai + ~3k server |
| Code agent | `/files/{id}/comments/fix` (`lib.rs:255`), Live mode | ~750 code.rs + ~1.4k server |
| Codegen (html, tailwind, react, swiftui, compose, ir) | Inspect ▸ Code; `GET /files/{id}/code`; CLI `vangogh codegen`; AI `generate_code` | ~7.5k + 2.8k tests + 12k golden lines |
| Lint | Design Check panel; CLI `vangogh lint`, `ds-check`; per-edit check and verify | ~6.1k + 3.6k tests |
| Lens/capture | "Open a codebase" (local only) | ~6.75k capture (~1.25k CLI/spike-only), 1.35k mjs, 1.5k server, ~1k web |
| Research | Sessions ▸ Research, `/research` | ~1.0k + 280 server |
| Evals | CLI `vangogh eval`; `scripts/gate.sh` (live, manual); not in CI | ~1.13k + 1.6k JSON + 880 tests |
| MCP | separate binary via `claude mcp add`; `/files/{id}/runs` | ~2.26k + 611 `external.rs` |
| claude-adapter | `--adapter-dir`, `pnpm dev:server:ai` | 2.4k Python + 1.4k tests |

## Duplication

- Agent loop and run tasks (finding 4).
- Two auto layout → CSS mappings: `vangogh-layout/src/css.rs` (395, the Chrome-conformance oracle) and
  `vangogh-codegen/src/emit/web.rs:750-840`, checked by separate Chrome tests. Medium confidence they drift.
- The MCP tool catalog (`mcp/src/tools.rs`, 374) rebuilds `vangogh_ai::tools` (375) instead of reusing `Toolset`.
- No duplication between `designCheck.ts` and the Rust lint (presentation only).
- Layering smell: `LintProvider` and `silence_off_hints` live in vangogh-ai, so the server's lint endpoint depends
  on the AI crate (`server/lint.rs:125-126`, `ai/lint.rs:19`).

## Performance

- Anthropic API path: every run loads the full session `.messages.jsonl` synchronously (`ai.rs:486-488`,
  `sessions.rs:263-269`, `jsonl.rs:29`); snapshots stored and resent as base64 (`agent.rs:627-634`); no compaction.
- The whole conversation, images included, is cloned and serialised each turn (`agent.rs:451`); with unlimited
  snapshots this grows quadratically.
- Each text delta becomes a WebSocket broadcast (`ai.rs:1382`); the client copies the events array per delta
  (`sync.ts:461`).
- MCP downloads the full document and AI policy on every read tool (`mcp/src/server.rs:440-445`, 9 call sites) and
  links Skia through vangogh-ai just to run as a stdio proxy.
- Adapter concurrency is 2; every continued run spawns and resumes a CLI process.
- Earlier recorded numbers (old `docs/runtime-optimization/PRECURSOR.md`): median send→suggestion 5.9 s after one
  optimisation round; turn cost ≈2.2 s fixed + 7.3 ms per output token; 133 registry commands whose full schemas
  total ≈160k tokens; six schemas ≈58 KB each can be appended to the conversation by `find_commands`/failed
  `run_command` (`FULL_SCHEMA_CHARS = 60_000`).

## Reliability

- Hung runs and discarded work (findings 1–2).
- The adapter sidecar is never respawned if it dies (`ai.rs:380, 444`).
- `continue_truncated` plus unlimited budgets can loop until context overflow (`agent.rs:1213-1224`).
- Done well: cancel tags the run and kills the CLI process group (`provider.rs:173-199`, `runner.py:378-383`);
  restart marks in-flight runs interrupted (`sessions.rs:340`); the Lens worker is an OS thread with a cancel flag;
  `fetch_page` has a 20 s timeout and SSRF check (`research.rs:817-836`).

## Junk

- No `#[allow(dead_code)]` in production; unreferenced pub fns: `capture/src/doc.rs:141 nodes_map`,
  `codegen/src/provider.rs:137 with_layout`. `RunEvent::ToolStarted` is emitted but ignored by every consumer.
- ~170 references to private docs and plan ids in scope.
- Evals compiled into the production library (43 `include_str!` cases + `reference_ds.rs` with a
  `CARGO_MANIFEST_DIR` fixture path).
- Capture spike/CLI-only modules (`roundtrip.rs`, `main.rs`, `project.rs`, `diff.rs`, ~1.25k lines).
- `tools/vangogh-lens/e2e-open.mjs` is wired to nothing and points at private `~/.cache` fixtures.
- Vendored adapter `examples/` (~390 lines) unused.
- Test doubles in production enums/libs: `Provider::Fake`, MCP `fake.rs` (266), `DemoProvider` (needed for e2e).

## Seams

- Core: agent, tools, messages, provider, context, outline, find, check, verify, lint, codegen IR.
- Feature-gate: lens (capture + server lens/live), evals + reference DS (dev crate), snapshot (Skia) inside
  vangogh-ai, SwiftUI/Compose emitters, research.
- Move `LintProvider`/`silence_off_hints` into vangogh-lint. Merge `code::run` into one loop with a pluggable tool
  executor; same for `run_task`/`run_code_task`.
- Fix defaults: bounded budgets or at least an idle/read timeout; on error keep the partial draft as a
  "stopped early" suggestion.
