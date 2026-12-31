# Local server API

Use the editor's loopback origin and the `/api` prefix. The [route groups](../../crates/vangogh-server/src/api/routes.rs)
define methods and paths. The [HTTP client](../../apps/web/src/api/http.ts) shows request
construction and the [client contract](../../apps/web/src/api/types.ts) names the response types.
Browser writes, WebSocket upgrades and private agent questions must pass the server's
[host and origin checks](../../crates/vangogh-server/src/guard.rs).

## Sync protocol

Open a WebSocket at `/api/files/{id}/sync`. See the generated
[client messages](../../packages/engine/src/generated/ClientMessage.ts) and
[server messages](../../packages/engine/src/generated/ServerMessage.ts).
The [Rust handler](../../crates/vangogh-server/src/ws.rs) and [wire types](../../crates/vangogh-server/src/wire.rs)
are authoritative. The [engine client](../../packages/engine/src/sync.ts) applies events in order.

- `welcome` carries the current document. The optional `resume` query identifies an editing
  session for reconnecting. AI conversations have separate identifiers.
- Use a new `clientSeq` for each command. Match its `ack` or `reject` by sequence.
  All tabs receive committed edits through `applied`.
- `welcome` and `disk.conflict` can include `journalIssue` when a pending save needs the
  original edit journal restored. Then send `{ "type": "disk.retry", "clientSeq": 7 }`
  to retry the checked snapshot. A first edit rejected before a pending snapshot reports
  `journal_changed` directly. Only `disk.keepBoth` with the confirmed revision can set
  aside an external design revision. Neither operation bypasses journal checks.

## AI

`GET /api/ai/status` returns [runtime status](../../packages/engine/src/generated/AiStatus.ts).
Use `?refresh=codex` or `?refresh=claude-adapter` to recheck a specific installation.
Readiness and account usage can update independently. A configured account can still reject
a request. [Authentication and billing handlers](../../crates/vangogh-server/src/api/assistant.rs)
forward explicit sign-in, cancellation and metered account choices. Native CLIs own sign-in.
The private bridge endpoints are internal to the server.

### AI over the sync socket

`ai.run` starts a request. Match `ai.started` by sequence and track its run ID across
`ai.event`, `ai.draft` and `ai.run` updates. The welcome lists a waiting suggestion by its
summary; use `ai.preview` to request the draft you show. Review and cancellation use `ai.accept`, `ai.reject`
and `ai.cancel`. See [review checks](../../crates/vangogh-server/src/ai/review.rs).

Read and answer pending native decisions at `/api/files/{id}/runs/{rid}/requests`.
Each request belongs to its original run. The run's `steer` route supports an active
Codex turn. Switching providers affects future turns. See
[session replay and portability](../../ARCHITECTURE.md#session-replay-and-portability).

## External runs

The [standalone MCP client](../../crates/vangogh-mcp/src/http.rs) uses
`POST /api/files/{id}/runs`, followed by the run's `calls` and `finish` endpoints.
These [external runs](../../crates/vangogh-server/src/external.rs) stage work without
starting an embedded provider.

An external run has no limit on its calls, changes or time. It ends when its agent finishes
or cancels it, or when a person stops it. At most eight can work on one file at once.

An agent that sends `attached: true` when it starts a run also holds the run's connection.
The 201 answer is then `application/x-ndjson`: its first line is the same JSON, and the body
stays open until the run ends. When the agent closes the connection, or its process dies, the
run ends. What it staged waits for review, even in Apply mode. Without `attached`, a run
whose agent disappears stays open until a person stops it or the server restarts.

Stop, Pause AI and a server shutdown keep what a run staged. Only an agent that cancels its
own run gives its changes up. Once a run stopped before its agent finished, only a person can
accept, reject or cancel it; an agent that tries gets 403 `policy`.

### Going on with a suggestion

`continues: runId` starts no new run. It puts one that waits for review back to work, with
everything it staged, its scope, skill and session, so those fields and `mode` are refused next to it.
A suggestion that waited for a person does so again, so `mode` is now `suggest`. `prompt` joins the
run's `steering`. `stepCount`, the steps and snapshot usage go on from where they were, and the
deliverables declared with `track_work` still count. `createdAt` is when it went back to work. The
saved copy stays on disk until the run ends.

Only the same agent may do this. It gets 403 `policy` after a person's Stop, once any part was
accepted or rejected, and after the read access changed, and 409 `conflict` when the design changed
under the suggestion.
`GET /api/files/{id}/runs?agent=name` lists the runs that agent may go on with.

### Exporting unreviewed work

`POST /api/files/{id}/export` and `…/export/pdf` take an optional `run`: an external run that works
or waits for review. They then draw the design as that run leaves it, within what it may read.

### Snapshot results

`get_snapshot` inspects one layer on the run’s draft. To see its surroundings,
use the enclosing frame as `node`, the target as `crop`, and optional `padding`
in design units. A single layer is rendered in isolation. A slice shows its
area of the page and requires page access.

Read the result text even when the optional `image` is absent. After a
successful image delivery, the same authorized view can refer to the
numbered PNG in the current run. If the image left the agent’s context,
repeat the call with `resend: true`. Edits invalidate references. The effective scale and
raster dimensions are returned with the result. A detail crop only checks that detail.

The final run’s optional `usage.snapshots` and `usage.snapshotPixels` count
PNG deliveries and their pixels. Provider token counts are reported separately.

## Versions

[File and project versions](../../crates/vangogh-server/src/versions.rs) expose saved
content, comparisons and restores. Historical images use the version's `images/{hash}` route.

### Restore this screen

Request the [restore plan](../../crates/vangogh-server/src/restore_screen.rs) at
`GET /api/files/{id}/versions/{vid}/screens/{screen}`. Its `restore` subroute accepts
the confirmed choices by POST. Restoring a shared component can also affect other screens.
