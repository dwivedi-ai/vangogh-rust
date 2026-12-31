# Local Server API — v0

`vangogh-server` listens on `http://127.0.0.1:7410` (loopback only). In development, the web app
(Vite, port 5173) proxies `/api` to it. All bodies are JSON, all timestamps are ISO-8601 UTC
strings, and all IDs are ULID strings.

This is the contract between `apps/web` and `crates/vangogh-server`. Change both sides together.

## Types

The TypeScript side of every type here is **generated from the server's Rust types** (ts-rs, `pnpm gen:contracts` →
`packages/engine/src/generated/`; H1 D8): REST responses (`Project`, `FileMeta`, `SessionInfo`, `RunRecord`,
`LayerHistory`, … — `crates/vangogh-server/src/{model,wire,sessions,comments,…}.rs`) and the sync socket's
`ServerMessage` / `ClientMessage` unions (`wire.rs`, `ws.rs`). `gen-contracts.sh --check` fails when they drift. The
listings below are for reading; the generated files are the contract.

```ts
type Project = {
  id: string;              // ULID, stored in <project>/vangogh.project.json
  name: string;
  description: string;
  path: string;            // absolute folder path
  createdAt: string;
  updatedAt: string;       // latest of project config or any file change
  fileCount: number;
  linked: boolean;         // opened from a folder outside the workspace (listed in
                           // <workspace>/.vangogh-workspace/linked-projects.json); deleting only unlinks it
};

type FileMeta = {
  id: string;              // ULID, stored in vangogh.project.json "files" map
  projectId: string;
  projectName: string;
  name: string;            // display name; on disk "<name>.vangogh"
  createdAt: string;
  updatedAt: string;
  lastOpenedAt: string | null;
  starred: boolean;
  pageCount: number;
  screenCount: number;     // top-level frames across pages
  thumbnailUrl: string | null;  // `/api/files/:id/thumbnail?v=<version>`: changes with every save; null when the
                                // first page shows nothing (no request that can only come back empty)
};

type ProjectDetail = Project & { files: FileMeta[] };

// Trash (docs/15 § Routes /trash). Files wait in <project>/.vangogh/trash/ ("<fileId> <fileName>" +
// a "<fileId>.json" sidecar with the file's entry); projects in <workspace>/.trash/ (with
// ".vangogh/trashed.json" = { deletedAt, folder }).
type TrashedFile = { id: string; projectId: string; projectName: string; name: string; deletedAt: string;
                     pageCount: number; screenCount: number };
type TrashedProject = { id: string; name: string; deletedAt: string; fileCount: number };
type TrashList = { projects: TrashedProject[]; files: TrashedFile[] };   // newest first

type ApiError = { error: { code: string; message: string; [more: string]: unknown } };   // with 4xx/5xx status;
// a few refusals carry more on the error object for the client to act on (`plan`, `path`: § Lens)
// Every error has this shape, including bodies the server can't read (not JSON, the wrong shape,
// no JSON content type: code "invalid_request", status 400 / 422 / 415). 409 means the request
// conflicts with the current state (retry after it changes); 500 is the server's fault.

// AI sessions (docs/16 § Sessions): one file per session, <project>/.vangogh/sessions/<id>.json, and its
// conversation (each run's messages, one JSON line each: { runId, message }) in <id>.messages.jsonl. A provider
// that keeps no conversation (the Anthropic API: vangogh-server --anthropic-api-key) gets it again at the start
// of each run of the session, with prompt caching; claude-adapter continues its own Claude Code session.
type SessionState = "running" | "review" | "applied" | "failed" | "idle";
type SessionInfo = {
  id: string; projectId: string; name: string;      // auto-named from the first prompt
  createdAt: string; updatedAt: string; archived: boolean;
  forkOf: { sessionId: string; runId: string } | null;
  state: SessionState; runCount: number;
  pending: number;                                   // runs awaiting review
  fileIds: string[]; lastPrompt: string | null;
  context: ContextUse | null;   // context-window use as of the latest run that measured it (P2.2.4b);
                                 // null until one has; a fork starts with its source's as of the forked run
  continuedFrom: string | null; continuedIn: string | null;   // "Continue in new session" links (S4.3)
};
// "Continue in new session" (S4.3): what the editable handoff card starts from. summary: the AI's summary of the
// session's record (one request, no tools, its latest model); null with `error` saying why (AI off, the request failed).
type SessionHandoff = { summary: string | null; facts: string[]; error: string | null };
// How full a conversation's context window is, as of a run's last reply (crates/vangogh-ai/src/context_use.rs).
type ContextUse = {
  tokens: number;   // that request's whole prompt (input + cache_creation_input + cache_read_input tokens) plus the
                    // reply's output tokens (it joins the next prompt). Only as of the last reply: after Claude Code
                    // compacts the conversation, the next run's number is lower.
  window: number;   // the model's context window
  windowSource: "provider" | "table";  // provider: GET /v1/models/{id} max_input_tokens (claude-adapter: what
                    // Claude Code reported as modelUsage.contextWindow; the Anthropic Models API); table: vanGogh's
                    // per-model table (1M for current models and [1m] variants, else 200k)
  model: string | null;                // the model that answered (message_start.message.model)
};
type SessionRun = RunInfo & { fileId: string; text: string; steps: { tool: string; ok: boolean; summary: string }[] };
type SessionDetail = SessionInfo & { runs: SessionRun[] };

// Comments (docs/10 § Comments): <project>/.vangogh/comments/<fileId>.json
type CommentAnchor = {
  pageId: NodeId;
  nodeId?: NodeId | null;                    // the layer the pin follows
  offset?: { x: number; y: number } | null;  // from the layer's top-left (page units); required with nodeId
  point: { x: number; y: number };           // page position when placed (used without/after the layer)
};
type Comment = { id: string; author: { kind: "user"; name: string } | { kind: "ai" }; body: string; createdAt: string;
                 runId?: string | null };     // AI replies link the run they report on
type CommentThread = { id: string; anchor: CommentAnchor; resolved: boolean; createdAt: string; updatedAt: string;
                       sessionId?: string | null; comments: Comment[] };
type ThreadResponse = CommentThread & { ai?: { runId: string; sessionId: string } };   // set when @ai started a run

// Skills (docs/16 § Skills): SKILL.md = frontmatter (name, description, scope, mode, tools) + instructions.
// Sources by precedence: project (<project>/.vangogh/skills/<name>/SKILL.md) > user (~/.vangogh/skills/…,
// `vangogh-server --user-dir`) > built-in (crates/vangogh-ai/skills/).
type SkillScope = "selection" | "screen" | "page" | "file";   // max write scope, derived from the selection
type SkillInfo = { name: string; description: string; scope: SkillScope; mode: "suggest" | "apply";
                   tools: string[] | null;                    // allowed commands (null = all); reads + finish always allowed
                   source: "builtin" | "user" | "project"; overrides: "builtin" | "user" | null;
                   load: "manual" | "design" | "always";      // frontmatter `load:` (default manual = invoked with /name)
                   valid: boolean; problems: { line: number | null; message: string }[] };
type SkillDetail = SkillInfo & { content: string };            // the SKILL.md text
// `load: design` skills (built-in: design-sense) join every design run by themselves: every run
// without a skill (prompts, Visual edits, @ai threads) and every skill run whose tool list (none =
// all) has a command beyond node.rename (so not explain, not rename-layers). They have no scope or
// tools of their own and can't be invoked. `research-project` runs only as a research session.

// design-sense settings (<project>/.vangogh/config/design-sense.json).
type RuleNote = { rule: string; note: string; date: string };   // date YYYY-MM-DD
type DesignSenseConfig = { off: RuleNote[]; kept: RuleNote[] };
// off: rules dropped from the prompt (note = the owner's reason). kept: rule breaks the owner kept
// (note = the AI's one-line summary note naming [rule-id]); added when the person keeps a run's
// result (accepts all or part of it, Apply mode applied it, or it changed nothing), never on
// reject; later design runs carry them as "don't mention again".

// Research (S4.6c): `.vangogh/research/` holds the notes (R-001-<slug>.md, Markdown with a frontmatter)
// and sessions/<sessionId>.json (ResearchSession).
type ResearchBudget = { searches: number; pageReads: number; minutes: number };   // an estimate, shown before Start
type ResearchPlan = { questions: string[]; perspectives: string[]; budget: ResearchBudget };
type ResearchAnswers = { audience: string; goal: string; fixed: string };          // "" = skipped (inferred)
type ResearchSession = { sessionId: string; question: string; answers: ResearchAnswers;
                         plan: ResearchPlan | null; started: boolean; notes: string[]; created: string };
type NoteInfo = { id: string; title: string; question: string; status: string; created: string;
                  confidence: "high" | "moderate" | "low" | "very low" | string; answer: string;
                  session: string; file: string };            // answer = its first line
type ResearchStarted = { runId: string; sessionId: string };
```

Suggestions awaiting review are saved to `<project>/.vangogh/drafts/<fileId>/<runId>.json` and
restored when the file opens again (removed once accepted, rejected or cancelled). Runs that were
`running` when the server stopped, and saved suggestions that no longer fit the design, are
reported as `failed` with `error: "Interrupted: …"`.

## Modes and storage (6.1)

`vangogh-server --mode local` (the default) is everything this document describes: project folders
on this machine, byte for byte the layout from before Phase 6 (`crates/vangogh-store` `fs`;
`crates/vangogh-server/tests/local_golden.rs` holds it to a recorded tree). `--mode hosted` is the
self-hostable team server (D36): documents (snapshot + op log + session counter) and images in
Postgres and an object store (`--database-url`, `--object-store`), projects and files as rows,
and each project's journals (AI runs and drafts, layer history, comments, sessions, versions,
thumbnails, an image cache) under `--data-dir/projects/<projectId>/`. See § Hosted.

## Request policy (local only)

The API has no authentication yet, so every request must come from this machine
(`vangogh-server/src/guard.rs`, H1 S4):

- `Host` must be a loopback name (`localhost`, `*.localhost`, `127.x.x.x`, `[::1]`, any port);
  otherwise `403 forbidden`. This blocks DNS rebinding. `--allow-remote` turns this check off.
- Requests other than GET/HEAD/OPTIONS, and WebSocket upgrades, that carry an `Origin` must come
  from a loopback origin (`http://localhost:5173`, the Vite proxy, …); otherwise `403`.
- `POST /api/projects/:id/files/import` requires `Content-Type: application/json` (`415`
  otherwise), so cross-site callers always need a CORS preflight.

## Endpoints

