# vanGogh on one computer

One person owns a workspace of project folders. The browser is the editor and a loopback Rust process owns files, commands and tools. No product account or database service is needed. Manual editing remains available during agent work and offline. A provider request may send selected context off the machine.

## Agent lifecycle

The normal server starts both discovery probes in the background. One unavailable CLI cannot delay
opening the workspace or disable the other CLI. The registry shares an in-flight probe among tabs
and exposes sign-in, model and usage metadata separately for each installed runtime. It keeps the
original model choice alongside the resolved ID. A prompt binds provider, model, reasoning effort,
selected file and scope to one run. Independent sessions may run concurrently with a per-runtime
limit. A newly chosen provider affects future requests. Metered authorization is explicit and held
constant during active work. See [provider setup](README.md#choosing-an-ai-provider).

- Codex app-server exchanges JSON-RPC over stdio. The CLI owns authentication and dispatches
  native operations. The server adds scoped dynamic design tools. It sends per-request responses
  and interrupts the native turn on stop or a completed design receipt.
- The managed Claude Code bridge starts a private loopback child with a per-launch identity
  and a separate server key. For a personal local CLI run it exposes authenticated project turns
  at `/v1/adapter/turn`. The general Messages endpoint is unavailable on that child. The CLI
  checks its sign-in and model catalog. After project trust it checks again in the project and
  verifies that the process reports the same personal plan with Fast mode off before sending
  the user's input. Claude Code owns the sign-in and browser callback. A signed-out user can
  request or cancel it in Settings. The bridge never reads subscription tokens.
  Metered configurations use `/v1/messages` and require explicit billing selection.
  Native tools work alongside a scoped MCP namespace. A post-tool hook ends the turn on an
  accepted design finish. Standalone Messages clients need API or cloud access.
- The editor receives progress and design deltas on the existing file WebSocket. Each pending
  native operation requires the corresponding user decision when the CLI asks. A terminal run
  receipt records reported effects. Canvas Undo does not reverse actions in a shell or service.
  Lens can undo the edits recorded by its source tools when the affected files still match.
  Standalone MCP connects through external runs. The CLI can also work directly on local files.

Account limits and run usage are separate. When supported, the personal Claude bridge asks
the installed CLI for plan windows asynchronously without a model prompt or behavior history.
An explicit refusal can block work. Percent used alone cannot. A report of paid overage
halts an active personal run, but a charge may already have occurred.

## Production browser

The optional `bundled-web` feature embeds the Vite output at build time. The server accepts
HTML navigations on its loopback port and serves exact asset paths, including both WASM
modules. Missing API routes keep their JSON errors. Source maps, project files and server
directories are outside the asset table. Only content-hashed Vite assets are immutable.
Use `pnpm build:release` to build the matching frontend and binaries in order.

`apps/web/src/navigation.tsx` defines the routes, parameter types, URL encoding and browser
history subscription. `router.tsx` maps the routes to pages. File paths determine the editor
lifetime. Changing only a session, version or layer query preserves the open editor. File and
Screens views load on demand. Project and Settings are available with the home screen.

## Where a change belongs

| Responsibility | Implementation | Boundary |
| --- | --- | --- |
| Selection, panels, dialogs, gestures | [Editor feature map](apps/web/src/editor/README.md) | Keep transient input local. Submit the completed edit through the command session. |
| HTTP and cached resources | `apps/web/src/api` | Put request construction here. Put cache keys, refresh and rollback policy in `queries`. |
| Document mirror and ordered events | `packages/engine/src/{doc,sync,draft}.ts` | Apply validated transactions. Keep previews separate from the saved document. |
| Drawing and interactive layout | `vangogh-wasm`, `vangogh-layout-web`, `vangogh-render` | The browser draws without a network round trip per frame. Keep shared geometry in Rust. |
| Local transport | [Route groups](crates/vangogh-server/src/api/routes.rs), `api/`, `ws.rs` | Decode requests, call the application logic and return responses. Mount all capability routes under the same loopback checks. |
| Document lifecycle | `vangogh-server/src/{docs,workspace}.rs`, `docs/` | Resolve files, serialize writes per open document and publish durable events. |
| Import and export | `vangogh-server/src/export.rs`, `export/http.rs` | Keep HTTP filenames and response types in the adapter. Share rendering, validation and resource limits across formats. |
| Model and rules | `vangogh-schema`, `vangogh-doc`, `vangogh-commands` | Validate and derive an edit once. Reuse these rules for the CLI, AI and interactive commands. |
| Persistence | `vangogh-io`, `vangogh-store/src/fs.rs`, `vangogh-versions` | Read and write project files, operation logs, blobs and checkpoints. |
| AI integration | `vangogh-server/src/ai/`, `vangogh-ai` | Keep credentials, provider processes and tool execution on the server. Stage design changes for review. |

## From gesture to disk

1. The editor previews the gesture and dispatches an intent through `editor/doc/commandSession.ts`. The client tags requests with a sequence number.
2. The local WebSocket handler calls the document hub. All tabs for one file share one open document. Each editing session has an ID allocator, selection history and undo stack. Reconnecting within the session window can restore those stacks.
3. The command registry plans the change. The document engine validates and applies it under the file lock. The server appends the transaction to the local operation log before announcing it. If storage refuses the write, the server reverts the change. Failed undo, redo and discard writes also restore the previous history.
4. The client applies the event before resolving the command acknowledgement. An AI decision also drains the already queued review updates before acknowledging. A lost connection can recover from a fresh document snapshot.
5. After a quiet period the server saves a document snapshot and trims the log. On restart it loads the saved file and replays the log. Pending AI drafts are separate files. Acceptance preserves the staging order and creates one undo step.

Local comments, AI conversations and multiple tabs use the same local workspace. Session IDs track edits, undo and reconnects. They are not identities or permissions. Run one server per workspace. Independent writers to the same folder are unsupported.

If an external journal change blocks a pending snapshot, the open document stays available.
The [sync protocol](docs/api/local-server-api.md#sync-protocol) distinguishes retrying a
checked snapshot from setting aside an explicitly confirmed external design revision.

## Project and agent boundaries

- `workspace/preferences.rs` resolves user preferences outside the project. A damaged preference starts the server with no folder selected. Explicit repair first saves a private copy. A missing configured volume leaves settings and provider discovery available. Reconnect checks the selected volume and reacquires writer leases before retrying pending saves. A workspace switch takes effect on the next launch. `workspace/links.rs` records linked project IDs alongside the legacy path list. A registered ID remains reserved while its volume is absent. For a move, choose **Link project folder** in Workspace settings, select the new path and confirm both locations. If the old project remains open, first reconnect it to save pending work or restart after saving. The server checks the selected manifest again and commits the path list last. A legacy path-only link has no reserved ID. Removing and relinking the project records its current identity. `workspace/manifest.rs` orders metadata updates per project and checks the on-disk revision before replacing the manifest.
- `workspace/backup.rs` copies an idle project's designs, assets and hidden records into a fresh directory. It checks both trees using SHA-256 and publishes the manifest last. Restore verifies the backup and keeps project and file IDs intact. During backup, `workspace/backup/revisions.rs` checks the staged copy for missing or damaged image revisions. It uses the copy’s existing checksum pass for blobs. The read-only version scan follows reachable commits and tags, reusing content chunks and image object IDs. A warning still allows a rescue copy. `workspace/usage.rs` identifies disposable thumbnails and log indexes for backup exclusion and explicit cache cleanup. The document hub's maintenance, autosave and checkpoint timers release workspace leases when the editor shuts down.
- `assets.rs` reconciles originals with hash-addressed blobs on demand. `guidance.rs` stores explicit decisions and the brief. Research notes use the same library for dedicated and ordinary runs. The agent’s `find_project_assets` uses the browser inventory service. A credit update checks the current hash after reconciliation. Previous terms stay with their own revision. `vangogh-io` verifies portable image payloads. Saving a copied design in place preserves its embedded originals. Import publishes only referenced images. Cross-project paste and library transfers obtain missing images from the explicit source document, its retained undo data or a selected publication. A later draft acceptance rechecks newly introduced images before writing.
- `assets/reference.rs` saves a requested short public reference under `assets/references/` without fetching a URL. Its receipt identifies the immutable revision. A text preview opens only on request and always uses plain text. The agent library in `vangogh-ai/src/research/index.rs` prioritizes current notes for selected layers and their file. It browses older material by stable note ID. Large notes and exact layer JSON share a revision-checked UTF-8 pager.
- `GET /api/projects/{project}/assets/{asset}/usage?hash=…` checks a known revision against active document indexes. Missing documents count as skipped. The separate `history` result counts records containing the exact hash and lists up to five examples per group. It reports incomplete groups. `assets/history.rs` streams local records and checks each changed design snapshot in version history, including references to images missing when the snapshot was saved.
- The blob sweep skips projects with open documents to protect in-memory undo. It checks eligible blobs against active files, the asset index, Trash, library snapshots, proposals, recovery copies, edit and run logs, sessions, guidance, research, comments and version history. A text mention can retain bytes. A failed read aborts collection before deletion. The browser's usage counts never authorize collection.
- `POST /api/projects/{project}/assets/{asset}/reveal` accepts an indexed ID. It resolves a present original inside the asset directory before invoking the existing file manager action.
- `GET /api/files/{file}/thumbnail?proposal=…` draws a temporary view of an open suggestion. By default it frames related edits at their nearest visible container, stopping at a screen boundary. The optional `node` query selects a specific layer. The renderer releases the document lock before drawing, serializes proposal renders and bypasses the normal thumbnail cache. A resolved or stale proposal can return an empty response.
- The composer sends a runtime override separately from the model. `ai/provider.rs` owns availability and routing. `ai.rs` captures the project, editing scope and input revision, creates a shared draft and pins the worker to its runtime. Native requests belong to that run. The adapter owns protocol IDs and subprocess lifetime. For an untrusted Claude project the bridge asks for a run-specific decision before entering the folder. It leaves CLI trust settings unchanged. Native operations retain their own permissions. A Lens source directory is separate.
- The design command registry enforces document scope. A native tool can have other effects. The receipt keeps reported native steps separate. The store checks for an external revision before replacing a snapshot. Divergence needs reconciliation and can survive a restart.
- A tracked draft records original values, placement and referenced definitions before releasing its shared base. Partial decisions check chosen inputs under the file lock and retain original evidence for the rest. Saved previews can be displayed without replaying every document. Sessions and run logs remain authoritative. Offset files are disposable. New review transactions link to a saved draft by digest or identify the run being undone. Journal replay repairs interrupted review writes without invoking native tools. Compaction preserves the record until pending writes succeed. A terminal receipt takes precedence over an orphaned draft. A failed Activity append can leave a receipt under `runs/<file>.pending/` for the next open. Cross-service handoffs quote recent outcomes and approved project guidance. Raw provider turns and session handles stay scoped to their provider.

### Session replay and portability

The managed Claude bridge indexes forked handles in a private `sessions.sqlite3` outside
the project. The profile digest covers the provider and canonical Claude configuration
directory. It cannot distinguish users sharing that directory. The bridge checks this
scope and project ownership at `GET /v1/adapter/session` before resumption and again at
submission. A definite mismatch or absent binding lets an explicit Send continue from
up to five recent outcomes with a warning. A damaged index or late mismatch stops submission.
The bridge never repeats a failed generation. See [migration and recovery](tools/claude-adapter/VENDORED.md#managed-session-index).

Project session JSONL is append-only. The first message of each new run declares its message count. Rebuilding offsets checks that count, the starting role, contiguous records and complete tool pairs. Older logs without counts remain readable. A missing expected run breaks the replay chain. The next prompt gets a gap notice and only the newer complete runs. If the latest required conversation is unavailable, vanGogh stops before contacting the provider and reports the recovery options.

Two SHA-256 stores in `.vangogh/sessions/` are part of the project. `payloads/` holds original binary attachments and snapshots with at least 8,192 base64 characters. `tool-results/` holds JSON strings for tool result text of at least 8 KiB with encoded size up to 400,000 bytes. Asset retention scans these strings for references. A failed payload write keeps the original content inline. Existing readers without reference support see a text placeholder. Preserve both stores when copying a project. A full backup includes them. Clearing disposable indexes leaves them intact.

Local replay reads recent whole runs up to a nominal 400,000-character context budget and a separate attachment budget equivalent to four 5 MiB images. The newest run stays intact. Prior tool screenshots become short notes. User attachments require verified bytes and a matching hash. Missing or damaged attachments become an explicit request to attach the image again. Private history only replays for the original service.

## Sharing editing rules

The Rust crates own validation limits and list marker tables. The CLI exports them to `packages/engine/contracts/constants.json` for synchronous browser previews. Use this route for data that changes with the engine. For layout, the browser already executes the Rust algorithm through WebAssembly. Keep pointer movement independent of server round trips.

Some previews still implement their own logic, including rich text and transforms. Use a shared input and expected output fixture to check both implementations. For example, the Rust scale tests and `editor/doc/scale.shared.test.ts` read the same cases. Include boundary values and verify that committing leaves the preview visually stable.

## Keeping the boundary intact

- Change the Rust message or schema first. Run `pnpm gen:contracts` and review the generated TypeScript, schemas and command definitions. Keep browser-only view models outside the generated directory.
- Run `pnpm typecheck` for TypeScript and static web import checks. Run `python3 scripts/check-crates.py` to verify Rust workspace dependencies and grouped test discovery without building. The document model must remain usable without a server, AI provider or filesystem.
- Test a document rule in Rust, test its client projection with the engine, and exercise the user gesture in the browser when the interaction changes. Use temporary project folders for failure and recovery tests.
- Put related Rust integration suites under `tests/integration/` and register each file in `main.rs`. They share a test executable. When moving a property test into this group, move saved seeds from `tests/<suite>.proptest-regressions` to `tests/proptest-regressions/<suite>.txt` so Proptest replays them. Keep suites that mutate process-wide settings such as font paths in their own executable.
- For persistence changes, preserve the on-disk format or provide a migration with old-file fixtures. Check failed writes, restart replay, undo and redo. A snapshot and log are separate files, so test interruptions between writes.

## Why this design

Keeping the server modular in one process makes it possible to ship one workspace server and avoid a database service. The important interfaces are the command registry, persistence, and the browser contract. This follows the emphasis on module boundaries in [Monolith First](https://martinfowler.com/bliki/MonolithFirst.html).

A local preview and a committed document can still disagree on one machine. A late response can overwrite a newer preview. [Figma's description of conflicting updates](https://www.figma.com/blog/how-figmas-multiplayer-technology-works/) explains the ordering problem. vanGogh keeps the useful distinction between predicted and acknowledged edits while one local server sequences changes.

Separating log writes from snapshot creation keeps full document serialization off the usual edit path. [SQLite's write-ahead logging notes](https://www.sqlite.org/wal.html) explain the checkpoint tradeoff. vanGogh uses its own file format and JSON transaction log. Its snapshot still holds the file lock, which can delay edits on a large document.
