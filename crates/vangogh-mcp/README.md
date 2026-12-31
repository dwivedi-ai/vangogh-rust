# vangogh-mcp

vanGogh's MCP server. It lets external agents such as Claude Code work in vanGogh with **the same tools
and the same safety rules as the in-app AI** (docs/12 § Phase 8, docs/16 § Safety model, docs/17 §
Tool set). Every change happens inside a tracked run and is staged in a draft that people see live
in vanGogh. Nothing reaches the design until a person accepts it, unless the session and the project
both allow Apply mode. Changes are attributed `Agent{runId}` and limited to the session's scope.

`vangogh-mcp` is a small stdio process. It connects to a running `vangogh-server`
(default `http://127.0.0.1:7410`) and keeps no document state of its own.

## One task from the command line

```sh
pnpm native-agent claude "Design a plant care app's home screen and save it as fern.png"
pnpm native-agent codex "Make the empty states friendlier" --project PROJECT_ID --file FILE_ID
```

The installed CLI does the task and ends. It asks nothing and has vanGogh's tools only: no shell, no
files and none of your own MCP servers or CLI settings. Its changes wait for your review in vanGogh.
Pictures go in `--out FOLDER` (default: the folder you are in), and it replaces no file of yours.
The exit code is the CLI's.

If vanGogh is open, the agent works there and you can watch. If it is closed, the command runs a
vanGogh without an editor on a free port, and stops it at the end. That one opens your usual
workspace, or `--workspace FOLDER`. A workspace opens in one vanGogh at a time.

An agent that was stopped halfway can go on: run the command again and say so. `open_file` shows it
what it left for review, and `start_run` with `continues` goes on with it.

## Interactive Claude Code or Codex

Run `cargo build -p vangogh-mcp` from the repository root. Start vanGogh, open the file and copy
the command under **Session actions → Use your terminal agent…**. Equivalently, substitute your IDs below.

```sh
pnpm native-agent claude --project PROJECT_ID --file FILE_ID --node 1:2
pnpm native-agent codex --project PROJECT_ID --file FILE_ID
```

Repeat `--node` for multiple layers. Omit it for the whole file. The default canvas mode is Suggest.
Pass `--server` for another loopback HTTP origin or `--mcp` for a different connector binary. By
default you confirm the resolved project path in your terminal. Use `--cwd FOLDER` to choose it
explicitly. Each invocation adds `vangogh_canvas` to the installed CLI for this session only. The
CLI handles its own prompts, native tools, account and sign-in. It can have effects beyond the design.
Inside a run, `find_project_assets` accepts an optional `query` and returns project revision metadata
when file-wide reading and the active tool policy allow it. A selected write scope still applies.

## Persistent setup (Claude Code)

```sh
cargo install --path crates/vangogh-mcp           # or: cargo build -p vangogh-mcp (target/debug/vangogh-mcp)
pnpm dev:server                                 # vanGogh must be running
claude mcp add vangogh -- vangogh-mcp --server http://127.0.0.1:7410
```

Narrow what the agent may do (the person sets these flags, not the agent):

```sh
# one file, only the Login screen (and what's inside it), suggest-only (default)
claude mcp add vangogh-login -- vangogh-mcp --file 01K… --node 3:17
# a project, and allow Apply mode (still subject to the project's AI policy)
claude mcp add vangogh-shop -- vangogh-mcp --project 01K… --mode apply
```

| Flag | Env | Default | Meaning |
|------|-----|---------|---------|
| `--server` | `VANGOGH_SERVER_URL` | `http://127.0.0.1:7410` | The vangogh-server to use |
| `--file` | `VANGOGH_MCP_FILE` | none | Only this file. It opens automatically |
| `--project` | `VANGOGH_MCP_PROJECT` | none | Only this project's files |
| `--node <id>` (repeatable) | none | none | Only these layer subtrees may change. Needs `--file` |
| `--mode` | none | `suggest` | `suggest`: a person reviews every change. `apply`: runs may apply their changes, and the agent may accept its own suggestions |
| `--exports <folder>` | `VANGOGH_MCP_EXPORTS` | none | Let the agent save pictures in this folder, and nowhere else |
| `--agent-name` | none | client name | Name shown for the agent on runs (`model: "external:<name>"`) |

Logs go to stderr (`VANGOGH_MCP_LOG=debug`). stdout carries only the protocol.

## Protocol

MCP over stdio (newline-delimited JSON-RPC 2.0), revisions 2025-11-25, 2025-06-18, 2025-03-26 and
2024-11-05. The server echoes the client's revision when it supports it, and offers its newest
revision otherwise. Supported methods: `initialize`, `ping`, `tools/list`, `tools/call`,
`resources/list`, `resources/templates/list` and `resources/read`. Notifications get no reply, and
batches are accepted. Errors use the standard codes: -32700 parse, -32600 invalid request (including
requests before `initialize`), -32601 unknown method, -32602 invalid params or unknown tool, and
-32002 resource not found. Tool failures come back as results with `isError: true` and a precise
message that starts with a code (`out_of_scope:`, `invalid_args:`, `not_found:`, `policy:`,
`invalid_state:`, `unreachable:`, `unsupported:`), so the model can correct itself.

