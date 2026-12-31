# 05 — Audit: server, sync, storage

*Read-only audit, 2026-11-19, commit `c278e85`. Scope: `vangogh-server`, `vangogh-sync`, `vangogh-store`,
`vangogh-auth`, `vangogh-versions`, `vangogh-mcp`, `vangogh-cli`, `vangogh-loadtest`, `vangogh-bench`, `deploy/`,
`scripts/hosted-dev.sh`.*

## Top five findings

1. **Every edit runs an fsync while holding the document lock; local mode has no group commit.** `commit()` holds
   the per-document `tokio::Mutex<DocState>` and awaits `store.append` (`docs.rs:1130-1160`), which ends in
   `write_all` + `sync_data` (`vangogh-store/src/fs.rs:175-186`) **(verified)**. Still under the lock,
   `committed()` appends to the history file with synchronous `std::fs` on the runtime thread (`docs.rs:1168`);
   past 4 MB that reads and atomically rewrites the whole file (`history.rs:60-73`). A group-commit actor exists
   (`docs.rs:1179-1240`) but only hosted mode uses it; local passes `inbox: None` (`docs.rs:497-503`) **(verified)**.
   The v0 socket loop awaits each `exec_step` serially (`ws.rs:469`): bursts (colour drags, nudges, typing) become N
   serial lock + layout + fsync round trips. fsync is slow on btrfs (Fedora's default). Lag cause #1 after the debug
   build. Confidence: high mechanism, medium-high impact.
2. **Snapshots hold the document lock across serialisation and three fsyncs.** `DocHub::snapshot`
   (`docs.rs:607-635`) does, under the lock: full `vangogh_io::to_bytes`, `put_snapshot` (temp file + fsync + rename
   + directory fsync + log truncate, `fs.rs:255-285`), then `ws.note_saved`, which rewrites `vangogh.project.json`
   atomically with another fsync (`workspace.rs:774-789`) **(verified)**. It runs after every 2 s quiet period
   (`docs.rs:21`) and when the last client leaves; an edit just after a pause waits for all of it. `Document` is
   copy-on-write, so a cheap clone under the lock with serialisation outside is easy. Confidence: high.
3. **The hosted/multiplayer stack (~15.7k LOC) can't be reached from the app, but local mode pays for it.** The
   web client never speaks `vangogh.sync.1`; the server refuses it locally (`ws.rs:174`) **(verified)**. There is no
   sign-in/org/team/member/share UI (no `/auth`, `/orgs`, `/me`, `/members` calls in `apps/web`); magic links are
   only logged (`hosted_api.rs:177`). It is compiled in unconditionally (`vangogh-server/Cargo.toml:27-29`;
   `vangogh-store` enables `pg` — sqlx, object_store — by default) **(verified)**. Runtime costs in local mode:
   `st.core.clone()` per commit (`docs.rs:1141`); a 4,096-record catch-up window of full transactions per loaded
   document (`vangogh-sync/src/server.rs:17, 505`), never used locally; two deep `tx` clones per commit in
   `record_applied` (`server.rs:367-380`); tombstones pruned only on the hosted branch (`docs.rs:623`).
4. **Home-page polling does whole-workspace disk reads; opening the editor loads the document twice.**
   `useActiveSessions`/`useFilesStatus` poll every 15 s (`queries.ts:128-129`) **(verified)**. `/sessions/active`
   parses every session JSON in every project with synchronous `std::fs` under the global Sessions lock
   (`status.rs:33-46`, `sessions.rs:388-410`) — the lock AI runs need to finish (`ai.rs:1721`). `/files/status` does
   `read_dir` plus a full comments-file parse per file under the global Comments lock (`status.rs:49-65`,
   `comments.rs:260`). `/screens/recent` fully loads up to 8 documents (`api.rs:501-537`). The editor's
   `GET /files/{id}/document` only marks the file opened (`EditorPage.tsx:234` → `api.rs:133`); the WebSocket
   welcome sends it again.
5. **AI runs block a runtime worker and can knock editors off.** `get_snapshot` rasterises synchronously inside the
   async agent loop (`vangogh-ai/src/agent.rs:892` → `1038`). Every streamed text delta becomes its own broadcast
   (`agent.rs:466`, `ai.rs:1366-1376`) into a 1,024-slot channel (`docs.rs:31`). A v0 socket stuck behind the lock
   (behind a snapshot, or behind `conclude`, which writes drafts and run logs synchronously under the lock,
   `ai.rs:1702-1708`) falls behind, is force-closed (`ws.rs:510-515`) and reconnects to a full-document welcome —
   consistent with "sometimes misbehaves". Confidence: high mechanism, medium frequency.

## How it works

- **Process model.** One multi-thread tokio runtime, axum on `127.0.0.1:7410`. Background tasks: blob sweeper (6 h),
  idle-unload sweep (60 s; unload after 10 min), font fingerprint poll (5 s), one global version worker; per open
  document a snapshot-debounce task and an idle-checkpoint task (`docs.rs:509-515`). Child processes: the
  claude-adapter sidecar (`ai.rs:1846`), Lens worker threads that start dev servers and a capture browser
  (`lens.rs:655`), Interact proxy servers (`live.rs:262-286`).
- **Documents in memory.** `DocHub`: file id → `OnceCell<Arc<OpenDoc>>` under one mutex; loads outside it
  (`docs.rs:403-424`). Each `OpenDoc` is one big `tokio::Mutex<DocState>` (document, undo sessions, sync core, runs) —
  not an actor in local mode.
- **Protocol.** v0 WebSocket `/api/files/{id}/sync` (`ws.rs:20-130`). Client: `exec`, `undo`, `redo`, `select`,
  `discardGroup`, `ai.run`, `ai.accept`, `ai.reject`, `ai.revert`, `ai.cancel`. Server: `welcome` (full document,
  runs, drafts), `applied` per transaction (ops only); each `ack` is held until its `applied` has gone out
  (`ws.rs:529-535`). JSON serialised separately for every socket.
- **Persistence.** Per commit: op log append with fsync → history append (no fsync) → broadcast → mark dirty;
  snapshot after 2 s quiet; crash recovery replays the op log over the snapshot (`docs.rs:1311-1350`).
- **AI runs.** `tokio::spawn(run_task)` (`ai.rs:492`) on a copy-on-write `Draft`; tool ops stream as `ai.draft`
  deltas, text as `ai.event`; `conclude` (`ai.rs:1568`) lints off-lock on a blocking thread, applies Apply-mode
  results or saves the draft for review.
- **Versions.** One bare git repo per project at `.vangogh/versions.git` (gix); one serial worker over an unbounded
  channel (`versions.rs:265-327`) on blocking threads behind an flock; triggers: 180 s idle, last client leaving,
  close, AI accept/apply, "Save version". Well built.

## Lag causes, ranked

1. fsync per commit under the lock. 2. Snapshot under the lock. 3. Home polling and the double document load.
4. AI snapshot rendering on the runtime plus the broadcast flood. 5. Smaller, all under the lock or on the
runtime: sync-core clone and 4,096-transaction window; codegen lowering under the lock (`code.rs:39-45`); text
re-measuring on load and on every font change across all documents (`docs.rs:550-561, 666`); project-index and
comments writes with synchronous fsync under global locks (`workspace.rs:233, 351, 402, 435`;
`comments.rs:219-234`); thumbnail renders with unbounded parallelism (`thumbs.rs:68`) while exports are serialised
(`export.rs:19-25`). Not a cause: library thumbnails are LRU-cached (`libraries.rs:204-229`).

## Correctness and reliability

- Crash safety is mostly good: op log fsynced per record; atomic snapshots with directory fsync
  (`vangogh-io/src/lib.rs:142-185`); torn last line tolerated.
- Gap: local lsns are not stored on disk (`fs.rs:104`). A crash between snapshot rename (`fs.rs:270`) and log
  truncate (`fs.rs:274`) replays the whole log over a snapshot that already contains it; records that no longer
  apply are skipped with a warning (`docs.rs:1336-1344`) — the document can diverge silently. Medium.
- Races look deliberately handled (shared loads, closing under the lock, run start/cancel window `ai.rs:500-516`,
  accept failing on conflict).
- Panics: 41 `unwrap` (mostly std `Mutex`) and 107 `expect` in non-test server code; `vangogh-store`'s 156 unwraps
  are in test harnesses shipped as public modules (`conformance`, `mem`, `PgHarness` under the default feature).
- ~30 non-channel `let _ =` (mostly cleanup deletes `workspace.rs:1026-1039`; version handles
  `docs.rs:759, 856, 1038`, `ai.rs:1671`); a dropped AI comment reply at `api.rs:321`; history write failures only
  warn.
- Unbounded memory: version-job, Lens-event (`lens.rs:642`) and hosted-inbox channels; `DocState.runs` never pruned
  while loaded (steps, context, text; every run's info goes into every welcome); the catch-up window.

## Scope

- Hosted-only, unreachable from the web: `vangogh-auth` (3.1k), `vangogh-sync` (3.2k; its client `Reconciler` used
  only by server tests), `vangogh-loadtest` (2.9k), `vangogh-store` pg/auth/meta/harness (2.5k), `hosted.rs`,
  `hosted_api.rs`, `accounts.rs`, `access.rs`, `sync.rs` + hosted tests (4.1k); hosted branches threaded through
  core files (23 hits in `docs.rs`, 31 in `workspace.rs`, 20 in `ws.rs`); `deploy/`, `scripts/hosted-dev.sh`.
- Keep: `vangogh-mcp` (drives the external-runs endpoints), `vangogh-cli`, `vangogh-versions`.
- `vangogh-bench` gates CI but times only document/IO/render operations (`lib.rs:1-6`), not lock/fsync/WebSocket.
- Routes the web never calls: `/files/{id}/variables/local`, `/styles`, `/components`, `/component_sets`
  (`design_system.rs:33-36`); `POST /files/{id}/definitions` (`libraries.rs:45`); `/projects/{id}/design-sense`
  (`lib.rs:301`); `GET /projects/{id}/versions` (`lib.rs:294`); all 17 hosted routes (`lib.rs:324-344`).
- Duplicates: run review has three entry points (WebSocket `ai.*`; beacon `POST /files/{id}/sessions/{s}/decision`
  `api.rs:916`; external `POST /runs/{rid}/{decision}` `external.rs:596`) — legitimate, but should share one service.
- Leftovers: misplaced doc comment `docs.rs:1071`; empty `impl FsStore {}` `fs.rs:141`.

## API surface

~112 local route lines (97 in `lib.rs` + 15 merged from `design_system.rs`, `libraries.rs`) and 17 hosted.
Workspace (health, workspace, profile, fonts ×6, fs/dirs, reveal) · projects and files (CRUD, open, files, import,
duplicate, document, recent, status, trash ×5) · editing (WebSocket sync, blobs, export png/pdf/vangogh,
thumbnail, lint, code, history) · AI (sessions fork/handoff/continue, runs (MCP), decision, ai/status, ai/pause,
ai-policy, skills, research ×5, code-runs, comment fixes) · comments ×7, activity · versions (~14 + named) ·
design system and libraries (~15) · Lens ×6 and Live ×4. The MCP uses files, document, commands, ai-policy,
lint-config and external runs.

## Proposed layering

- **Transport**: `http/<area>.rs` routers, `ws/v0.rs`, guard middleware. Hosted transport (`ws/sync.rs`, `access`,
  `hosted_api`) behind a `hosted`/`team` cargo feature or a separate crate.
- **Application services**: `DocService` (join, exec, undo), `RunService` (AI lifecycle), one `ReviewService` for
  all three review paths, `VersionService`, `LibraryService`, `LensService`, `LiveService`, `HomeStatus` (in-memory
  per-file status cache invalidated by events, replacing polling scans).
- **Domain**: `vangogh-doc`, `vangogh-commands`.
- **Storage**: `DocStore` plus one async "project journal" for history, runs, drafts, comments, sessions — every
  write on a blocking thread and batched.
- **Document runtime**: a per-document actor in local mode too (reuse `docs.rs:1179`): group-commit fsync off the
  hot path; snapshot from a CoW clone serialised outside the lock; no sync core in local mode.
- **Splits**: `ai.rs` → `provider.rs`, `run.rs`, `review.rs`, `code_run.rs`; `docs.rs` → `hub.rs`, `doc_state.rs`,
  `persist.rs`, `hosted_actor.rs`; `lens.rs` → `api.rs`, `meta.rs`, `worker.rs`, `apply.rs`.
