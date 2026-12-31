# 12 — A swarm of agents on one canvas, and multiple providers

*2026-11-20. Read-only study of xo-space (github.com/quirq-ai/xo-space, cloned at `9bc003e`, 2026-11-16; MIT
licence), its Storm engine and agent adapters, mapped onto vanGogh. The earlier evaluation in
`old-docs/research/storm-for-vangogh.md` (2026-10-15) was written when Storm was design-only and is now stale.
Paths are relative to the xo-space repo unless prefixed `vg:`.*

## Summary

1. **Storm is real code now**: ~30k lines of Python plus ~12k lines of runtimes, with three CLI runtimes — Claude
   Code, Codex and Antigravity. The Claude runtime accepts API keys and OpenRouter, so it is no longer
   subscription-only.
2. **Core model**: one SQLite event log with a global `seq`; warm, long-lived CLI processes; idempotent "wakes"
   (queued inputs); admission gated by usage pools and a memory guard. A coordinator spawns threads (one per task)
   and talks to them through an `xo_comms` MCP server. SSE streams resume from the store.
3. **"Multi-provider" means agent CLIs behind one runtime contract** (`adapters/contract.py`). Hermes, OpenClaw and
   Grok Bot sit outside Storm and only stream chat. The only direct model-API calls are the router's classifiers.
4. **The "visualizer" is not a live swarm view**: it polls each CLI's on-disk logs once a second and writes `.xo/`
   JSON. Storm's thread status is the better live source.
5. **Storm avoids conflicts with git worktrees** — right for code, wrong for a canvas. vanGogh already has the
   canvas primitive: one draft per run, several runs per file, `Draft::rebase`.