The protocol is implemented by hand (`jsonrpc.rs`, `server.rs`) rather than with `rmcp`. It is
small, the tool list is generated at runtime, and owning the framing keeps behavior exact and fully
tested with no extra dependency tree.

## Tools

| Group | Tools |
|-------|-------|
| Workspace | `list_files`, `open_file` (returns the file's pages and screens, and this agent's suggestions that still wait for review), `create_file` (name, and a project or newProject; not in a `--file` session) |
| Pictures | `export_file` (name, ids, scale?, runId?) saves layers as one PNG, JPG or PDF in the `--exports` folder and returns its path. It draws the agent's current run, or its latest one while that waits for review, otherwise the design |
| Assets | `find_project_assets` returns metadata for up to 12 assets in the active run’s project. Search by relative path substring, asset ID or immutable revision hash. Requires file-wide read permission. |
| Project guidance | `get_guidance` reads active approved decisions for this run. Use `query` to filter by text or ID, or `{"section":"brief"}` to read the full brief. For paged responses join `guidancePart` values, passing the same arguments with `revision` and `offset` set to each `nextOffset`. Restart on `stale`. |
| Read | `get_outline` (JSX-like outline), `get_node` (one layer as JSON), `find_layers` (by name, kind, text, visibility), `run_lint` (vanGogh's design lint with the project's rules: problems most severe first, each with the tool call that fixes it), `generate_code` (a layer as HTML, Tailwind, React, SwiftUI, Compose or the UI IR). Outside a run they read the live document. Inside a run they read the run's draft, so the agent sees its staged changes |
| Run control | `start_run` (prompt, scope?, mode?, sessionId?, skill?, or prompt and continues): returns the run id and the design context the in-app AI gets ("what the AI saw"). `finish_run` (summary, remaining?, kept?, resolved?), `get_run`, `accept_run` / `reject_run` (optionally `only: [{ id, paths? }]`), `cancel_run` |
| Design | One tool per registered command, with the in-app AI's names and JSON Schemas (`node.setFill` → `node_setFill`, `markup_apply`, `autoLayout_*`, …). They are generated from `GET /api/commands`, so new commands appear without changes here. Each needs an active run. `tools/list` lists what the in-app model sees: the core commands (`vangogh_ai::tools::CORE_COMMANDS`: `markup_apply`, `node_setFill`, `node_replaceColor`, `node_organize`, `node_setPosition`, `node_resize`, `node_delete`) plus `find_commands` (search; its description names every other command) and `run_command` (`{ command, args }`); every other command tool stays callable by name. All schemas were ≈88k tokens re-read on every turn; the listed set is ≈9k (`docs/research/ai-design-loop.md` § Results). A command's result ends with its check (the changed layers as they are now, and what lint says about the change), so an agent doesn't need a read after each write |

Tool annotations mark reads (`readOnlyHint`) and discards (`destructiveHint` on reject/cancel).
Design tools are not destructive because they only stage changes in a draft.

### Reading large designs

`get_outline` returns up to 16,000 bytes. For a truncated branch, pass the exact `root` and
`offset` from its continuation comment, for example `{"root":"3:17","offset":40}`. The offset
counts direct children from zero in the current layer order. Read the parent again if that order
changes. Use `depth` to control how far each branch expands.

`get_node` returns one layer as JSON when it fits in 8,000 bytes. Larger layers return a JSON
object with `id`, `revision`, `offset`, `totalBytes`, `jsonPart` and `nextOffset`. Append the
decoded `jsonPart` strings in order. On each subsequent call, pass the same `id` and `revision`
and set `offset` to the previous `nextOffset` in UTF-8 bytes. When `nextOffset` is null, parse the
joined string as JSON. A `stale` error means the layer changed. Discard the parts and restart
with just the layer ID.

## Resources

- `vangogh://files`: the files this session may use (JSON).
- `vangogh://files/{fileId}`: a file's pages and screens (outline).
- `vangogh://files/{fileId}/nodes/{nodeId}`: a page, screen or layer with everything inside it.

`resources/list` lists the files, plus the open file's pages and screens. The project's read policy
applies to resources too. Design-system resources (components, styles, variables) come with Phase 5.

## Safety model

The session config is set by the person who starts `vangogh-mcp`. vangogh-mcp enforces it, and vangogh-server
enforces what happens inside a run (scope, read policy, Pause AI) again as the authority.

vangogh-server enforces the agent's review rules too (H1 S14): its accept endpoint takes only what Apply
mode would have committed (an Apply-mode run, not held by the destructive-change gate, in a project
whose `allowApply` is on). vangogh-mcp's own checks just answer sooner with friendlier messages; a
modified vangogh-mcp or another bridge gets the same refusals from vanGogh.

