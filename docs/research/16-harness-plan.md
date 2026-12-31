# Harness hardening plan — December 2026

*Written 2026-12-11 against `development` = `f201391`. Method: the harness-engineering study
(`research/harness-engineer`, December 2026 edition) applied to vanGogh's AI path, a read of the
code, and spot checks of each claim in the source. Line references drift.*

The harness is everything between the model and the design: what the model sees, what it may
change, what survives an interruption, and what counts as done. vanGogh's harness is strong on the
second question (drafts, per-op scope checks, partial review, sandboxed CLIs) and weak on the
other three. This plan fixes them in an order where each step can be measured.

## Where it stands

| Question | Today | Gap |
|---|---|---|
| What the model sees | Outline with ids, style digest, comments; renders only on request | `get_outline`/`get_node` have no size cap; skills with a tool list can't take snapshots; replayed history keeps every old image and is never compacted |
| What it may change | Draft per run, write and read scope per op, partial accept, run undo, CLIs without shell or files | Good. Keep. |
| What survives an interruption | Budget stops keep the draft | A provider error drops the draft (`agent.rs` `turn?`); no stream idle timeout; a dead claude-adapter is never restarted; Codex stderr is discarded |
| What counts as done | `finish` refused after a failed or lint-erroring change *in the same response* | Codex never trips it (one call per response); MCP `finish_run` skips it; the run-level check (`verify`) only reaches the human reviewer |
| Measurement | 43 eval cases, demo or claude-adapter only | No Codex or API provider, no repeats, no paired comparison, cache tokens and stop reasons not reported |
| Topology | Two hand-copied loops (`agent.rs`, `code.rs`) | Every fix has to be made twice |

Codex also gets fewer actions than Claude: it hands back one tool call per round trip and each
round trip counts as one of the 24 turns, so a Codex run stops after ~24 calls while a Claude run
can make 60.

## Principles carried from the study

1. **Name the event before the fix**: proposal, operation, artifact, delivery.
2. **Stopping is a decision with evidence.** Each stop (finish, end turn, budget, provider failure,
   cancel) says what happens to partial work.
3. **One acceptance rule on every path.** In-app Claude, Codex and external MCP agents finish
   through the same check.
4. **Evidence the model can act on.** The check that decides acceptance is shown to the model
   once, before the human sees it.
5. **Measure paired differences.** Same cases, same model, same budget; report per case.

## Steps

Each step is a separate commit with its own tests. Steps 1–2 come first because every later step is
judged with them.

### 1. Measurement rig

- `vangogh eval --provider claude-adapter|anthropic|codex|demo`.
- `--repeat N`: runs each case N times; reports pass rate per case, not only per suite.
- `--out results.json` and `--baseline results.json`: per-case paired comparison (pass rate, turns,
  calls, prompt tokens, time) with the cases that flipped listed.
- Results carry the stop reason, cache-read and cache-write tokens, and every request's stats.

### 2. One loop, and stops that keep work

- Extract the shared turn driver (budgets, timeout, send, accounting, truncation, history,
  closing) from `agent.rs` and `code.rs`; each loop keeps only its tool execution.
- New `Stop::Failed(reason)`: a provider error ends the run as a stop, not an `Err` that drops
  everything. The server keeps a non-empty draft for review (never auto-applied), and code runs
  keep their undo log as they already do.
- Codex: a tool-result round trip inside one Codex turn is not a new model turn
  (`Turn::continued`), so Codex gets the same 60-call budget as Claude.

### 3. One acceptance rule

- At `finish`, the run-level check runs on the whole draft against the run's base: new
  error- and warning-severity lint problems the run introduced. If there are any, the first
  `finish` is refused with the list (ids, rules, suggested fixes); the model fixes them or explains
  in its summary and finishes again. The second `finish` is accepted, so a run can't loop.