6. **Recommendation:** build the swarm natively in `vangogh-server` (coordinator, scope leases, per-agent colours;
   Storm's stream and admission designs ported to Rust). Attach any CLI agent through `vangogh-mcp`. Use Storm at
   most as an optional process launcher later.

## 1. The Storm engine

- **Runtime contract** (`services/cowork_agent/adapters/contract.py`, v1.2). A `SessionSpec` goes in (cwd, model,
  effort, system prompt, `ToolPolicy`, `PermissionPolicy`, `mcp_servers`, resume/fork, limits). Typed events come
  out: `TurnStarted`/`TurnFinished`, `TextDelta`, `ToolStarted`, `ToolInputDelta(bytes_so_far)`, `ToolFinished`,
  `PlanUpdated`, `RunStarted`/`RunFinished` (sub-agents), `Usage`, `RateLimit`, `Error`. `Host` callbacks:
  `decide_permission`, `answer_question`, `call_tool`. `Session` methods: `send` (steered or queued),
  `interrupt`, `update`, `stop_run`, `close`. Stdlib-only and JSON-serialisable "so a runtime could later run out of
  process".
- **Process model.** Claude runs as one long-lived `claude -p --input-format stream-json … --permission-prompt-tool
  stdio` process per session (`claude_code/runtime/command.py:208`); Codex uses its app-server JSON-RPC; agy uses
  stream-json plus hooks. Session states: cold, queued, starting, running, warm, waiting_on_person, parked,
  stopping (`storm/engine/model.py`). A `Wake` is idempotent by id, with priority now/next/later and delivery add
  (steer) or now (interrupt).
- **Admission** (`engine/admission.py`): one pool per account, from usage windows (open/warn/closed/paid; the paid
  gate trips at 95%). Fairness: priority, then round-robin across projects, then age. New processes start at ~2/s,
  at most 4 at once. Deliberately no concurrency caps. **Memory guard** (`engine/memory.py`): cgroup headroom, PSI
  memory pressure, fd limits; assumes ~512 MB per new process (measured 335–475 MB); releases the least-recently-used
  idle process when it trips (`engine.py:1851`).
- **Streaming** (`routers/cowork_agent/storm/stream.py`): `GET /api/chat/stream?chat=&session=&kinds=`,
  `/api/chat/sessions/{id}/stream`, paged `/api/chat/events`. SSE `id:` is `N` or `N:k` (`stream/frames.py`). On
  reconnect with `Last-Event-ID` the server replays from the store, sends a snapshot of running turns, then goes
  live; heartbeat every 15 s; `reset` if past retention. `stream/presenter.py` folds events into blocks (thinking,
  narration, activity group, plan, answer) as `block.started/updated/finished`; the live overlay is never stored.
- **Coordination and comms.** Roles: plain, thread, project-coordinator, workspace-coordinator. `xo_comms` is
  served at `POST /mcp/space-comms` (loopback only); each session gets a bearer token per epoch; the token decides
  the role and the role decides the tools (`storm/comms/tools.py:319`). Coordinator tools: `create_task` (spawns a
  thread with agent/model/effort), `message_thread` (next/steer/interrupt), `stop_thread`, `continue_thread` (moves
  work to another runtime), `set_goal`. Thread tools: `update_status` (checklist), `report`, `submit_result`, `ask`,
  `lease`/`release`, `wake_me`. Prompts in `presets/prompts/*.md`; optional decision-model router in
  `chats/router.py`.
- **Worktrees**: one git worktree and branch per thread (`worktrees/service.py`), daily sweep. Conflict guidance is
  only in the coordinator prompt. Leases (`records/leases.py`, unique index on resource) cover named things like
  ports and browser seats.
- **Stop/undo**: `engine.stop`/`halt`/`stop_run`; "The 3-second Undo is the UI's" — nothing reverted server-side.
- **Persistence**: one SQLite file `~/.quirq/engine/xo.db`, schema v6 (`store/schema.sql`): `events(seq)`, `chats`,
  `messages`, `threads` (worktree, branch, base_commit, status_md), `hops`, `sessions` (epoch, incarnation),
  `turns`, `wakes`, `runs`, `review_items` (permission, question, approval, … suggestion; computed risk), `goals`,
  `tasks`, `timers`, `leases`, `comms_tokens`. One engine per state root, enforced by a lock.

## 2. Multiple providers

- Selection: the active agent from `AGENT_NAME` (`registry/agent_registry.py`); each thread can run on its own
  runtime via `runtime_policy.choose` (allowed, default, preferences, fallback — off by default) and
  `create_task(agent=…)`; `continue_thread` hands work across runtimes.
- Normalised: events, `TokenUsage` (input, output, cache, reasoning, cost), `UsageSnapshot` windows and
  `PaidUsage`, the `ModelInfo` catalogue, transcripts, `PermissionRequest` with `ToolKind`, `RunInfo`, and a
  per-runtime `FeatureList`/`SupportReport` (native, emulated, refused).
- Limits: `host_tools` is refused on all three runtimes (custom tools only via MCP); Codex and agy can't drop their
  own tools; agy queues instead of steering, can't stop one sub-agent, has no `tool_input_delta`. Hermes, OpenClaw,
  Grok Bot use a plain token stream. There is no direct-API agent loop in xo-space; the Claude runtime honours
  `ANTHROPIC_API_KEY` and admission handles API-key accounts.

## 3. The visualizer

`visualizer/watcher.py` ticks ~1 s, polls each adapter's `visualizer_source`, and writes `.xo/` activity,
timeline, stats, sessions, todos, work items with agent claims and peers, served by
`routers/cowork_agent/bff/visualizer.py`. The UI (`space_ui/js/views/atlas.js`) has a dashboard, graph and git-lane
timeline. For a live per-agent view, `storm/chats/thread_status.py` (working, waiting, stalled, done, …) plus the
checklist and `hops` are the useful data.

## 4. What vanGogh already has

- Each run gets its own `Draft` and `IdGen` per AI session; the runs map allows several runs per document
  (`vg:crates/vangogh-server/src/ai.rs:909-930`).
- `session_busy` applies per vanGogh session, not per file (`vg:crates/vangogh-server/src/sessions.rs:595`)
  **(verified)**.
- External runs: `max_runs: 8` per file (`vg:crates/vangogh-server/src/external.rs:48, 188`).
- `Draft::rebase` keeps conflicts visible (`vg:crates/vangogh-doc/src/draft.rs:117`) — but drops failing ops
  silently ([`04-audit-rust-core.md`](04-audit-rust-core.md) finding 5).
- The overlay already draws every running run's scope and current layers, in one colour
  (`vg:apps/web/src/editor/canvas/SuggestionOverlay.tsx:53-73`).
- Human `Presence` (name, colour, cursor, selection, viewport) exists in the hosted protocol
  (`vg:crates/vangogh-sync/src/protocol.rs:79`; fan-out `ws.rs:656`).
- `vangogh-mcp` is stdio-only with `--file`, `--node` (scope) and an agent name.
- `ProviderKind` has only ClaudeAdapter and AnthropicApi (`vg:crates/vangogh-ai/src/provider.rs:52`); adapter
  concurrency is 2 (`vg:tools/claude-adapter/src/claude_adapter/config.py:34`) **(verified)**.

## 5. Options

**A. Storm sidecar (run xo-space as is).** One Storm project chat per vanGogh project; the coordinator calls
`create_task`; each thread uses `vangogh-mcp --file F --node <screen>`; vanGogh subscribes to the chat stream and
keeps drafts and review. Needs a fork (`presets/thread.py` hard-wires `mcp_servers=(comms,)`, standard tools and a
worktree cwd). Cons: two stores and two stacks (~42k lines of Python); Storm's model is folder + git; its engine
lock collides with a user's own xo-space; comms loopback-only; Codex/agy keep shell tools; turns run inside the
CLI's loop (large prefix, no streamed partial ghosts, no vanGogh budgets); Storm is moving fast.

**B. Native Rust swarm (port the concepts).** A `Swarm` = one coordinator run + N worker runs on a file, each
worker with its own session, draft and disjoint write scope. Coordinator tools as vanGogh commands
(`create_task(scope, brief, provider, model)`, `message_task`, `stop_task`, `read_state`); worker tools
(`update_status`, `report`, `ask`). Scope leases like Storm's unique-index leases; shared resources (tokens,
components) leased by name; other drafts rebase on each accept. Ported from Storm: wakes instead of `session_busy`;
an event `seq` feed with resume and snapshot; the block presenter; admission by usage window plus memory guard;
adapter concurrency raised from 2 to N. Providers: an OpenAI-compatible `ProviderKind` (OpenAI, OpenRouter, Gemini
via its compatible endpoint, local models), usage normalised to Storm's `TokenUsage` shape. Pros: one store; per-call
ghosts, budgets and the API path kept. Cons: most work; no Codex/agy CLIs on its own.

