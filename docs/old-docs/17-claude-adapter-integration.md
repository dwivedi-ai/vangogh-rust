# 17 — claude-adapter Integration & AI Runtime

How vanGogh talks to Claude. The primary path is **claude-adapter**
([github.com/dwivedi-ai/claude-adapter](https://github.com/dwivedi-ai/claude-adapter); it is our own
project), **vendored in this repo at `tools/claude-adapter/`** with vanGogh's changes (see its
`VENDORED.md`; the user's own checkout `~/Documents/projects/claude-adapter` is never modified), a local server that speaks the Anthropic **Messages
API** and answers by running the official Claude Code CLI with your own subscription. Because it
is API-shaped, the same runtime also works against the real Anthropic API by swapping the base
URL and key.

## What claude-adapter gives us (as of v0.1.0, verified against Claude Code 2.1.282)

| Capability | Why it matters for vanGogh |
|------------|-------------------------|
| `POST /v1/messages`, streaming SSE | Live token streaming into sessions and comment replies |
| **Client tools** (via its MCP stub). The CLI pauses inside the tool call until we send `tool_result` | Our design commands become the model's tools. We execute them against the engine and return results |
| Parallel tool calls, `is_error`, image tool results | Batch reads. Validation errors returned to the model. Snapshots returned as tool results |
| Image + PDF input blocks | Canvas snapshots (set-of-marks), pasted references, and screenshots as context |
| Sessions: `x-claude-adapter-session` continue, auto `--fork-session` on every turn, `x-claude-adapter-session-id` returned | One Claude session chain per vanGogh **session**. **Fork from any message** for free |
| `output_config.format` (JSON schema) | Structured outputs for classification and review findings |
| `output_config.effort`, `thinking` | Per-skill effort (quick fixes low, screen generation high) |
| Usage guard: no retries, 429 + `retry-after` on limits, stops on overage, warning headers past 80% | Usage safety surfaced in the UI ([16](16-ai-collaboration.md#safety-model)) |
| Sandboxed CLI: built-in tools disabled, no user settings/hooks/MCP, empty cwd, local-only bind | The model can only act through *our* tools, which is the foundation of the safety model |
| `GET /v1/adapter/status`, `/v1/adapter/sessions[/{id}/messages]` | Health, CLI version, usage, and session transcripts for the Activity view |
| **vanGogh's changes (`0.1.0+vangogh.1`)**: `x-claude-adapter-tag`, `POST /v1/adapter/cancel`, disconnect = stop, `x-claude-adapter-usage` | Runs are linked to their Claude sessions, Stop really stops the CLI, usage numbers on every response (see [Cancel and usage](#cancel-and-usage)) |

### Constraints we design around

- **History must be adapter-produced.** Hand-edited history is rejected. We continue sessions
  with the `x-claude-adapter-session` header plus only the new user turn, and store the returned
  Claude session ID per message in `.vangogh/sessions/<id>.json` (that is what makes forking from any
  message possible).
- **Tool results within 300 s** (`CLAUDE_ADAPTER_TOOL_RESULT_TIMEOUT`), to the same adapter
  process. Our tools are fast (ms). Approval is **asynchronous** (tools stage into drafts and
  return immediately), so a run never blocks waiting for a human.
- **About 1–2 s process start and about 450–1,200 tokens of CLI overhead per request.** Prefer
  fewer, richer turns. Use parallel tool calls and batch tools (`apply_markup` over many
  `set_property` calls).
- **Concurrency 2** by default: at most 2 generating runs. Further runs queue (shown as
  "Queued" in the UI).
- **`temperature` and similar settings are ignored.** Skills must not depend on them.
- **Terms of use:** the adapter is for **personal use with your own subscription on your own
  machine**. vanGogh's **local mode** (each user runs vanGogh + adapter on their own machine) fits
  that. A **hosted/cloud** vanGogh must use the **Anthropic API** with an API key. The provider
  abstraction below makes this a config switch, not a rewrite.

## Architecture

```
┌──────────── Browser ─────────────┐        ┌─────────────── vangogh-server (local, Rust/axum) ─────────────────┐
│ Shell (React)                    │  WS    │  Document actors (native engine, same crates as WASM)          │
│  - sessions, comments, select el.│◄──────►│   ├─ main doc + per-run draft overlays (DocView)               │
│  - suggestion review UI          │ ops,   │   └─ op log + snapshots → workspace folder                     │
│ Engine (WASM)                    │ drafts,│  Sessions · Comments · Runs  (files in <project>/.vangogh/)       │
│  - renders main doc + draft ghost│ runs,  │  vangogh-ai: Agent runtime                                        │
│  - local optimistic edits        │ events │   ├─ context builder · skills · scope/budget enforcement       │
└──────────────────────────────────┘        │   ├─ tool executor → vangogh-commands on the run's DocView        │
                                            │   ├─ snapshots → vangogh-render (native Skia)                     │
                                            │   └─ Messages API client (reqwest + SSE)                       │
                                            └──────────────┬───────────────────────────────────────────────┘
                                                           │ HTTP 127.0.0.1:<random port>, x-api-key=<per-boot secret>
                                                           ▼
                                            ┌──────── claude-adapter (sidecar, Python) ────────┐
                                            │ /v1/messages → claude -p (sandboxed) → MCP stub  │
                                            └───────────────────────────────────────────────────┘
                                                (cloud mode: https://api.anthropic.com instead)
```

### Why the agent runs in the server, not the browser

- The server already hosts the document (local mode from Phase 1; see the decision log in
  [02](02-architecture.md#decision-log)). The AI is just **another collaborator** connected to
  the document actor. Its ops stream to the browser as remote ops into a draft.
- Runs continue if the tab is closed. Tracking is complete and central. The adapter is never
  exposed to the browser (it stays on loopback behind a per-boot secret).
- Tools run against the **native** engine: fast queries, layout, and Skia snapshots with no
  WASM↔JS hops.
- It is the same architecture as cloud multiplayer later. Only the provider and hosting change.

### Sidecar management

- `vangogh-server` starts the adapter as a child process (`--adapter-dir`; `pnpm dev:server:ai` uses
  `./tools/claude-adapter`, `VANGOGH_ADAPTER_DIR` overrides): `claude-adapter serve --port <free port>`
  with `CLAUDE_ADAPTER_API_KEY=<random per boot>` and `CLAUDE_ADAPTER_DATA_DIR=<workspace>/.vangogh/adapter/`.
- On boot it checks `GET /v1/adapter/status`: CLI installed, `authMethod: claude.ai`, version
  tested, and usage state. Settings → AI shows the result with fix-it instructions (e.g. "run
  `claude auth login`").
- The adapter can also be pointed at an already-running instance (URL + key) for development.

## Provider abstraction

```rust
pub trait LlmProvider {
    async fn stream(&self, req: MessagesRequest, ctx: &ProviderCtx) -> Result<EventStream, ProviderError>;
    fn capabilities(&self) -> ProviderCaps;   // sessions/forking, max images, structured output
}
// impls: ClaudeAdapter { base_url, key }  ·  AnthropicApi { key }  (same wire format)
```

- `ClaudeAdapter` adds the session header and the run's tag (`x-claude-adapter-tag:
  vangogh-run:<runId>`, via `SendCtx`), reads `x-claude-adapter-*` headers (session ID, warnings,
  usage windows) into the Run, and maps 429 + `retry-after` to a "paused until…" state.
  `Provider::cancel(tag)` stops the adapter's work for a run (a no-op for the other providers).
- `AnthropicApi` keeps full message history itself (stateless API), and uses prompt caching
  with `cache_control`.
- Model defaults come from settings: a fast model for quick fixes and a strongest model for
  generation and review. Both are overridable per run.

## The agent loop

```
start_run(run):
  ctx  = context_builder.build(run)                       # DS digest, serialized nodes, snapshots, quoted comments
  draft = doc_actor.open_draft(run.id, run.scope)          # copy-on-write overlay
  msgs = [user(ctx + run.prompt)]
  loop:
    resp = provider.stream(system=skill.system, tools=toolset(run.scope ∩ skill.tools), msgs, session=session.claude_id)
    forward text deltas → session view / comment (WS)
    if resp.stop_reason == "tool_use":
        results = parallel(for call in resp.tool_calls: executor.run(call, draft, run.scope, budgets))
        broadcast step events + draft deltas → browser (ghost updates live)
        msgs = [tool_results(results)]                      # adapter: same CLI process continues the turn
        continue
    break
  summarize → run.status = AwaitingReview (Suggest) | commit draft (Apply, with destructive gate)
  persist run (.vangogh/runs JSONL), session.claude_id = resp.session_id
```

## Tool set (generated from the command registry)

Tools are generated from `vangogh-commands` schemas ([12](12-ai-native-foundations.md) F1) and
filtered by run scope and phase. Names appear to the model as `mcp__client__<name>`, and the
adapter maps them back.

| Group | Tools |
|-------|-------|
| **Read** | `get_context` (scope summary), `query_nodes` (selector), `serialize_nodes` (JSX-like, detail level), `get_node_properties`, `render_snapshot` (node, scale, set-of-marks), `list_components`, `describe_component`, `list_variables`, `list_styles`, `get_comments`, `run_lint` |
| **Write (staged in draft)** | `apply_markup` (create or patch subtrees from the JSX-like DSL. **The main workhorse**), `set_properties`, `insert_instance`, `swap_instance`, `set_component_props`, `bind_variable`, `apply_style`, `add_auto_layout`, `set_layout`, `move_nodes`, `duplicate_nodes`, `delete_nodes` (gated), `create_component` (gated), `rename_nodes` |
| **Collaboration** | `reply_to_comment`, `propose_options` (multiple alternatives as separate drafts), `ask_user` (asks a clarifying question, ends the turn, run waits as *Needs input*) |
| **Finish** | `finish_run` (summary + per-change rationale, shown on the suggestion card) |

Every write tool returns a compact result: affected IDs, a **validation report**, and optionally
an after-snapshot. Errors use `is_error: true` with a precise message (path, expected type,
allowed values) so the model self-corrects.

## Changes in claude-adapter

claude-adapter is our own project. The user chose to **vendor it into this repo
(`tools/claude-adapter/`) and change the local copy** (2026-10-08); the changes keep its
account-safety principles (no retries, no token handling, nothing written into `~/.claude`) and
its offline test suite (`cd tools/claude-adapter && uv run pytest`). `VENDORED.md` there lists
every local change and how to update from upstream. Most of the integration needs no changes.

| # | Change | Why | Priority | Status |
|---|--------|-----|----------|--------|
| A1 | **Correlation tag**: accept `x-claude-adapter-tag: <opaque>` and store it in the session index. Return it in `/v1/adapter/sessions` | Link Claude sessions to vanGogh runs and sessions in the Activity view, and audit from either side | P0 | ✅ Done (1–200 printable ASCII, else 400; also echoed as a response header) |
| A2 | **Explicit cancel**: `POST /v1/adapter/cancel {tag?, session_id?}` (and a client disconnect terminates the CLI process) | Reliable "Stop" button. No orphaned CLI processes waiting in tool calls | P0 | ✅ Done (see below) |
| A3 | **Usage numbers header**: `x-claude-adapter-usage: five_hour=0.42;seven_day=0.18` alongside the existing warnings (window names as the CLI reports them) | Usage meter without polling `/status` | P1 | ✅ Done (the meter is in Settings ▸ AI, TODO P2.2.4/P2.2.4b) |
| A4 | **Per-request tool-result timeout** header (bounded by the server max) | Rare long tools (large exports or snapshots) without raising the global default | P2 | Open |
| A5 | **Status fields for embedding**: tested CLI version range and `ok_for_embedding` boolean | Clear health check UX in vanGogh's Settings → AI | P2 | Open |
| A6 | **Named usage warnings and model limits**: `usage-limit-approaching-<rateLimitType>` and `usage.limit_warning` in `/v1/adapter/status`; `/v1/models/{id}` lists `max_input_tokens` / `max_tokens` once Claude Code has reported them (`modelUsage.contextWindow` / `maxOutputTokens` in its result line) | No false "usage-limit-approaching" alarm; each session's context-window use (P2.2.4b) uses the window Claude Code itself reports | P1 | ✅ Done (VENDORED.md change 9) |

### Cancel and usage

- **Tagging.** Every request of a run carries `x-claude-adapter-tag: vangogh-run:<runId>`
  (`vangogh_ai::run_tag`, passed through `SendCtx` to `Provider::send`). The adapter stores the tag
  with the sessions the run produces, so `GET /v1/adapter/sessions` links each Claude session to
  its vanGogh run. A tool-result request inherits the tag of the request that started its CLI
  process.
- **Stop.** On `ai.cancel` (and "Pause AI", which cancels running runs) the server aborts the
  run's task. That drops the in-flight HTTP request, and the adapter stops a CLI process whose
  client disconnects (queued, before the first event, mid-stream, or non-streaming). Then the
  server calls `Provider::cancel(tag)`, which posts `POST /v1/adapter/cancel {"tag":
  "vangogh-run:<runId>"}` with a 10 s timeout. That covers the case the disconnect can't: between
  model turns, the CLI process is parked inside a tool call with no HTTP request open. The
  adapter terminates every matching process (generating or waiting in a tool call), drops
  matching queued requests, and answers `{"cancelled": n}`. Failures are logged and don't block
  the cancel. Cancelling a run that already finished (discarding its suggestion) doesn't call
  the adapter.
- **Disconnects before A2 (what we found).** In upstream `0.1.0`, a streaming client that
  disconnected got its CLI process SIGTERMed, but the rest of the cleanup was cut short (temp
  dir with the MCP socket left behind, reader tasks still running). A non-streaming client that
  disconnected, or one that disconnected while queued, left its CLI process generating to the
  end, using quota. The vendored copy fixes both: a disconnect watcher runs per request, and
  process cleanup always completes.
- **Usage.** The adapter reads `unifiedWindows` from the CLI's `rate_limit_event`s as they arrive
  and sends `x-claude-adapter-usage` on every `/v1/` response (omitted until the CLI has reported
  a window, and windows past their reset are dropped). vanGogh parses it into `Turn.usage_windows`,
  then `RunOutcome.usage_windows`, then `RunInfo.usage.windows` (camelCase: `{fiveHour,
  sevenDay}`). `/api/ai/status` returns the latest as `usage`, from the last run or from the
  adapter's `/v1/adapter/status` `usage.windows` (re-probed on each call).

Not needed: CORS (the browser never calls the adapter), extra tools or MCP (ours come through
client tools), and history import (we use session continuation).

## Testing

- **Fake provider** that replays recorded Messages API streams (including tool_use rounds) for
  deterministic tests of the loop, scopes, budgets, and drafts. This mirrors the adapter's own
  `fake_claude.py` approach.
- **Contract tests** against a real adapter (opt-in, uses subscription quota sparingly, like the
  adapter's `examples/smoke.py`).
- **Skill evals** run headlessly ([16](16-ai-collaboration.md#context-assembly)).