- The same function backs `finish` for in-app runs (Claude, API, Codex) and MCP `finish_run`.
- The existing same-response rule stays (it saves a turn when it fires).
- `get_snapshot` becomes available to skills with a tool list (`READ_TOOLS`).

### 4. Context hygiene

- `get_outline` and `get_node` are capped (outline 16k characters, node 8k), with a truncation
  note telling the model how to narrow (root, depth, find_layers).
- Replayed history (stateless providers: Anthropic API, Codex) drops images from earlier runs
  (a text placeholder stays) and is trimmed oldest-run-first past a character budget, cutting only
  at a run boundary so no tool result is orphaned.

### 5. Recovery

- Stream idle timeout on HTTP providers: no bytes for 180 s ends the request as a provider failure
  (which step 2 turns into a kept draft).
- claude-adapter supervision: when the sidecar has exited and its health check fails, it is
  restarted on the same port with the same key, before a run starts and when status is probed.
- Codex stderr is kept (last lines) and attached to Codex errors instead of going to `/dev/null`.

### 6. Observability

- `RunUsage` records cache-read and cache-write tokens, request count and the stop reason; the run
  log keeps every request's stats (time, prompt and output tokens).
- `tracing` spans on runs and model requests (run id, provider, turn).

## Not in this plan

- **Automatic retries of model requests.** Requests have no document effects (tools run
  locally), so a retry would be safe in principle, but claude-adapter keeps a live Claude Code
  process per run and a blind resend can duplicate its turn. Step 2 makes failures keep work, which
  removes most of the cost of not retrying. Revisit with the rig.
- **A forced render before `finish`.** The study's design case argues for pixels and ids. Forcing a
  snapshot adds a model turn to every run. Measure it with the rig first (an eval flag), then
  decide.
- **Multi-agent orchestration.** Needs the single loop from step 2 and the rig from step 1 first.
- UI and canvas performance (next initiative).

## How each step is verified

- Unit and integration tests with the scripted `FakeProvider` for every stop and gate (provider
  failure mid-run keeps the draft; Codex continuation counting; MCP finish refused once).
- `cargo test --workspace`, clippy with `-D warnings`, the web typecheck (ts-rs types change).
- `vangogh eval --provider demo` runs every case to an end: its canned edits finish, or hand
  what the check refused to a person; they pass no content checks. Real-model eval runs before
  and after (with the user's go-ahead, since they use the user's subscription).

## Status (2026-12-11)

All six steps are implemented on `harness-hardening`; every test and check passes:
- vangogh-ai: 148 unit tests and the integration suites; the adapter e2e passes when run with `--ignored`.
- vangogh-server, vangogh-mcp and vangogh-cli: all tests pass.
- clippy with `-D warnings` is clean, and the contracts are regenerated.

What changed in behaviour:
- **One loop** (`driver.rs`) for design and code runs. A provider failure ends with
  `Stop::Failed` and keeps the draft. In-app, the run waits for review (an empty draft fails it
  instead) and is never auto-applied.
- **One finish check** (`FinishGate`) for in-app and external runs. The first finish that adds
  lint errors is refused with the list; an external agent gets a 409 `not_finished`. A second
  finish is accepted.
- **Reads are capped**: the outline at 16k characters and a single node at 8k, each with a note
  on how to narrow.
- **Replays are smaller**: earlier snapshots are dropped, and earlier runs are trimmed past 400k
  characters.
- **Recovery**:
  - a 180 s stall limit on HTTP and Codex streams;
  - claude-adapter is restarted when it dies (same port and key, at most once per 10 s);
  - a Codex crash reports its last stderr line.
- **Records**: cache tokens and request counts in `RunUsage`; per-request stats in the run log
  and saved drafts; a `model_request` tracing span.

The `vangogh eval` command (`--provider`, `--repeat`, `--out`, `--baseline`) is ready. Still to
do: paired runs on real models, before and after these changes (they need the user's go-ahead).
Run spans are limited to model requests so far.