| Method | Path | Body | Response |
|--------|------|------|----------|
| GET | `/api/health` | — | `{ ok: true, version: string }` |
| GET | `/api/workspace` | — | `{ root: string, name: string }` |
| GET | `/api/workspace/settings` | optional `?storage=false` | Workspace settings. `root` is the active location. `rootDisconnected`, `issue` and `disconnected` identify workspace and linked-folder problems. `readOnly`, `readOnlyProjects` (paths) and `readOnlyFiles` (IDs) have separate scopes. Skip storage to avoid a recursive size scan. |
| PUT | `/api/workspace/settings` | `{ root }` | Checks a writable absolute directory, then saves the preference for the next launch. Returns settings with `savedRoot`, `override` and `restartRequired`. HTTP 409 `workspace_busy` protects active work. |
| POST | `/api/workspace/reconnect` | — | Reacquires the selected workspace, retries pending saves and returns settings. |
| POST | `/api/workspace/cache/clear` | — | Clears eligible local thumbnails and log indexes. Returns settings and updated byte counts. |
| POST | `/api/workspace/restore` | `{ directory }` | Choose the backup directory containing the manifest and `.vangogh-backup.sha256`. Returns a fresh copy as a `Project` with the same project and file IDs. Existing projects, conflicting IDs and damaged copies prevent restore. The backup stays unchanged. |
| GET | `/api/profile` | — | `{ name }` — the local person (default "You"), `<workspace>/.vangogh-workspace/profile.json` |
| PATCH | `/api/profile` | `{ name }` | `{ name }`. 1–64 characters. New comments and replies are signed with it |
| GET | `/api/fonts` | — | `{ families: { family, styles: { weight, italic, name }[], bundled, features: string[], axes: { tag, min, max, default }[] }[] }` — fonts text can use (`features`: the OpenType feature tags its regular face has, for the Type settings toggles; `axes`: its variable axes, weight included): Geist first (bundled, variable: every weight, italics synthesized), then the system's families sorted by name, exactly as the text engine (`vangogh_render::fonts`) resolves them. Built in the background at startup (system enumeration takes seconds) and kept until the fonts change: each request compares a fingerprint of the font folders (modification times), so a font installed while vanGogh runs shows up on the next request (a watcher also checks every 5 s); text measurement and rendering reload their fonts, and open files' text in the changed families is measured again as one system change (session 0, label "Measure text again (fonts changed)"); opening a file does the same for its text in non-bundled fonts |
| POST | `/api/fonts/rescan` | — | `{ families }` like GET, rebuilt now (Missing fonts ▸ Rescan fonts; for fonts installed outside the usual folders) |
| GET | `/api/fonts/file?family=&weight=&italic=` | — | `font/sfnt`: the file of the installed face text in `family` at that weight (default 400) and slant draws with, for the browser engine, which has no system fonts (D22); the face's index in a collection file in `X-Font-Index`. 404 when the family isn't installed (other families aren't substituted) |
| GET | `/api/fonts/google` | — | `{ families: { family, category, styles: string[] ("400", "400i", …), axes?, installed }[] }`: the Google Fonts catalog, bundled with the server (lists offline), most popular first; `installed` once downloaded |
| POST | `/api/fonts/google/install` | `{ family }` | `{ family, faces, families }`: downloads the family's faces (TrueType) into `~/.vangogh/fonts/google/<family>/` (`$VANGOGH_FONTS_DIR`), registers them for text measurement and rendering (the browser engine gets them through `/api/fonts/file`), and returns the rebuilt font list. 404 for a family not in the catalog, 503 `offline` when Google can't be reached. Downloaded families are registered again at startup |
| GET | `/api/fonts/fallback?text=` | — | `{ family, weight, italic, locale, text }[]`: for each character (first 256), the installed family text falls back to when a run's fonts lack it, chosen by the character's script (`locale`: a language tag, `und` for none) as native text layout does, grouped by family and script; characters no font has are left out |
| GET | `/api/projects` | — | `Project[]` (most recently updated first) |
| POST | `/api/projects` | `{ name, description? }` | `Project` (201). Creates a folder named after `name` (deduplicated) |
| POST | `/api/projects/open` | `{ path, asFolder?: boolean, reconnect?: boolean, relink?: string }` | Returns a `Project` and opens its absolute path in place. An ordinary folder without a manifest becomes a project. External folders stay linked at their original paths. Invalid and workspace-owned paths return 400. Missing folders return 404. See Lens for `looks_like_codebase` and `asFolder`. Set `reconnect: true` only to retry a known registration. It never creates a project. If a known linked project moved, opening its new location can return HTTP 409 `moved_project` with `error.relink`. After explicit confirmation of both paths, resubmit `{ path, relink }` with that value. The server verifies the reservation, manifest and conflicts again. |
| POST | `/api/projects/:projectId/backup` | `{ directory }` | Saves an idle project into a new directory under the chosen external parent. Returns `{ path, files, bytes, missingBlobs, corruptBlobs }`. A rescue copy may contain damaged entries. Keep earlier backups when either count is nonzero. HTTP 409 `backup_conflict` covers pending work and concurrent source changes. |
| GET | `/api/fs/dirs?path=` | — | `{ path, parent: string \| null, entries: { name, path, isProject }[], vangoghFiles: number, isProject: boolean, truncated: boolean }` — sub-folders of `path` (default: home), hidden ones left out, max 500 (folder browser for Open folder) |
| POST | `/api/reveal` | `{ projectId? , fileId? }` | 204. Opens the system file manager at the project folder (or the file's folder) |
| GET | `/api/projects/:projectId` | — | `ProjectDetail` |
| GET | `/api/projects/:projectId/assets` | — | `{ assets, skipped }`. Reconciles visible originals with immutable revisions. Read-only projects expose the last inventory. Each record names its current hash and earlier revisions. |
| GET | `/api/projects/:projectId/assets/:assetId/preview?hash=` | — | The verified bytes of an indexed revision. Omit the hash for the current version. Raster previews use their image format. UTF-8 text and Markdown up to 256 KiB without binary control characters are returned as `text/plain` with `nosniff`. The server never fetches source URLs. |
| GET | `/api/projects/:projectId/guidance` | — | `{ brief, decisions, revision? }`. On edits supply the returned revision as a query parameter to detect another tab's changes. Use `revision=empty` when the response has no revision. |
| PUT | `/api/projects/:projectId/guidance?revision=` | `{ brief }` | Updated guidance. A stale edit returns HTTP 409 `stale_guidance`. |
| POST | `/api/projects/:projectId/guidance?revision=` | `{ text, reason?, source?, scope?, layers?, supersedes? }` | Records a decision or explicitly supersedes a previous one. Large layer selections use a compact file scope and the complete `layers` ID array. Returns updated guidance. |
| PATCH | `/api/projects/:projectId/guidance/:decisionId?revision=` | `{ text, reason?, source?, scope?, layers? }` | Updates a decision. An older client retaining the same scope also retains the full target list. |
| DELETE | `/api/projects/:projectId/guidance/:decisionId?revision=` | — | Forgets the decision and returns updated guidance. |
| PATCH | `/api/projects/:projectId` | `{ name?, description? }` | `Project` (renaming does **not** move the folder) |
| DELETE | `/api/projects/:projectId` | — | 204. Moves the folder to `<workspace>/.trash/` (writes `.vangogh/trashed.json` first). A linked project is only removed from the workspace |
| POST | `/api/projects/:projectId/files` | `{ name? }` | `FileMeta` (201). Default name "Untitled", deduplicated |
| POST | `/api/projects/:projectId/files/import?name=` | `.vangogh` JSON with `Content-Type: application/json` | `FileMeta` (201). Validates the design and all carried image bytes before publishing referenced originals into the project. Invalid payloads return 400. `name` defaults to “Imported” and drops a trailing `.vangogh`. Limit 256 MiB. |
| GET | `/api/files/:fileId/export/vangogh` | — | An attachment named `<name>.vangogh` with a `blobs` map of referenced images keyed by SHA-256. The full project backup also includes history, sessions, proposals and unused assets. An unavailable required image blocks portable, PNG, JPG and PDF exports with HTTP 409 `missing_asset` and `error.hash`. Project blob collection waits at least 24 hours, checks idle projects after purge and every six hours, and preserves references in designs, proposals, history and other durable records. |
| GET | `/api/files?starred=true` | — | `FileMeta[]` — all files (or only starred), most recently updated first |
| GET | `/api/files/status` | — | `{ [fileId]: { pendingSuggestions, runningRuns, openComments } }` — only files with something to show (Home badges) |
| GET | `/api/screens/recent` | — | `{ id, fileId, fileName, projectName, name, device, w, h }[]` — up to 12 screens (3 per file) of the 8 most recently opened files (Home → Recent screens) |
| GET | `/api/sessions/active` | — | `(SessionInfo & { projectName })[]` — sessions running or awaiting review across projects, most recent first (max 12) |
| GET | `/api/files/recent` | — | `FileMeta[]` (by `lastOpenedAt`, then `updatedAt`, max 50) |
| GET | `/api/files/:fileId` | — | `FileMeta` |
| PATCH | `/api/files/:fileId` | `{ name?, starred? }` | `FileMeta` |
| POST | `/api/files/:fileId/duplicate` | — | `FileMeta` (201) |
| DELETE | `/api/files/:fileId` | — | 204. Moves to `<project>/.vangogh/trash/` |
| GET | `/api/files/:fileId/document` | — | `Document` JSON snapshot (see `vangogh-schema`). Marks the file as opened |
| POST | `/api/files/:fileId/blobs` | raw image bytes (PNG, JPEG, GIF or WebP; type sniffed from the bytes) | `{ hash, width, height, mime, bytes }` (201). Stored once per project in `<project>/.vangogh/blobs/<sha256>`; `hash` is what image paints reference. 400 for other types, damaged files or sides over 32768 px; 413 over 32 MB |
| POST | `/api/files/:fileId/export` | `{ ids: string[], format: "png" \| "jpg", scale?: number }` | `image/png` or `image/jpeg`: the layers drawn together (the union of their export bounds) by the native Skia renderer at `scale` (default 1; more than 0, at most 64), images from the project's blobs (converted into the document's colour profile); JPG over white; a Display P3 document's image carries the Display P3 profile. 400 for unknown layers, 0 / more than 500 ids, a bad scale or an image over 16 384 px a side or 64 MP. Native renders (images and PDFs) run one at a time per server; the rest wait their turn |
| POST | `/api/files/:fileId/export/pdf` | `{ ids: string[], title? }` | `application/pdf`: a vector PDF, one page per layer (in order) sized to its export bounds (1 px = 1 pt), drawn by the native Skia renderer (fonts embedded, images from the project's blobs). `title` defaults to the file's name. 400 for unknown layers or 0 / more than 500 ids |
| GET | `/api/files/:fileId/blobs/:hash` | — | The image bytes with their content type and `Cache-Control: public, max-age=31536000, immutable` (content-addressed). 404 if the hash isn't in the file's project |
| GET | `/api/ai/status` | — | `{ available: boolean, provider: "claude-adapter" \| "demo" \| null, message: string, claudeCodeVersion?: string, usageWarning: { limit: string, utilization: number \| null, resetsAt: string \| null } \| null, paused: boolean, usage: { [window: string]: number } }` (`message` = the state or, when unavailable, only the reason — every surface already says the AI is off; `demo` = the offline demo AI, `vangogh-server --ai-demo`; `usage` = subscription utilization 0–1 per usage window as claude-adapter last reported it, camelCase window names such as `fiveHour`, `sevenDay`; `{}` when unknown; `usageWarning` = Claude Code says the subscription is approaching the named limit (claude-adapter `usage.limit_warning`; camelCase `limit`, RFC 3339 `resetsAt`), null when it names none — shown in Settings ▸ AI only) |
| POST | `/api/ai/pause` | `{ paused }` | AI status. Pause AI (kill switch): new runs are refused (`ai_paused`) and running runs are cancelled; `false` resumes. Not persisted across restarts |
| GET | `/api/projects/:projectId/ai-policy` | — | `{ allowApply: boolean, maxScope: "selection" \| "file", confirmDeletesFrom: number, readScope: "file" \| "pages" \| "selection", researchWeb: boolean }` (defaults `true`, `"file"`, `10`, `"file"`, `true`), from `<project>/.vangogh/config/ai-policy.json`. `readScope` limits what a run sees (context + reading tools) to the pages of its layers or the layers themselves; anything narrower than `file` refuses whole-file runs with code `policy`. `researchWeb`: the legacy key for **Internet access**; design, code, and research runs may search and read the web through claude-adapter. Queries and URLs go to external services. Research planning stays offline |
| PUT | `/api/projects/:projectId/ai-policy` | the policy | the policy. `confirmDeletesFrom` 1–10000 |
| GET | `/api/projects/:projectId/sessions` | — | `SessionInfo[]` (most recently active first, archived included) |
| POST | `/api/projects/:projectId/sessions` | `{ name? }` | `SessionInfo` (201). Default name "New session" (renamed after the first prompt) |
| GET | `/api/projects/:projectId/sessions/:sessionId` | — | `SessionDetail` |
| PATCH | `/api/projects/:projectId/sessions/:sessionId` | `{ name?, archived? }` | `SessionInfo` |
| POST | `/api/projects/:projectId/sessions/:sessionId/handoff` | — | `SessionHandoff`: the AI's summary of the session plus the facts vanGogh recorded (files, accepted/rejected/undone counts, suggestions waiting for review, the last request); facts only, with `error`, when the summary can't be had |
| POST | `/api/projects/:projectId/sessions/:sessionId/continue` | `{ handoff }` | `SessionInfo` (201): a new empty session (named after its first prompt) with `continuedFrom`; the old one gets `continuedIn`. Its first run gives the model the handoff (≤ 8000 chars; 400 if empty) before the task; the transcript shows the person's own words |
| GET | `/api/files/:fileId/comments` | — | `CommentThread[]` (oldest first) |
| POST | `/api/files/:fileId/comments` | `{ anchor, body }` | `ThreadResponse` (201). A body that mentions `@ai` starts a run (below) |
| POST | `/api/files/:fileId/comments/:threadId/replies` | `{ body }` | `ThreadResponse`. Reopens a resolved thread; `@ai` starts a run |
| POST | `/api/files/:fileId/comments/:threadId/ai` | — | `ThreadResponse` ("Ask AI to resolve") |
| PATCH | `/api/files/:fileId/comments/:threadId` | `{ resolved?, anchor? }` | `CommentThread` |
| DELETE | `/api/files/:fileId/comments/:threadId` | — | 204 |
| DELETE | `/api/files/:fileId/comments/:threadId/replies/:commentId` | — | `CommentThread` (400 for the first comment: delete the thread) |
| POST | `/api/projects/:projectId/sessions/:sessionId/fork` | `{ runId }` | `SessionInfo` (201): a new session "<name> (fork)" with `forkOf`, whose Claude conversation continues from the end of `runId`; the runs up to it are copied as history (they keep their original `sessionId`, so clients render them read-only; `runCount`/`state` count only the session's own runs). 409 `invalid_state` while that run is running |
| GET | `/api/trash` | — | `TrashList` (deleted projects + deleted files of live projects) |
| POST | `/api/trash/files/:fileId/restore` | — | `FileMeta`. Back in its project, same id (comments, sessions and runs still apply); the name gets " 2" if it was taken meanwhile |
| DELETE | `/api/trash/files/:fileId` | — | 204. Deletes the file for good, with its comments, drafts, run log and oplog |
| POST | `/api/trash/projects/:projectId/restore` | — | `Project`. The folder moves back into the workspace (folder name deduplicated) |
| DELETE | `/api/trash/projects/:projectId` | — | 204. Deletes the project folder for good |
| DELETE | `/api/trash` | — | `{ removed: number }`. Empties the trash |
| GET | `/api/projects/:projectId/skills` | — | `SkillInfo[]` (one per name, highest precedence; invalid user/project skills listed with `problems`) |
| GET | `/api/projects/:projectId/skills/:name` | — | `SkillDetail` |
| PUT | `/api/projects/:projectId/skills/:name` | `{ content }` | `SkillDetail`. Creates or replaces the project skill; 400 with the first problem ("line N: …") if invalid or if `name:` differs |
| DELETE | `/api/projects/:projectId/skills/:name` | — | 204. Project skills only (404 otherwise) |
| POST | `/api/skills/validate` | `{ content }` | `{ ok, problems }` (live validation while editing) |
| GET | `/api/projects/:projectId/design-sense` | — | `{ config: DesignSenseConfig, rules: [{ id, skill, text }] }`: the project's design-sense settings (400 naming the problem when the file is broken) and every rule id of the skills that load by themselves |
| PUT | `/api/projects/:projectId/design-sense` | `DesignSenseConfig` | like GET. 400 naming unknown rule ids; empty dates become today. Turning a rule off drops it from every later design run's prompt |
| POST | `/api/files/:fileId/research` | `{ question, audience?, goal?, fixed?, model? }` | `ResearchStarted` (201): a new session "Research · <question>" and its **plan** run (read-only; reads the design and the project folder — on a team server there is no project folder, so only the design and the project's notes — proposes 1–8 questions with a budget; no web). If the run can't start (policy, paused, busy) nothing is left behind: no session, no record; a `readScope` narrower than `file` refuses research with code `policy`. The three opening fields are optional ("" = infer it from the project). Follow the run like any (`ai.*` on the file's socket; `skill: "research-project"`, status `completed`) |
| GET | `/api/projects/:projectId/research/sessions/:sessionId` | — | `ResearchSession` (404 if the session isn't a research session). `plan` is set once the plan run proposed one |
| POST | `/api/files/:fileId/research/:sessionId/start` | `{ questions?: string[], model? }` | `ResearchStarted`: the **research** run on the plan, in the same session. `questions` replaces the plan's (1–8; the budget follows: 5 searches, 4 page reads and 3 min per question, +2 min). Web search/fetch are on when the provider is claude-adapter and `researchWeb` allows; the run stops past its search or page-read budget, keeping the notes it saved. 400 without a plan. If the run can't start, the session keeps its proposed plan and `started: false` |
| GET | `/api/projects/:projectId/research/notes` | — | `NoteInfo[]` by ID. Normal design runs receive at most twelve current summaries, prioritizing selected layers and the active file. `list_research_notes` finds older or superseded entries. `read_research_note` returns a whole short note or successive `notePart` fragments using `nextOffset` and `revision`. |
| GET | `/api/projects/:projectId/research/notes/:noteId` | — | `{ note: NoteInfo, content }` (the Markdown) |
| DELETE | `/api/projects/:projectId/research/notes/:noteId` | — | 204 |
| GET | `/api/activity?projectId=&fileId=&limit=` | — | `ActivityItem[]`, newest first (default 200, max 2000): `{ kind: "run", id, projectId, projectName, fileId, fileName \| null, at, run: RunInfo, canRevert }` (latest record per run from `.vangogh/runs/*.jsonl`) and `{ kind: "comment", id, projectId, projectName, fileId, fileName, at, author, body, resolved, replies }` |
| GET | `/api/files/:fileId/runs/:runId` | — | `{ run: RunInfo, steps, context, canRevert }` — `context` is the first message the model got ("what the AI saw"). Unfinished runs (running, awaiting review) are answered from memory, finished ones from the run log |
| POST | `/api/files/:fileId/runs` … | | External-agent runs: see § External runs |
| GET | `/api/files/:fileId/history?node=<id>&deep=true&limit=50` | — | A layer's change history, newest first: `{ node, entries: [{ txId, at, label, actor, origin, changes: string[], layers: string[], run: { runId, prompt, status, sessionId } \| null }] }`. `changes` are property names or `created`/`deleted`/`moved`; `deep` includes layers inside it. Read from `<project>/.vangogh/history/<fileId>.jsonl` (one line per commit, never truncated by snapshots; the older half is dropped past 4 MB) |
| GET | `/api/files/:fileId/lint?scope=<id>,<id>` | — | Design lint (`vangogh-lint`) of the file, or of the given layers (screens, frames, any layer): `{ findings: Finding[], summary: { total, errors, warnings, infos, byCategory, byRule, nodesChecked, fixable, score } }`. A `Finding` is `{ rule, severity: "error" \| "warning" \| "info", category, nodeId, pageId, screenId?, message, data, fix?: { label, command, args, available, reason? } }`; `fix` is a registered command with valid args (run it with `exec`). Uses the project's rules, the document's auto layout (gaps and padding are checked) and the renderer's real fonts (`reading/measure`'s average advance, `data.advanceSource: "provider"`, for bundled, registered and installed families); hints (`data.skillRule`) of design-sense rules the project turned off (`design-sense.json`) are left out, here and in `run_lint`; 400 when its `lint.json` is invalid, 404 for an unknown layer |
| GET | `/api/files/:fileId/thumbnail?v=<version>` | — | PNG of the file at a glance (file cards): the first screen of its first page, or everything on that page without screens, fitted into 480×360 (small layers at most 2×). Rendered from the saved file on request and cached in `<project>/.vangogh/thumbs/<fileId>.png` until the file is saved again. With `v` (from `thumbnailUrl`) it is `Cache-Control: immutable`; 204 No Content while the first page is empty. `&node=<id>`: that screen (or layer) alone, same size limits, cached as `<fileId>-<session>_<counter>.png` (Screens overview, Recent screens; 404 for a layer that isn't in the saved file). `&node=<id>&live=true`: that layer as the open document shows it now (swap preview, Assets — a main made or edited since the last save); not cached on disk, immutable with `v` (the client's own stamp of that layer); the saved file when the document isn't open |
| GET | `/api/files/:fileId/variables/local` | — | Figma's `GET /v1/files/:key/variables/local`, field for field: `{ status: 200, error: false, meta: { variableCollections: { [id]: { id, name, key, modes: { modeId, name }[], defaultModeId, remote: false, hiddenFromPublishing, variableIds, isExtension: false } }, variables: { [id]: { id, name, key, variableCollectionId, resolvedType: "COLOR"\|"FLOAT"\|"STRING"\|"BOOLEAN", valuesByMode: { [modeId]: {r,g,b,a} \| number \| string \| boolean \| { type: "VARIABLE_ALIAS", id } }, remote: false, description, hiddenFromPublishing, scopes: ("ALL_SCOPES"\|"FRAME_FILL"\|…)[], codeSyntax: { WEB?, ANDROID?, iOS? }, deletedButReferenced: false } } } }`. Ids are vanGogh's node and mode ids (`"1:9"`; Figma writes `"VariableID:1:9"`); `key` = the id until libraries publish (5.9). Design system (P5, `design_system.rs`) |
| GET | `/api/files/:fileId/styles` | — | `{ status, error, meta: { styles: { key, file_key, node_id, style_type: "FILL"\|"TEXT"\|"EFFECT"\|"GRID", name, description, sort_position }[] } }` — Figma's published-styles list, for the file's local styles in sidebar order (no `thumbnail_url`, `user`, timestamps) |
| GET | `/api/files/:fileId/components` | — | `{ status, error, meta: { components: { key, file_key, node_id, name, description, containing_frame: { nodeId?, name?, pageId, pageName, containingComponentSet?: { nodeId, name } } }[] } }` — Figma's published-components list, for the file's main components in layer order (not those inside instances) |
| GET | `/api/files/:fileId/component_sets` | — | `{ status, error, meta: { component_sets: [same shape] } }` |
| GET | `/api/files/:fileId/tokens/export?format=dtcg\|figma\|css\|tailwind4\|tailwind3\|swift\|compose[&modes=<collectionId>:<modeId>,…]` | — | `TokenExport { format, filename, mediaType, text, warnings }`: the variables (and the styles with a token form: text → typography, shadow effects → shadow, one solid fill → color, in a `Styles` collection) as a token file (`vangogh_commands::token_export`). Numbers become `dimension` (px) / `fontWeight` and strings `fontFamily` when their scopes, the style fields bound to them, their aliases or their group say so. `modes` picks a mode per collection for SwiftUI / Compose (others: their default). `warnings` = what the file leaves out (grid styles, blurs, typography fields DTCG has no place for). 422 `nothing_to_export` (no variables or styles) or `invalid_tokens` (e.g. two collections with a variable of the same name: a token file names tokens by path), the problems listed |
| POST | `/api/files/:fileId/tokens/import` | `{ session, format: "dtcg"\|"figma"\|"css", text?, files?: { collection, mode, json }[] }` | `TokenImport { txId, collections, label, warnings, canUndo, canRedo }`: the `variable.import` command (new collections, fresh ids, aliases kept; typography / shadow tokens become text / effect styles) as one undo step of the editing `session` (`welcome.sessionId`; 409 `no_session` after it ended). DTCG takes one file in `text`, or a file per mode in `files` (a collection's first file is its default mode); CSS = custom properties / Tailwind v4 `@theme`. 400 `invalid_args` lists the file's problems |
| GET | `/api/files/:fileId/library/preview` | — | `PublishPreview { published: number\|null, description, changes: PublishChange[] { key, kind, name, change: "added"\|"changed"\|"removed", requires: key[], why: string[], hash }, unchanged, hidden: HiddenItem[] { key, kind, name, reason }, reason: string\|null }`: what publishing would change against the latest published version (Figma's publish dialog). Hidden items never publish: names starting with `.` or `_`, variables hidden from publishing or in a collection that is (or is named `.`/`_`…). `requires`: the other changes that must publish with this one — the changed, added or removed (hidden now) items it uses, and, when it brings a variable collection whose modes changed, that collection's other changed or removed variables (each has a value per mode, so none can stay as published). `why`: the reasons in plain words, one sentence each ("Uses Icon, so they publish together.", "Theme's modes changed, so its variables publish together."), shown under the change. `hash`: the change as reviewed — a hash of the item and everything it publishes with it as they are now (a removed item: its published hash); the publish names it. `reason` says why nothing can be published (no items of its own; everything hidden; "No changes since version N.") |
| POST | `/api/files/:fileId/library/publish` | `{ description?, items: { key, hash }[] }` | `PublishResult { version, publishedAt, items, published }`: the next version of the file's library (its own main components and sets, styles and published variables — not what it has from other libraries, nor hidden ones), saved as `<project>/.vangogh/libraries/<fileId>/<version>.json` (`Published { fileId, fileName, version, publishedAt, description, items: LibraryItem[], document }`; `LibraryItem { key, kind: component\|componentSet\|variable\|style, name, description?, hash }`, key = the item's id in the file). **Per-item publish (Figma-exact), only what was reviewed:** `items` = the changes the person chose, each with its preview `hash` — nothing else is published, never "everything current". Everything else stays as the latest version has it, with what it used there (an unchanged item too; an added change not chosen stays out, a changed or removed one stays as published). 409 `changed_since_preview` ("“Button” changed since you looked — review the changes again") when a listed change isn't a change any more, its hash differs, or it now `requires` a change not listed ("“bg” now goes with “fg”: Theme's modes changed, so its variables publish together. Review the changes again."); the client reads the preview again. `items` (result) = how many the version has, `published` = changes published. 400 `nothing_to_publish` (with the preview's reason), 400 for an empty choice. Publishes of one library are serialized and a version file is never overwritten (409 `conflict` if another process wrote it first) — also on file systems without hard links (FAT/exFAT), where it is created only if new. Libraries (P5 5.9/5.W5, `libraries.rs`) |
| GET | `/api/libraries` | — | `LibrarySummary[] { fileId, fileName, projectId, projectName, version, publishedAt, description, items }`: every library published in the workspace, latest version, by name |
| GET | `/api/libraries/:fileId/definitions?keys=<key>,…` | — | `Definitions { file, version, definitions: Node[] }`: those items of the latest version and what they use — the `from` of `library.import`, of `instance.create` (`component` = the item key) and of `node.paste`. 404 for an unknown key or a file without a library |
| GET | `/api/libraries/:fileId/thumbnail?node=&v=` | — | PNG of a layer (an item, or a variant of a set) of the library's latest version, for Assets tiles of enabled libraries, drawn on what the item sits on in the library file (the nearest opaque fill above it, else its page's background — the web's `backdropOf`); `v` = the version the client expects (immutable cache when it is the latest). A published version is read once and kept (versions never change). 204 when it draws nothing, 404 for an unknown layer or no library |
| GET | `/api/files/:fileId/library/updates` | — | `LibraryUpdates[] { file, fileName, version, items: ItemUpdate[] { key, name, kind, from, change: "changed"\|"removed" } }`: per library the file has items from, those its latest version changed (content hash) or removed. Libraries that are gone show nothing (the file keeps its copies) |
| POST | `/api/files/:fileId/library/update` | `{ session, updates: { file, items? }[] }` | `UpdateResult { txId, label, canUndo, canRedo }`: the `library.update` command per library — the file's copies of its items (all, or `items` by key) brought to its latest version, with what they newly use — all of it **one** undo step of `session` (Update all across libraries; a library already up to date adds nothing). 400 `no_op` when nothing changes, 409 `no_session` |
| GET | `/api/files/:fileId/library/swap?from=&to=` | — | `LibrarySwapPreview { to, version, items: LibrarySwapItem[] { key, kind, name, to? } }`: Swap library's preview — every item the file has from library `from` (sets, lone mains, variants, styles, variables) and its match by name in `to`'s latest version (`to` absent = "None found": it stays linked to `from`) |
| POST | `/api/files/:fileId/library/swap` | `{ session, from, to, stylesInInstances? }` | `SwapResult { txId, label, warnings, canUndo, canRedo }`: the `library.swap` command with `to`'s latest published definitions (enabling `to` if it isn't) — variants match by set name and property values (any order); instances placed or swapped by a nested override change main carrying their overrides, which re-link too; styles, bindings, aliases, mode choices, instance-swap values, defaults and preferred values all follow — **one** undo step of `session`; `warnings` lists `None found: <name>` for each item that stayed. 400 `no_op` when nothing matches, 409 `no_session` |
| POST | `/api/files/:fileId/definitions` | `{ ids }` | `Definitions` (version `"0"`): what the layers `ids` use of this file's design system, for pasting them into another file (`node.paste`'s `from`) |
| GET | `/api/files/:fileId/code?node=<id>&target=react&nodeIds=true` | — | Generated code for a layer (`vangogh-codegen`, Inspect ▸ Code): `{ target, files: [{ path, contents }] }`. `target`: `html`, `tailwind`, `react` (default; `Name.tsx` + `Name.module.css`), `swiftui`, `compose`, `ir` (the UI IR as JSON). `nodeIds` adds `data-node-id` attributes (web targets) to map code to layers. 400 `not_renderable` for pages, 404 for an unknown layer. The document's auto layout comes out as stacks/grids (flex, HStack/VStack, Row/Column), with its sizing and constraints |
| GET | `/api/projects/:projectId/lint-config` | — | `{ config, saved, rules }`: the project's lint rules (`<project>/.vangogh/config/lint.json`, defaults without one; 400 naming the problem when invalid), `saved` = the `lint.json` as saved (`{}` without one: what an editor changes and PUTs back, so unchanged defaults stay unpinned), and every rule `{ id, title, description, category, defaultSeverity, severity, enabled, options }` with its effective settings. The AI's `run_lint` tool uses the same rules |
| PUT | `/api/projects/:projectId/lint-config` | the rules (a `lint.json` object, e.g. `{ "rules": { "contrast/text": "off" }, "spacing": { "base": 4 } }`) | `{ config, saved, rules }` like GET. Saved as sent (send only what differs from the defaults; `{}` resets). Invalid rules (unknown rule ids, wrong types, out-of-range values) → 400 naming every problem, and the saved file is left alone |
| GET | `/api/commands` | — | Command registry: `[{ name, title, description, argsSchema, system }]`. `system` commands (e.g. `screen.addCaptured`) are run by vanGogh itself: the app never offers them to a person or the AI |
| GET | `/api/files/:fileId/versions?limit=30&after=` | — | `VersionPage` `{ versions: VersionInfo[], next: string \| null }`: the versions that changed this file, newest first (`limit` 1–200; pass `next` as `after` for the next page). § Versions |
| GET | `/api/projects/:projectId/versions?limit=&after=&file=` | — | `VersionPage` of the whole project (only those that changed `file`, a file id, when given) |
| GET | `/api/files/:fileId/versions/:versionId` | — | `VersionInfo` |
| GET | `/api/files/:fileId/versions/:versionId/content` | — | The file as it was in that version: a `.vangogh` document (canonical JSON, `application/json`) for a read-only preview. 404 when the file isn't in it |
| GET | `/api/files/:fileId/versions/:versionId/images/:hash` | — | Verified bytes in that snapshot. If the image was unavailable at capture, the server can use a recovered project blob matching the exact hash referenced by that historical design. HTTP 404 if absent, 409 `damaged_revision` for a corrupt payload. |
| GET | `/api/files/:fileId/versions/:versionId/compare?against=` | — | `VersionCompare` `{ against: string \| null, files: FileChange[], layers: { added, removed, changed } }`: what the version changed against its parent (default), another version, or `against=live` (what restoring it would change; `files` empty) |
| POST | `/api/files/:fileId/versions` | `{ name?, description? }` or none | `SavedVersion` `{ version: VersionInfo, created }` ("Save version"; 201 when recorded, 200 + `created: false` when the file is unchanged since its own latest version — the newest version that changed *this* file, not the project's newest — which is returned and, with `name`, named) |
| POST | `/api/files/:fileId/versions/:versionId/restore` | `{ session }` (the sync socket's `welcome.sessionId`) | `Restored` `{ txId, layers, version, canUndo, canRedo }`: one undoable change on that session's history (`txId`; the socket gets the `applied`), then a `restore` version. `txId`/`version` null when the file already was like it. 409 `no_session` / `conflict` |
| GET | `/api/files/:fileId/versions/:versionId/screens/:screenId` | — | `ScreenRestorePlan` `{ screen, name, exists, layers, components: ChangedComponent[] }`: what "Restore this screen" would do (§ Versions ▸ Restore this screen). 400 when it isn't a screen in that version |
| POST | `/api/files/:fileId/versions/:versionId/screens/:screenId/restore` | `{ session, components?: NodeId[] }` | `Restored`: the screen back as it was, one undoable change on that session's history, then a `restore` version ("Restored “Login” from “…”"). `components`: ids from the plan to restore too (400 for others) |
| GET | `/api/files/:fileId/named-versions` | — | `NamedVersion[]` whose version holds this file, newest first |
| GET | `/api/projects/:projectId/named-versions` | — | `NamedVersion[]` of the project, newest first |
| POST | `/api/projects/:projectId/named-versions` | `{ version, name, description? }` | `NamedVersion` (201): names a version |
| PATCH | `/api/projects/:projectId/named-versions/:nameId` | `{ name, description? }` | `NamedVersion` (same id) |
| DELETE | `/api/projects/:projectId/named-versions/:nameId` | — | 204. The version stays |
| DELETE | `/api/projects/:projectId/versions/:versionId` | — | `Purged` `{ removed, rewritten: [old, new][], namesRemoved }`: purges the version for good (§ Versions ▸ Purge) |
| WS | `/api/files/:fileId/sync` | — | Sync protocol below. `?resume=<sessionId>`: a reconnecting client's session (see Rules) |

## Lens: open a codebase (S4.10 Slice A)

"Open a codebase…" turns any web project, built folder, HTML folder or running URL into a vanGogh file with every screen
(routes × Desktop 1440 / Tablet 768 / Phone 390, tablet and phone as device variants of the route's desktop screen),
editable like any file. Plan: `docs/research/lens-open-anything.md` (§1 the opening ladder, §1.6 the status lines).
**Local mode only** (a team server never runs project code: 404 `local_only` there, like the other local-only routes).

**Never writes into the codebase.** The project lives in vanGogh's workspace (a normal project folder named after the
codebase), and its link to the codebase — source path or URL, the consent given, the last plan — is vanGogh metadata in
`<workspace>/.vangogh-workspace/lens/<projectId>.json`. Wrapper configs, temp builds and captures go under vanGogh's cache.

```ts
type LensSource = { path: string } | { url: string }        // an absolute folder or .html file path, or http(s) URL

type LensRung = "url" | "static" | "built" | "dev" | "build" | "ask"
// url: capture the address · static: serve an HTML folder · built: serve existing build output (dist/, build/, out/,
// _site/ …) · dev: the project's own dev script · build: its build script, then serve the output · ask: nothing ran,
// ask for an address

interface LensPlan {
  source: LensSource
  name: string                 // the project/file name it will get ("ankit-site")
  summary: string              // the probe line: "Astro app · npm · built 2 days ago"
  rungs: LensRung[]            // the order it will try
  commands: string[]           // exactly what it will run, in order, in the codebase's folder (empty: runs nothing)
  fallbackAt?: number          // commands from this index on run only if the earlier ones don't get the app running
                               // (the build after a dev server that didn't start); absent: all run, in order
  needsConsent: boolean        // commands is non-empty and this project hasn't consented to exactly this plan
  consentKey: string           // what a consent to this plan covers, as one identity (SHA-256 of the commands, what
                               // their scripts say and alsoRuns): sent back with `consent: true`
  alsoRuns: string[]           // the scripts its commands run by themselves, "name: what it says": an install's
                               // lifecycle hooks (preinstall/install/postinstall/prepare…, every workspace package's
                               // as "packages/ui postinstall: …"), `run x`'s prex/postx (not Yarn 2+); empty when
                               // commands is
  note?: string                // why it won't run something it otherwise would: "Its packages aren't installed, and
                               // Yarn can't install them without writing a `yarn.lock` into the codebase"
  existing?: { projectId: string, fileId: string }   // this source was opened before, and that file (the newest
                               // still there: not trashed or deleted) exists
}

type LensStatus = "probing" | "starting" | "capturing" | "done" | "failed" | "needsUrl" | "cancelled"

interface LensRun {
  id: string
  projectId: string
  fileId: string
  source: LensSource
  status: LensStatus
  line: string                 // the one calm status line (lens-open-anything §1.6): plain, specific, honest
  details: string[]            // the exact commands run and the last log lines (≤ 40), shown behind "Details"
  rung: LensRung | null        // the rung in use
  screens: { done: number, total: number | null }   // screens applied so far / expected (null until routes are known)
  routes: { path: string, state: "pending" | "captured" | "failed" | "notReached", error?: string }[]
  startedAt: string
  finishedAt: string | null
}
```

| Method | Path | Body | Response |
|--------|------|------|----------|
| POST | `/api/lens/probe` | `LensSource` | `LensPlan`. Reads file names and a few small files only (at most 20 000 entries for at most 300 ms, breadth first; dependency, VCS and hidden folders not entered); runs and writes nothing. 400 for a relative path or a non-http(s) URL, 404 if the path is missing. The app probes a folder once it is chosen (Enter on its path, Open, or the folder the dialog opens with), never while browsing or typing |
| POST | `/api/lens/open` | `LensSource & { consent?: boolean, consentKey?: string, again?: boolean }` | 202 `{ run: LensRun, projectId, fileId }`: creates the project and an empty file ("Screens" page) and starts the run, which streams screens into the file. 409 `consent_required` when the plan runs commands and `consent` is absent, **or `consent: true` comes with a `consentKey` other than the plan's now** (the folder changed since the person was asked: a pull, an edited script, packages gone; or no key): the error object carries the plan to ask about, `{ error: { code, message, plan: LensPlan } }` (`message` = the consent line, "Opening it runs its code: \`npm ci\`, then \`npm run dev -- --port <port>\`. Run it?"). A yes only ever runs the plan it was given to. Consent is remembered per project for exactly that plan (a changed command, `package.json` script or lifecycle script asks again). `consent: false` = the person declined running code: only rungs that run nothing (a built folder even when older than the code, labelled with its age), then `ask`. Opened before and `again` not set → 200 `{ run: null, projectId, fileId }` (the earlier file); `again: true` captures into a new file in the same project |
| GET | `/api/lens/runs/:runId` | — | `LensRun` |
| GET | `/api/lens/runs?fileId=` | — | `LensRun[]`: the file's runs, newest first (the editor's status line after a reload) |
| POST | `/api/lens/runs/:runId/url` | `{ url }` | `LensRun`. Answers `needsUrl`: capture from this address instead (the ask rung) |
| POST | `/api/lens/runs/:runId/cancel` | — | `LensRun`. Stops the run and the processes it started; screens already applied stay |

How screens arrive: each captured route × width is converted (verified auto layout, images into the project's blob
store, the web fonts it uses registered and kept) and applied **as one
transaction of a registered command** by `Actor::System` with label `Lens: <route> · <Device>` — a normal
`applied` message on the file's socket. The first screen is `/` at Desktop. Progress goes to the file's sockets as
`{ type: "lens.progress", run: LensRun }` (every status-line change; at most every 250 ms while capturing) and is
readable over REST. Processes a run starts (install, dev server, static server, Chrome) run in their own process group
and are stopped when the run ends, is cancelled or the server stops.

Each screen is added with the registered command `screen.addCaptured` (`{ page, nodes, x, y, route, variantOf? }`:
the captured frame tree, new ids, placed on the page, optionally a device variant; label `Lens: <route> · <Device>`).
`node.paste` doesn't fit: it caps a paste at 10 000 layers (captured pages reach 12 806), names the change "Paste", and
has no way to name the variant's desktop screen. Screens are laid out in rows per route (in the order routes arrive) and
columns per device (Desktop, Tablet, Phone left to right, 160 px apart); a screen never overlaps another. Commands and
paths in a plan: `<port>` and `<build dir>` stand for the run's free port and its build folder under vanGogh's cache (a
build only runs where the framework can write its output there: Vite, Astro, Qwik, Eleventy; never into the codebase).
No lockfile is ever written into the codebase: with its lockfile the install is the frozen one (`npm ci`, `pnpm install
--frozen-lockfile`, `yarn install --frozen-lockfile` / `--immutable`, `bun install --frozen-lockfile`); without one,
one that writes none (`npm install --no-package-lock`, `pnpm install --lockfile=false`, `yarn install --no-lockfile`,
`bun install --no-save`). Yarn 2+ can't install without writing `yarn.lock`, so there Lens doesn't install (nor run
scripts that would only stop on missing packages): the plan's `note` says so, and it opens what runs nothing or asks. A
failed install isn't run again by a later rung in the same run.

The `screen.addCaptured` command is a **system** command: `Registry::exec` (every path: sockets, REST, AI tools, MCP,
the CLI) refuses it for anyone but vanGogh itself with `not_allowed` (403 over REST, a `reject` on the socket).

A run's environment is the person's own minus exactly vanGogh's variables (`VANGOGH_*`, `ANTHROPIC_*`, `CLAUDE_*`,
`CLAUDECODE`, the per-crate ones `cargo run` sets: `CARGO`, `CARGO_PKG_*`, `CARGO_MANIFEST_*`, `CARGO_BIN_*`, …) and
`CI`; names and values that aren't UTF-8 pass through. Waiting for a dev server to answer honours Cancel and the dev
timeout even while the server holds the request. Each new capture (a later rung, an address) starts its routes afresh.
Chrome runs with its sandbox; where the system has no usable one it runs without it and the run's details say "Chrome's
sandbox isn't available on this system; captured without it". A page that redirects on the client after load is
captured as the page it lands on.

Web fonts a capture uses are registered for vanGogh's text engine under their CSS family **only when no installed family
of that name exists** (the person's fonts, Google Fonts downloads and the bundled one are never shadowed), and are kept
in `~/.vangogh/fonts/lens/<sha256>/` (next to the Google Fonts folder, never in it: `/api/fonts/google` doesn't count them
installed) with `face.json` `{ family, origin, file }`. The first codebase to register a family name owns it: another
codebase's different file under that name isn't registered, and its run's details say the name clashed.

`POST /api/projects/open` on a folder that has no `vangogh.project.json` and no `.vangogh` files (at its top or up to three
folders down; at most 5 000 entries read) but looks like a codebase (`package.json`, an `index.html`, or a known
generator config at its top) writes nothing and returns 409 `looks_like_codebase` with the folder on the error object,
`{ error: { code, message, path } }`; the app offers "Open as codebase" (→ `/api/lens/probe`, primary) and "Use it as a
vanGogh folder", which sends `{ path, asFolder: true }`: it then opens as any folder does (and writes `vangogh.project.json`).

## Live apps: Interact mode (S4 "Interact mode")

Interact (U) shows a Lens file's app running on a captured screen, hub-style: clicks, typing and scrolling go to the
real app. The server runs the app again from the codebase the file was opened from, behind a small proxy on its own
loopback port. **Local mode only** (like Lens). Code: `crates/vangogh-server/src/live.rs`.

- `POST /api/live/open {fileId, consent?, consentKey?}` → `LiveApp` (200). Starts the file's app, or answers the one
  already running (one per file). 404 `This file wasn't opened from a codebase`. When it would run the codebase's
  commands and the person hasn't agreed to them (Lens was told no), `status: "needsConsent"` with `commands`,
  `consentKey` and the question in `line`; send `consent: true` with that `consentKey` to run them (a stale key → 400).
  The yes is remembered with the project's Lens metadata.
- `GET /api/live/:id` → `LiveApp` · `POST /api/live/:id/ping` (someone is still looking; an app nobody pings for 10 min
  stops) · `POST /api/live/:id/stop`.
- `LiveApp`: `{ id, fileId, status: "starting" | "ready" | "failed" | "needsConsent" | "stopped", line, origin,
  details[], commands[], consentKey? }`. `origin` (`http://localhost:<port>`) is known from the start: requests sent
  before the app is up wait up to 5 s, then get a 503 with the status line. `details`: the commands run and the last
  log lines (≤ 40).
- How it runs: Lens's plan for the codebase, in order — a URL as it is; HTML files or a built folder served as files
  (`/about/` → `about.html`, folders → `index.html`, nothing outside the folder); the dev server (installing packages
  only when `node_modules` is missing; once more with `.env.example`'s values if it stops for missing variables); a
  production build served as files.
- The proxy: forwards everything to the app at the app's own `Host` (`Origin`/`Referer` rewritten to the app's address,
  absolute `Location`s back to the proxy's), asks for uncompressed bodies, drops `Content-Security-Policy(-Report-Only)`
  and `X-Frame-Options`, serves pages `no-store`, passes upgrades (HMR WebSockets) straight through, and puts
  `<script src="/__vangogh/live.js"></script>` first in every HTML page's `<head>`.
- The in-frame script (`live_bridge.js`) acts only in an iframe named `vangogh-live:<frameId>`. vanGogh greets it with
  `postMessage({ vangogh: "live", type: "hello" })`; from then on it posts only to that window's origin, messages
  `{ vangogh: "live", fid, type, … }`: `ready`/`nav {path, title}`, `loaded`, `wheel {x, y, dy, mode}` (⌘/Ctrl + wheel,
  pinch), `space {down}` (Space held outside a text field: the hand), `esc` (one the app didn't use), `focus`
  (a press in the frame), `error {message, source?, line?}`. Each frame has its own `localStorage`/`sessionStorage`
  (keys namespaced by frame), so screens of one app don't share stored state.
- **Comments on a live app** (the Comment tool keeps the live frame; the bridge is told `{type: "pick", on}`): a click
  in the app picks the element instead of pressing it (`picked {x, y, target}`), and vanGogh opens a normal comment
  draft. `CommentAnchor.live` (`CommentLiveTarget`): `{ path, title, selector, label, text, html, at, viewport }` —
  the app's page (path + query + hash), a selector that finds the element again (test ids and unique ids first),
  how to name it (`button “Save”`), its text (≤ 500) and shortened HTML (≤ 4000), the pin's place in it (fractions,
  clamped 0–1) and the frame's viewport. A live pin is on a screen (`nodeId` + `offset` where it was clicked, so it
  shows on the snapshot too); without them → 400. vanGogh sends the frame `{type: "track", items: [{id, selector, path,
  at}]}` for this screen's live comments and gets `pins {items: [{id, x, y}]}` (`x: null` when the element isn't on
  this page or isn't shown) on every layout change: pins sit on their elements and hide in states without them. The
  AI sees where (`… in the live app at /?panel=open (1440 px wide), on button “…” — selector …, element …`), quoted as
  data, in thread prompts and in the open-comments context.
- **Run AI on all comments (code runs).** `GET /api/files/:fileId/codebase` → `{ source, editable }` (null: not opened
  from a codebase; `editable`: a folder on this machine, not an address) — the web shows the button only then.
  `POST /api/files/:fileId/comments/fix {threadIds?}` → `{ runId, sessionId, threads }`: one run of a new vanGogh
  session over the open comments (or those threads; none open → 400). The **code agent** (`vangogh_ai::code`) works in
  the codebase's folder only — `list_files`, `search_code`, `read_file`, `edit_file` (exact text, unique unless
  `all`), `create_file`, `reply {comment, text}`, `finish` (refused until every comment has its reply) — never outside
  it (absolute, `..`, links out), never in dependency/build/VCS folders, never secrets (`.env*` but `.example`/
  `.sample`, keys, `.npmrc`), never writing lockfiles, never running commands. Edits are saved in place (atomic
  renames: a dev server never reads half a file); dev servers hot-reload; apps served as files follow their folder
  (`/__vangogh/changes`, server-sent `{paths}`: style sheets swap in place, anything else reloads the page). Each reply is
  posted to its thread as the model writes it (`Changed: \`file\`` appended, `runId` linking the run); threads it
  didn't answer get why. Each thread is linked to the run's session (its "Working…"). Budgets: 60 turns, 200 calls,
  20 minutes. `@ai` (or Ask AI) on a comment with `anchor.live` in a codebase file runs the code agent on that
  thread, continuing its session (a reply that sends it back is read as such).
  `GET /api/files/:fileId/code-runs/:runId` → `{ runId, changes: [{thread, path, created}], undone: [thread] }` (null:
  the run changed no code; 404 for an unknown file or run). `POST /api/files/:fileId/comments/:threadId/undo {runId}` → `{ restored, conflicts }`:
  puts back that thread's files exactly (newest change first; a created file is removed), leaving any file changed
  since (`conflicts`), and notes it in the thread; once only. The changes are kept in
  `<project meta>/code-runs/<runId>.json` (files before/after each change). All local-only.
- Screens remember their route: `ScreenMeta.route` (set by `screen.addCaptured`, kept by `screen.setDevice` and
  `screen.duplicateAsDevice`); screens captured before it read the route from their name (`"pricing · Desktop"` →
  `/pricing`, `"Home"` → `/`).

## Sync protocol v0 (WebSocket, JSON text frames)

```ts
// client → server
{ type: "exec", clientSeq: number, command: string, args: unknown,
  mergeKey?: string, undoGroup?: string, selection?: NodeId[] }          // run a registered command
{ type: "discardGroup", clientSeq: number, group: string }              // revert + forget an open undo group
{ type: "undo", clientSeq: number, selection?: NodeId[] } | { type: "redo", clientSeq: number }
{ type: "select", clientSeq: number, before: NodeId[], selection: NodeId[] }  // a selection change, as an undo step
{ type: "ping" }

// server → client
{ type: "welcome", sessionId: number, version: number, document: Document,
  canUndo: boolean, canRedo: boolean,
  runs: RunInfo[],     // the file's AI runs since the server started (+ suggestions restored from disk), oldest first
  drafts: { runId: string, ops: Op[], base: BaseValues }[] }   // suggestions awaiting review, and what running runs staged so far (`base` empty)
{ type: "applied", version: number, session: number, tx: Transaction }   // EVERY committed change, to EVERY client (including the author)
{ type: "ack", clientSeq: number, txId: string, select: string[] | null,
  canUndo: boolean, canRedo: boolean, merged?: true,
  restoreSelection?: string[] }                                         // to the requester only, after its "applied"
{ type: "reject", clientSeq: number, error: { code: string, message: string } }
{ type: "versions.changed", fileId: string }  // the file's version history changed: re-read it over REST
{ type: "lens.progress", run: LensRun }       // a Lens run on this file moved on (§ Lens: open a codebase)
{ type: "library.published", file: string, version: number }  // library `file` published `version`: sent to the library file itself and to every open file that enabled it or keeps copies of its items; re-read the libraries and this file's updates (nothing polls; after a reconnect, re-read the updates once)
{ type: "closed", reason: "trashed" }   // the file was moved to the trash (also right after `welcome` if that
                                        // happened while connecting); the socket closes next
{ type: "pong" }
```

Rules:
- The server is authoritative and serializes all changes per file. Versions increase by 1 per
  `applied`. A client applies `applied` messages in order. A gap means it must reconnect. (A change
  the server can't make durable — `reject` with `storage_error`, or `file_closed` — is taken back
  whole, version included: it leaves no gap.)
- In v0 the client renders from `applied` (no optimistic apply). Optimistic local apply arrives
  with the WASM engine.
- `undo`/`redo` act on the requesting session's own history. Nothing to undo → `reject` with
  code `nothing_to_undo` / `nothing_to_redo`.
- **Reconnects keep undo (H1 W10):** an editing session outlives its last socket by 10 minutes. A
  client that reconnects with `?resume=<its sessionId>` within that time gets the same session
  back — `welcome.sessionId` is that number, `canUndo`/`canRedo` its history's, and new ids
  continue its counter; otherwise (unknown or expired) it gets a new session. On a team server a
  session belongs to the person who made it (signed-in user, or the browser of a share link):
  anyone else asking for it gets a new session of their own — session ids are small and
  sequential, so knowing one proves nothing. The engine's `SyncClient` resumes on every
  reconnect. Apply-mode runs of a session that has no socket still
  land on its history.
- **Undo coalescing:** an `exec` with a `mergeKey` equal to the previous step's, sent within 1 s
  of it (and with no undo/redo or unkeyed step in between), is folded into that step: one undo
  reverts the whole burst. Its ack has `merged: true`. The web app keys arrow-key nudges
  (`nudge:<ids>`) and color-picker arrow keys (`paints:<list>:<ids>`).
- **Undo groups:** an `exec` with an `undoGroup` equal to the open group's (the latest step of
  the session was made in that group, with no undo/redo or other step since) is folded into that
  step **whatever the time between them** (`merged: true`); `undoGroup` wins over `mergeKey`. The
  web app groups creating a text layer on the Text tool's click with the typing that follows
  (`text:<random>`), so one undo removes the new layer. `discardGroup` reverts the open group's
  step and forgets it, leaving nothing to undo or redo (a new text layer still empty when its
  editing ends); its reply is like `undo`'s (`applied` + `ack`), or `reject` with
  `nothing_to_discard` when the group isn't the latest step any more.
- **Selection with undo (Figma):** an `exec`'s optional `selection` (the client's selection before
  the change) is kept with the undo step it creates (a step merged into an earlier one keeps that
  one's). The ack of an `undo` has `restoreSelection` = that selection; an `undo` may send its own
  `selection` (the selection now), which the ack of the matching `redo` gives back. Steps recorded
  without one (other clients, AI accepts) have no `restoreSelection`. The web app sends them for
  selections of up to 2000 layers.
- **Selection changes are undo steps (Figma, UF2.24):** `select` records a change the person made
  (click, marquee, ⌘A — not a selection a command's `select` or an undo's `restoreSelection` set)
  as a step of the session's history: its ack is `{ type: "ack", clientSeq, txId: null, select:
  null, canUndo, canRedo }`. Undoing it changes no layer — the ack comes without an `applied`,
  with `txId: null` and `restoreSelection: before`; redoing it gives `selection` back. An `exec`
  right after a selection step takes it in: one undo reverts the edit and restores the selection
  from before the selection change (no second ⌘Z). A new step clears redo, as any step does.
- Every commit is appended to `<project>/.vangogh/oplog/<fileId>.log` **before** it is broadcast.
  Snapshots are written after 2 s of inactivity and when the last client disconnects.
- A file nobody has used for 10 minutes (no client connected, nothing unsaved, no run working) is
  unloaded from memory; the next request loads it again, with its drafts awaiting review.
- Session numbers (the `session` of `welcome`, and so the first half of every id a client creates)
  are never reused for a file, across reloads and restarts: `<project>/.vangogh/ids/<fileId>.json`
  keeps the counter. A deleted layer's id is never given to a new layer, so comments and history
  that name it stay with it.

## External runs (agents outside vanGogh)

An agent outside vanGogh — Claude Code through `vangogh-mcp`, for one — can do a run's work itself. The
run is a normal run: it joins a vanGogh session, people watch it live (`ai.run`, `ai.event`,
`ai.draft`), it lands as a suggestion (or, in Apply mode, a commit) attributed to the agent, and
it is logged and undoable like the in-app AI's. Tool calls execute exactly like the model's (the
same tools and schemas: every command of `GET /api/commands`, named with `.` → `_` (`node.setFill`
→ `node_setFill`), plus `get_outline`, `get_node`, `get_snapshot`, `find_layers`, `run_lint`, `generate_code`,
`find_commands` (`{ query }`: matching commands with their arguments) and `run_command` (`{ command, args }`: runs that
command exactly as if called by name, and is recorded as it); same draft, write scope, read policy, skill). A command
call's `result` ends with its check: `Now:` and the changed layers' outline (created subtrees to depth 2, capped), then
`Lint:` with the problems the change fixed or introduced. Errors are `{ error: { code, message } }` with 400
`invalid_args` / `invalid_request`, 403 `policy`, 404 `not_found`, 409 `invalid_state` /
`session_busy` / `too_many_runs` / `ai_paused`, 500 `internal`.

| Method | Path | Body | Response |
|--------|------|------|----------|
| POST | `/api/files/:fileId/runs` | `{ prompt, scope?: NodeId[], mode?: "suggest" \| "apply", sessionId?, skill?, agent: { name, version? } }` | 201 `{ runId, sessionId, context, run: RunInfo }`. Same checks as `ai.run` (pause, policy, skill, session). `run.model` = `"external:<agent.name>"`. `context` = what the in-app model would read first (outline, style, comments, scope, task), plus the skill's instructions |
| POST | `/api/files/:fileId/runs/:runId/calls` | `{ calls: [{ name, input }] }` (1–50; not `finish`) | `{ results: [{ name, ok, result, summary, changed: NodeId[], image?: string }], run }`, in order (`image`: `get_snapshot`'s PNG, base64). A call the budget stopped is `ok: false`, `result: "not run: …"`, and the run ends (keeping what it staged). 409 `invalid_state` once the run ended |
| POST | `/api/files/:fileId/runs/:runId/finish` | `{ summary }` | `{ run }`: `awaitingReview` (gate set if destructive), `applied` (Apply mode, not gated) or `completed` (nothing staged) |
| POST | `/api/files/:fileId/runs/:runId/accept` | `{ only?: Pick[] }` | `{ run }`. The agent may accept only what Apply mode would have committed: a finished Apply-mode run, not held by the gate and not stopped early (`stoppedEarly`), in a project whose policy allows Apply (else 403 `policy`; a person reviews it in vanGogh). Committed without an undo step (Activity ▸ Undo run reverts it) |
| POST | `/api/files/:fileId/runs/:runId/reject` | `{ only?: Pick[] }` | `{ run }` |
| POST | `/api/files/:fileId/runs/:runId/cancel` | — | `{ run }` (running or awaiting review) |
| POST | `/api/files/:fileId/sessions/:session/decision` | `{ runId, kind: "accept" \| "reject", only?: Pick[] }` | 204. A **person's** decision on behalf of editing session `session` — what a page sends with `navigator.sendBeacon` when it goes away while a decision waits in its commit window (its socket is closing). The same as `ai.accept` / `ai.reject` on the socket: an accept is one undo step of that session (which outlives its socket for a while; a reload resumes it). Hosted: only the session's own person, and only on their own run (else 403) |

The review endpoints act on external runs only (404 for the in-app AI's). People review external
runs over the sync socket like any run, and can cancel them; Pause AI cancels them too.

Limits: 8 agent runs working on one file at once (409 `too_many_runs`; finish or cancel one), 60 tool
calls per run (calls, not requests, count; 1–50 per request), 30 minutes per run, and a run whose
agent sends nothing for 5 minutes ends by itself, keeping what it staged (`error: "Stopped early:
its agent sent nothing for 5 minutes."`, `stoppedEarly: "its agent sent nothing for 5 minutes"`). A run
that stopped early is held for a person's review even in Apply mode — this holds for the in-app AI too —
and its agent can't accept it.

## AI over the sync socket (v0)

The AI is a collaborator on the document. A run stages its changes in a **draft** (never the
live document) that every client can see. Anyone can accept or reject it.

```ts
// client → server
{ type: "ai.run", clientSeq: number, prompt: string, scope?: NodeId[], model?: string, sessionId?: string, skill?: string,
  mode?: "suggest" | "apply", images?: string[] }
  // images: up to 4 blob hashes (upload with POST /api/files/:fileId/blobs: PNG, JPEG, GIF or WebP, ≤ 5 MB to attach)
  // the model sees with its task, before the text (P2.2.2). Errors: not_found (no such blob), invalid_args.
  // mode apply: when the run ends its draft is committed at once (one undoable step on the requester's
  // history, actor = agent) unless the destructive-change gate holds it for review, or the run stopped
  // early (a budget: `stoppedEarly`, and `error: "Stopped early: …"`). Refused with code
  // "policy" when the project's AI policy forbids Apply, or when maxScope is "selection" and no layers
  // were given; "ai_paused" while Pause AI is on. mode omitted: the skill's default mode (its SKILL.md
  // `mode`; Suggest when the policy forbids Apply), else suggest.
  // skill: follow a skill ("tidy" or "/tidy"): its instructions join the system prompt, its tools
  // list limits the model, and the write scope is derived from `scope` (the selection) by the skill's
  // max scope (selection → the layers; screen → their screens; page → their pages; file → all).
  // An empty prompt is fine with a skill. Errors: not_found (no such skill), invalid_args (needs a selection / invalid skill).
  // sessionId: vanGogh session to continue (its Claude conversation continues too); omitted = a new
  // session named after the prompt. A session takes one run at a time (else reject "session_busy").
{ type: "ai.accept", clientSeq: number, runId: string, only?: Pick[] }
{ type: "ai.reject", clientSeq: number, runId: string, only?: Pick[] }
  // only: accept/reject just these changes; the rest is re-staged on the current document and stays
  // reviewable (ops that no longer fit are dropped). Picking a layer the draft created also picks the
  // draft-created layers above and inside it. When the last change goes, the run ends "applied" if any
  // part was accepted, else "rejected".
type Pick = { id: NodeId; paths?: string[] };   // paths: "fills", "size" (also covers "size.w"), …; none = the whole layer
{ type: "ai.cancel", clientSeq: number, runId: string }
{ type: "ai.revert", clientSeq: number, runId: string }
  // "Undo run": undo everything applied from the run as one step on the requester's history
  // (the inverse ops are in the run log, so it works after restarts); → applied + ack; the run
  // becomes "reverted". Errors: not_found, invalid_state (not applied / already undone), conflict.

// server → client
{ type: "ai.started", clientSeq: number, runId: string, sessionId: string }   // to the requester
{ type: "ai.run", run: RunInfo }                                         // to all, when a run starts or changes status
  // A session read (GET …/sessions/:id) made after an ai.run sees that state: the server records
  // it for the session first. (Re-read after the announcement: a read already in flight may
  // predate it.) Same for versions.changed and comments.changed: the change is stored first.
{ type: "ai.event", runId: string, event:                                // to all, live progress
    { kind: "text", text: string } | { kind: "thinking" }
  | { kind: "tool", name: string, ok: boolean, summary: string, changed: NodeId[] } }
{ type: "ai.draft", runId: string, from?: number, ops: Op[], base?: BaseValues }
  // to all. Without `from`: every op staged so far (apply to a copy of the doc to preview) — sent
  // after a partial accept/reject re-stages the rest, and `ops: []` when the draft goes away.
  // With `from` (H1 S12): a delta — keep your first `from` ops and append `ops`. A running run
  // sends one per tool call that staged something, and the last one (`ops: []`) brings `base`;
  // `from` is never past what a client has (its welcome includes running drafts so far);
  // base (once the run is ready for review): node → path → the value its first `set` replaced, so
  // clients can flag conflicts (the live value changed since the suggestion was made)
// accept → the usual { type: "applied", … } (actor = agent) + ack to the requester
// reject / cancel → { type: "ack", clientSeq, txId: null, select: null }  (no canUndo/canRedo: history is unchanged)
// cancel of a running run also stops its claude-adapter work (every request of a run carries
//   x-claude-adapter-tag: vangogh-run:<runId>; the server then POSTs /v1/adapter/cancel { tag })
// failures → { type: "reject", clientSeq, error }   (codes: ai_unavailable, session_busy, not_found, invalid_state, …)

type RunInfo = {
  runId: string; prompt: string; scope: NodeId[]; requestedBy: number;   // session id
  skill: string | null;                                                  // the skill followed, if any
  mode: "suggest" | "apply";
  gate: string | null;   // destructive-change gate: why it needs an explicit accept ("Deletes 12 layers",
                         // "Deletes the screen “Login”"); gated runs are never auto-applied
  status: "running" | "awaitingReview" | "completed" | "applied" | "rejected" | "failed" | "cancelled" | "reverted";
  // completed = finished without staging changes (e.g. it answered a question)
  summary: string | null; error: string | null;
  stoppedEarly?: string;  // why it ended before finishing (a budget: calls, ops, wall time, idle), e.g.
                          // "reached the limit of 60 tool calls"; such runs wait for a person even in Apply mode
  sessionId: string | null;                                              // vanGogh session
  session: string | null;                                                // claude-adapter session id after this run
  model: string;
  verification?: Verification;  // verify before show (S4.6b): set when a run ends with changes, and
                                // again after part of them is accepted or rejected; omitted otherwise
  usage: { inputTokens: number; outputTokens: number;
           windows?: { [window: string]: number };     // utilization 0–1 per subscription window
                                                       // (fiveHour, sevenDay, …) as of the run; omitted if unknown
           snapshots?: number;                         // get_snapshot images it took (P2.1.4: at most 8 and
                                                       // 4 megapixels per run); omitted when none
           context?: ContextUse };                     // context use after its last reply; omitted when the
                                                       // provider reported no usage, or the run failed
  stepCount: number;
  createdAt: string; finishedAt: string | null;
};
// The design lint (`vangogh_lint::lint_changed`) on every layer the suggestion creates or modifies
// (derived geometry and the parents of deleted or moved layers included), before vs after it,
// findings matched by rule and layer. Hints are `info` findings with `data.skillRule`; those of
// design-sense rules the project turned off are left out. The review card shows it as one line.
type Verification = { lint: LintDelta;
                      system?: SystemCheck };  // D32 (P5 5.13): omitted when the file has no design
                                               // system (variables, styles, components) or no screen changed
type LintDelta = { new: Finding[];      // what it introduces, in paint order (at most 50 listed)
                   issues: number;      // new findings that aren't hints (all of them)
                   hints: number;       // new hints (all of them)
                   fixed: number;       // findings on the changed layers it resolves
                   layers: number };    // layers it created or modified
// How the suggestion uses the design system, on the screens (top-level frames) it changed,
// measured by `vangogh_lint::ds_metrics` before and after: honest numbers, nothing auto-fixed.
type SystemCheck = { screens: NodeId[];
                     contrast: number;            // new contrast/* findings (they are in lint.new, with fixes)
                     unbound: UnboundColor[];     // colours it leaves unbound that weren't (at most 50 listed)
                     unboundCount: number;        // all of them
                     detached: DetachedCopy[];    // new frames that copy a component instead of being instances
                     componentShare: Shares;      // visible leaf layers that come from components, 0–1
                     boundColors: Shares };       // solid colours bound to variables or styles, 0–1
type UnboundColor = { nodeId: NodeId; property: string;   // "fills.0.color", "strokes.1.color", …
                      color: string;                       // "#RRGGBB(AA)"
                      fix?: LintFix };  // variable.bind to the one variable with exactly that colour (offered
                                        // there); omitted when no variable has it or several do
type DetachedCopy = { nodeId: NodeId; component: NodeId };  // the main it copies (place an instance instead)
type Shares = { before: number; after: number };
```

Comments: every comment change is announced to the file's clients as
`{ type: "comments.changed", threadId }` (re-read over REST). An `@ai` thread run is scoped to the
pinned layer (or the page), runs in the thread's session (`sessionId`, created and named
"Comment: …" by the first one), and receives the thread quoted as data; when it ends the AI
posts a reply with its summary (or error) and `runId`, so the suggestion can be reviewed from the
thread.

`welcome` also carries `runs: RunInfo[]` and `drafts: { runId, ops, base }[]` for runs still awaiting
review (and running runs, as staged so far), so a reconnecting client sees pending suggestions. Every finished or resolved run is
appended to `<project>/.vangogh/runs/<fileId>.jsonl` as `{ run, steps, context, reverse }` (`context` =
what the AI saw; `reverse` = ops undoing what was applied). A comment-thread run's `prompt` is the
comment that asked; the model gets the thread quoted as data.

## Versions

Restore points of each file (Figma's version history), in a git repository private to the project
(`<project>/.vangogh/versions.git`, `crates/vangogh-versions`; never the user's own repository). The
server records them; **the AI never does** (no tool, no command). The op log stays the source of
truth for crash recovery and undo. Behind a `VersionStore` trait (`vangogh-server/src/versions.rs`):
git today, a hosted store later (D45) with the same endpoints.

**When a version is recorded** (each skipped when nothing changed since the latest version):
- **A person accepts an AI run** (all or part of a suggestion): `runAccepted { runId, sessionId,
  acceptedBy }`, author "vanGogh AI · run <id>", the person as co-author (`Co-authored-by`), summary =
  the run's summary. An external agent accepting an Apply-mode run, and an **Apply-mode run** that
  commits itself: `runApplied { runId, sessionId }`.
- **A person stops editing** for 3 minutes (the timer restarts with every change by a person; AI
  changes don't count): `checkpoint { reason: "idle" }`, summary "Checkpoint".
- **The file's last editor leaves** (closed, switched away, connection lost), the file is trashed,
  or the server stops: `checkpoint { reason: "close" }` — only when people changed it since its
  latest version.
- **Before an accept or a restore**, people's edits not in a version yet get a `checkpoint`
  (`idle`) of their own first, so the run's version holds the run's changes only and the state
  before can always be restored.
- **Save version** (`POST …/versions`): `manual`, summary = the name or "Saved version"; a name
  also makes it a named version.
- **Restore**: `restore { from }` (summary "Restored “<name or summary>”").

Every recorded version (and every rename, name or purge) sends `versions.changed` to the file's
clients (to every open file of the project for names and purges).

**Types** (generated: `VersionInfo`, `VersionPage`, `VersionKind`, `Person`, `NamedVersion`,
`FileChange`, `ChangeKind`, `CheckpointReason`, `VersionId`, `LayerChanges`, `SavedVersion`,
`VersionCompare`, `Restored`, `Purged`):

```ts
type VersionInfo = {
  id: string;                 // 40 hex (a git commit)
  parent: string | null;
  time: number;               // seconds since the Unix epoch
  kind: { type: "runAccepted", runId, sessionId, acceptedBy: Person } | { type: "runApplied", runId, sessionId }
      | { type: "checkpoint", reason: "idle" | "close" } | { type: "manual" } | { type: "restore", from: string };
  summary: string;            // first line = the title
  author: Person;             // { name, email }; email "" for the local person
  coAuthors: Person[];
  changes: { path: string, change: "added" | "modified" | "removed" }[];  // path = "<fileId>.vangogh"
  tags: NamedVersion[];       // its names
};
type NamedVersion = { id: string, name: string, description: string, version: string, author: Person, time: number };
```

A file's path in the history is `<fileId>.vangogh`, so its history follows it through renames. A
`restore`'s `from` may name a version that was purged or rewritten since (purge keeps messages).

**Restore** is never a checkout: the server reads the version, puts back images the project's blob
store no longer has, computes the ops that turn the live document into it (`vangogh_doc::diff_ops`:
property sets, then creates and moves top-down, then deletes) and applies them as **one
transaction on the requesting session's undo history** — ⌘Z undoes the whole restore; other
clients see one `applied`. Then it records the `restore` version. Restoring a version the file
already equals changes nothing.

**Restore this screen** (5.14, D33) puts one screen back, from the Versions preview: its own
layers as they were (added since → removed, removed or changed → back; a layer moved into it since
goes back where the version had it). **Today's component definitions stay by default**: its
instances keep the overrides they had, on today's mains. The plan lists each component the screen
uses whose definition changed or was deleted since (`ChangedComponent { id, name, removed,
otherScreens, otherInstances }`; a variant's unit is its set); opting one in restores it for every
screen that uses it. Variables, collections and styles the screen used that are gone today come
back with it (today's are never replaced). One transaction (`vangogh_doc::diff_ops`), `layers`
measured after the instance pass.

**Compare** counts layers (`LayerChanges`), never text lines: "12 layers changed" = `added +
removed + changed` of this file going from `against` to the version.

**Purge** (`DELETE /api/projects/:projectId/versions/:versionId`) rewrites the history so the
version is gone: later versions are re-parented onto its parent (their content, messages and
authors stay; **their ids change** — `rewritten`), names on it are deleted (`namesRemoved`), and
every object only it used is deleted from disk (loose and packed objects, reflogs). A client must
treat ids from before a purge as stale (re-read the list). What purge does **not** cover — the UI
says so in its hold-to-confirm text (Decision Kit: destructive, hold to confirm, never batched),
for example:

> **Purge this version?** It is removed from this project's history for good and can't be
> restored. Content that other versions also have stays in them, and copies outside the history
> are not touched: the live file and its undo history, AI drafts and run logs, the trash, backups
> and synced copies of the project folder. Hold to purge.


## Hosted (team server, 6.2)

`vangogh-server --mode hosted` (D36) serves the same API as local mode — every file, project and
sync route above works the same way — plus the routes below, and checks every request
(`crates/vangogh-server/src/access.rs`). Local mode has none of this: one implicit owner and the
request policy above.

**Configuration.** `--database-url`, `--object-store` (a folder; S3-compatible stores: deploy),
`--data-dir`, `--public-url` (`VANGOGH_PUBLIC_URL`: what people open; sign-in links and OAuth
callbacks point there; `https` makes the cookie `Secure`), `--allowed-origins`
(`VANGOGH_ALLOWED_ORIGINS`, comma-separated: other pages that may use the cookie, e.g. the web dev
server). OAuth apps: `VANGOGH_GITHUB_CLIENT_ID`/`_SECRET`, `VANGOGH_GOOGLE_CLIENT_ID`/`_SECRET`
(callback `<public-url>/api/auth/{github|google}/callback`). `VANGOGH_SECRET_KEYS=k1:<base64>,…`
seals org API keys (`vangogh-server keygen [id]` prints a key; `vangogh-server rotate-keys` re-seals
with the first one). claude-adapter is refused (D39). Binding beyond loopback is allowed (every
request is authenticated).

**Who.** A browser signs in with the `vangogh_session` cookie (`HttpOnly; SameSite=Lax`, `Secure`
over https); the CLI and MCP send `Authorization: Bearer <token>`. A token rotated during a
request comes back as `Set-Cookie` (cookie) or `X-vanGogh-Session` (bearer). Share links opened in a
browser stay in its session (signed in) or under a `vangogh_guest` cookie (not signed in).

**Origin (CSRF, CSWSH).** A change (any method but GET/HEAD/OPTIONS) or a WebSocket upgrade that
carries an `Origin` must come from `--public-url` or an allowed origin: `403 forbidden`
otherwise. Clients that aren't pages send no `Origin`.

**Roles.** `viewer < commenter < editor < owner`, granted on an org, team, project or file and
inherited downwards; the highest grant on the path counts (`vangogh_auth::can`). The UI labels
`commenter` "can view" (Figma's "can view" includes commenting); `viewer` is "can view (no
comments)". Anonymous visitors (share links only) are capped at viewer; commenting and editing
need an account.

| Need | Routes |
|---|---|
| anyone | `GET /health`, `GET /fonts…`, `/auth/…` (below), `POST /links/open` |
| signed in | `GET /me`, `GET\|POST /orgs`, `GET /orgs/:id/teams`, `GET /teams/:id/projects` (each lists what the person can see), `GET /commands`, `GET /ai/status`, `POST /skills/validate`, `POST /auth/sign-out[-others]`, `DELETE /links/:id` (its maker or an owner) |
| view | `GET` of a project, file, document, export, blob, history, lint, code, thumbnail, versions, comments, runs, members, sessions, skills, configs; the sync socket |
| comment | `POST /files/:id/comments`, replies, `PATCH`/`DELETE` threads and replies |
| edit | file create/import/rename/duplicate/delete (on the project), `PATCH /projects/:id`, blobs, versions save/restore/named versions, run review, skills/lint/design-sense configs, AI sessions, teams in an org (`POST /orgs/:id/teams`), projects in a team |
| run AI (editor) | `POST /files/:id/runs…`, `/research…`, `/comments/:tid/ai` |
| share (editor) | `GET\|POST /projects/:id/links`, `/files/:id/links`; inviting (members, up to one's own role) |
| owner | `DELETE /projects/:id`, `PUT …/ai-policy`, version purge, `PATCH /orgs/:id`, `PATCH /teams/:id`, changing or removing others' roles |
| local only | `/workspace`, `/profile`, `/projects` (list/create), `/projects/open`, `/fs/dirs`, `/reveal`, `/files`, `/files/recent`, `/files/status`, `/sessions/active`, `/screens/recent`, `/trash…`, `/activity`, `/ai/pause`, `/fonts/rescan`, `/fonts/google/install` → `404 local_only` |

Refusals: `401 unauthenticated` (not signed in), `404 not_found` "not found" (signed in but can't
see it — nothing leaks), `403 forbidden` (can see it, may not do this). A route without a rule is
refused (`403`): new routes must be added to `access::rule`.

**Signing in.**
- `POST /auth/magic-link {email, returnTo?}` → `204`, whether or not the address has an account
  (5 mails per address per 15 min: `429 rate_limited`). The link (dev mailer: the server log,
  target `vangogh_server::mail`) is `<public-url>/api/auth/magic?token=…&returnTo=…`.
- `GET /auth/magic?token=&returnTo=` → an HTML page whose "Sign in to vanGogh" button posts the token
  (mail scanners prefetch GETs; the token is single use, 15 min).
- `POST /auth/magic` — a form post (`token`, `returnTo`) → `303` to `returnTo` with the cookie; a
  JSON post `{token}` → `SignedIn {user, token}` (bearer). A new address gets an account. A used,
  expired or unknown link → `410 link_invalid`.
- `GET /auth/{github|google}?returnTo=` → `303` to the provider (code + PKCE);
  `GET /auth/{provider}/callback` → `303` to `returnTo` with the cookie, or to `/?signIn=failed`
  / `/?signIn=cancelled`. Accounts are found by the provider's id, else by the verified email
  (and linked). `returnTo` is always an app path (`/…`, never `//…`).
- `POST /auth/sign-out` (`204`, clears the cookie, closes this session's sockets),
  `POST /auth/sign-out-others`.

**Orgs, teams, projects.**
- `GET /me` → `Me {user: UserInfo, orgs: OrgInfo[], providers}`.
- `GET /orgs` → `OrgInfo[] {id, name, role|null}`; `POST /orgs {name}` (the maker is its owner);
  `GET|PATCH /orgs/:id`.
- `GET /orgs/:id/teams` → `TeamInfo[] {id, orgId, name, role|null}` (teams the person can see, or
  has something shared in); `POST /orgs/:id/teams {name}`; `GET|PATCH /teams/:id`.
- `GET /teams/:id/projects` → `Project[]` (with `teamId`, `path: ""`); `POST /teams/:id/projects
  {name, description?}`. Project and file routes are the local ones (`GET /projects/:id` →
  `ProjectDetail`, `POST /projects/:id/files`, `PATCH|DELETE /files/:id`, …); deleting moves to
  a hosted trash (`trashedAt`); stars and "last opened" are per person later (ignored now).

**People.** `GET /{orgs|teams|projects|files}/:id/members` → `Member[] {user, role, on, inherited}`
(direct and inherited from above; the highest role per person). `POST …/members {email, role}`
gives a role (up to one's own; owners any; a new address gets an account);
`PATCH …/members/:userId {role}` (owners); `DELETE …/members/:userId` (owners, or oneself).

**Share links.** `GET|POST /{projects|files}/:id/links` — `POST {role, expiresAt?, password?}` →
`CreatedLink {link: ShareLinkInfo, url}` (`url` = `<public-url>/?link=<token>`, the only place the
token appears; never `owner`, never above one's own role; argon2id passwords).
`DELETE /links/:id` revokes (its maker or an owner); browsers that opened it lose it at once.
`POST /links/open {token, password?}` → `OpenedLink {on, role}` and the grant for this browser;
`401 password_required` / `wrong_password` (10 wrong guesses per 15 min lock the link: `429`),
`410 link_invalid` (unknown, revoked, expired).

**The sync socket.** Joining needs view. Viewers and commenters join read-only: `exec`, `undo`,
`redo`, `select`, `discardGroup`, `ai.run` and `ai.accept|reject|revert|cancel` are rejected with
`forbidden` (both protocols). The role is the person's role as it is when the server handles each
message, event and presence — a role change applies to open sockets at once, including one made
while the socket was connecting. Losing access (signing out, a role or link taken away) is final
for that socket: a request that arrives as it goes still gets its `reject` (`forbidden`), no
change committed afterwards reaches it, v0 sends `closed {reason: "accessRemoved"}`, and the
socket closes (a new connection gets whatever access the person has then).

AI runs (D38: a run's draft is private to its starter): `ai.accept`, `ai.reject` and `ai.revert`
act only on runs the person started (any of their sessions); `ai.cancel` also on any run for the
file's owners (stopping a collaborator, as removing them would). Another person's run →
`reject` `forbidden` ("this AI run isn't yours"). A run follows its starter's access, also after
their socket closed: when they can no longer edit the file, a running run stops — status
`cancelled`, `error` "Stopped: the person who started it can no longer edit this file." — and an
Apply-mode result is not applied; a run awaiting review stays, and only its starter, an editor
again, can accept it.

### Multiplayer: the sync protocol (6.3)

A team server also speaks `vangogh-sync`'s protocol on `/api/files/:id/sync`, chosen by the
WebSocket subprotocol **`vangogh.sync.1`** (`Sec-WebSocket-Protocol`; without it the socket is v0
as above; a local server refuses it with `400`). Messages are `crates/vangogh-sync`'s
`ClientMsg`/`ServerMsg` (its README § Protocol):

- `hello {resume?, knownVersion?}` first → `welcome {session, version, lastClientSeq,
  nextCounter, start: catchUp {messages} | snapshot {document}}`. Resuming within the server's
  catch-up window keeps the session's undo history — across a server restart too. Only the
  session's owner resumes it (as v0 above; the owner is in the durable `joined` record), anyone
  else gets a new session.
- `exec {clientSeq, ids: {start, len}, intent}`, where an intent is
  `{command, args, mergeKey?, undoGroup?, selection?}`, `{undo: {selection?}}`, `{redo: {}}` or
  `{discardGroup: "<group>"}` (`crates/vangogh-server/src/sync.rs`). The server executes it again
  with the same id counters and replies `ack {clientSeq, version, tx}` (the canonical ops) to the
  author, `broadcast {version, session, tx}` to everyone else, or `reject {clientSeq, error}`
  (delete wins: `deleted`, `parent_deleted`; `forbidden` for viewers and commenters;
  `storage_error` when the batch couldn't be made durable). Intents are executed in batches —
  everything that arrived while the previous batch was being written — and every reply follows
  its batch's durable Postgres commit (D41).
- `presence {presence: {name, color, page?, cursor?, selection, viewport?, tool?}}` is fanned out
  to the file's other sync clients as `presence {session, presence}` (never stored), at most one
  per ~33 ms per connection (the latest one always goes out), under the account's name. Follow
  mode reads the followed session's `viewport`. `left {session}` when a session's last
  connection closes.
- v0 clients and sync clients edit the same file: v0 commits, accepted AI changes and system
  changes reach sync clients as `broadcast`s; sync commits reach v0 clients as `applied`.
- Changes are attributed to the person (`actor: {type: user, id: <userId>}`), in the op log, the
  layer history and versions.
- **AI sessions are private (D38):** on a team server, `ai.draft` and `ai.event` go only to the
  sockets of the person who started the run (and `welcome.drafts` only lists theirs); `ai.run`
  (status) goes to everyone, and the run's accepted changes reach everyone as commits.