**C. Hybrid — recommended.** B's swarm core, conflict model and visualisation, with two kinds of worker:
1. in-app `vangogh-ai` runs on any direct-API provider;
2. external CLI agents (Claude Code, Codex, Antigravity, anything with MCP) attached through `vangogh-mcp` external
   runs (already 8 concurrent per file with drafts), over an HTTP transport, started by a small Rust launcher
   modelled on Storm's runtime contract — or by Storm as an optional sidecar used only as a process runner.
   Storm never holds design state.

## 6. The recommended design

| Concept | Ported from | In vanGogh |
|---|---|---|
| Swarm | Storm coordinator/threads | One coordinator + N agent threads on a file |
| Thread | Storm thread | A participant (id, colour, provider badge) + session + draft + scope lease |
| Wake | Storm wakes | Idempotent queued input, steer or wait; replaces the `session_busy` error |
| Event feed | Storm `events(seq)` + SSE resume | Server sequence numbers on the WebSocket; resume or snapshot on reconnect |
| Admission | Storm pools + memory guard | Usage windows per account, memory guard, swarm budget; adapter concurrency raised |
| Leases | Storm leases | Write scopes (screens/regions) exclusive among live threads; tokens/components leased by name |
| Providers | Storm runtime contract | `AgentRuntime` trait: API family (Anthropic, OpenAI-compatible) running vanGogh's loop; CLI family via `vangogh-mcp` |

- **Conflicts.** Disjoint write scopes; reads unrestricted. When one draft is accepted, the others rebase and
  **surface** conflicts (fix the silent drop first). Design-system edits go through the coordinator; it finishes with
  an integration pass for consistency across screens.
- **Canvas.** Each agent has a colour, a label and provider badge, and a live cursor at the centroid of the layers
  it is touching (a synthetic presence); its own ghost layer with a toggle (`SuggestionOverlay` coloured per run); a
  swarm panel with one lane per agent — status word, checklist, last report, tokens and cost — and the
  coordinator's hand-offs as arrows; accept or reject per lane or all.
- **Code side (Lens).** Code tasks use one git worktree per thread — Storm's model fits here — giving parallel
  variants of a fix, each with its own dev server, compared side by side on the canvas.
- **Prerequisites.** The AI reliability fixes (timeouts, keep drafts on failure); the small core tool set (N agents
  multiply the tool-schema prefix cost); a swarm budget; one agent loop (merge `code.rs` into `agent.rs`).
- **Risks.** Style drift across screens (lease tokens/components; integration pass). Cost (N × prefix). Codex and
  agy need their own logins; automating subscriptions raises terms-of-service questions; API providers stay
  first-class. Licensing: xo-space is MIT, vanGogh Apache-2.0 — compatible; ported code gets an MIT notice in
  `NOTICE`.
- **Phasing.** (1) coordinator + N in-app runs with scope leases and coloured lanes on existing providers;
  (2) OpenAI-compatible provider; (3) CLI agents through `vangogh-mcp` over HTTP, Storm behind a flag. **Spike
  first:** three workers on disjoint frames; measure wall time, conflicts surfaced by rebase, tokens and memory.