- **Tracked runs.** Design tools only work inside `start_run` … `finish_run`. A run is an ordinary
  vanGogh AI run: it has a live draft (`ai.draft`), step events, a session, a run-log record
  (`.vangogh/runs`), per-node history, and Undo run. It is attributed `Agent{runId}`.
- **Suggest by default.** A suggest-only session can never apply anything, and `accept_run` is
  refused. A person accepts or rejects a suggestion in vanGogh — in an Apply session too: vanGogh accepts
  for the agent only Apply-mode runs that finished. An agent
  may always withdraw its own suggestion or cancel its own run.
- **Apply.** A run uses Apply mode only when the session is `--mode apply` *and* the project's
  `allowApply` is on. The destructive-change gate (large deletes, deleting a screen) still holds
  the run for a person: neither vangogh-mcp nor vanGogh accepts such runs for the agent.
- **Scope.** A session covers one file or project, optionally limited to layer subtrees. A run's
  write scope must lie inside it. vanGogh rejects any op outside the run's scope (`out_of_scope`).
  Reads follow the project's `readScope` (file / pages / selection), the same as the in-app AI.
- **No limits on a run.** It works until its agent is done, a person stops it, or the agent is gone.
- **The run ends with its agent.** vangogh-mcp holds the run's connection open. When the session ends or
  the process dies, vanGogh notices at once and ends the run. What it staged waits for a person, even in
  Apply mode, so unfinished work never lands on its own. A session has one run at a time.
- **Going on later.** An agent may go on with its own suggestion while it waits for review, in the same
  session or a later one (`start_run` with `continues`). It stays one run and one suggestion, with the
  scope it had and the deliverables it declared, and it waits for review again, even if it began in
  Apply mode. vanGogh refuses it once a person stopped the run, once any part was accepted or rejected,
  when the project's read access changed, and when the design changed under the suggestion. Agents are
  told apart by the name their runs show.
- **Pictures.** An agent names a file, never a place. `--exports` is the only folder it can write to. It
  never follows a link there, and replaces only what it saved itself in this session.
- **Kill switch.** Pause AI and the person's own Stop apply to agent runs too, and keep what was staged.
  Only an agent that cancels its own run gives its changes up.

## Library

- `McpServer<B: Backend>`: `handle(Value)`, `handle_line(&str)` and `serve(reader, writer)`.
- `SessionConfig`: file, project, nodes, mode, agent_name. `Exports`: the folder for pictures.
- `Backend`: the port to vanGogh. There are two implementations: `HttpBackend` (the local server API)
  and `FakeBackend` (in memory, `tests/support/fake.rs`). `Arc<B>` is a `Backend` too.

## vanGogh's side: the external-run endpoints

vangogh-mcp drives runs through vangogh-server's external-run endpoints (TODO P8.3.2, contract in
`docs/api/local-server-api.md` § External runs): `POST /api/files/:id/runs` starts one and returns
the design context, `…/calls` runs tool calls in its draft (`vangogh_ai::call_tool`, the in-app
model's own path), `…/finish` ends it, and `…/accept`, `…/reject`, `…/cancel` review it.
`GET …/runs/:runId` answers for unfinished runs too. A server from before these endpoints answers
404 `no such endpoint`; `start_run` then says `unsupported: …` (the reads still work).

## Tests

`cargo test -p vangogh-mcp` runs these tests:

- **Unit.** The export folder's names and links, JSON-RPC classification and errors, and the tool catalog (it matches the in-app
  Toolset name for name and schema for schema, fixed tools win name clashes, annotations).
- **Protocol (`tests/protocol.rs`, FakeBackend).** Covers initialize and version negotiation,
  pre-init refusal, parse, invalid, unknown-method and batch handling, notifications, tools/list,
  and tools/call errors. It also checks file/project/node scope, the read policy, the run lifecycle,
  suggest-only accept refusal, the Apply policy, the gate, a run the server stops, cancel,
  new files, pictures, going on with a suggestion, an unreachable server, resources, and the stdio transport closing the run's connection on EOF.
- **End to end (`tests/e2e.rs`).** These run an in-process vangogh-server on a temp workspace with
  a person connected over the sync socket. They cover: a design made from nothing, its picture, and a
  later session going on with it; an agent run whose live draft the person
  sees and accepts, attributed to the agent in history and recorded in the run log; scope
  violations rejected by vangogh-mcp and by vanGogh; the read policy; a run of 205 calls and a session of
  22 runs; Apply within the policy and the gate, and vanGogh refusing an
  agent's accept of a suggestion; cancel by the agent,
  a person stopping a run with and without work in it, and disconnect; resources; a server from before the endpoints
  (`unsupported`); an unreachable server; and the real `vangogh-mcp` binary over stdio.

## Not yet

- Streamable HTTP transport (stdio covers Claude Code and most clients).
- Design-system resources (F10),
  and change subscriptions (F13: `resources/subscribe` on the open file).
- Batching several tool calls into one turn (the endpoint takes a list; MCP clients call tools one
  at a time).
