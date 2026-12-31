# Efficient design threads and local workspaces

Research and proposal · 12 December 2026. No migration or format change is implied.

## Decision

Keep one authoritative design per file. A thread remembers a goal and references relevant objects. Each run may produce a proposal against a specific revision. Allocate a design view only when something needs to read, edit or display it. A conversation with 100 follow-ups should never require 100 copies of the project.

[STORM](https://github.com/quirq-ai/xo-space/blob/main/DEVELOPING.md) keeps thread checkouts under `.xo/worktrees/`. [Git worktrees](https://git-scm.com/docs/git-worktree) share a repository, but each populated working directory can still consume space for checked-out files and independently generated builds. That isolation is useful when arbitrary programs expect a writable filesystem. vanGogh edits structured layers through commands, so it can isolate the proposed operations instead. If a task actually modifies an external codebase, keep its file permissions, backups and recovery separate. A design draft cannot undo unrelated shell commands.

[Figma's branch review](https://help.figma.com/hc/en-us/articles/5691189138839-Merge-branch-into-main-file) is a useful precedent for checking divergence before merge. Keep the conflict review, without exposing a branch manager for routine edits. [Penpot's portable format](https://help.penpot.app/user-guide/export-import/penpot-file-format/) is useful for thinking about export. The format best suited to transferring a design need not be the live storage layout.

## What the current engine actually costs

I used a temporary native Rust harness linked to the existing debug libraries. It loaded a read-only copy of the saved t1 design via `vangogh_io::load`, then held several independent `Draft::new(&doc)` instances alive. For each nonempty draft, I submitted one transaction renaming the first N frame nodes to the same short name via `Op::set`. I counted requested allocation bytes still live using a wrapper around Rust's system allocator, subtracted the pre-draft baseline and divided by the number of simultaneous drafts. The transaction return value had been dropped. These are retained heap deltas, not peak process memory, browser memory, disk costs, provider costs or latency estimates.

| Case | Copies measured | Additional bytes per copy |
| --- | ---: | ---: |
| Saved JSON, 8,663 nodes | 1 | 14,389,345 on disk |
| Loaded document | 1 | 18,361,895 in memory |
| Empty draft | 100 | 6,288 |
| Rename one frame | 20 | 26,988 |
| Rename 100 frames | 10 | 1,530,630 |
| Rename 1,000 frames | 5 | 6,177,399 |

These results apply to this saved design and operation order. Scattered edits, new images, instance propagation, text measurement and deep layout changes may touch very different amounts of data. Empty drafts are cheap. Five active thousand-frame drafts added about 29.5 MiB combined. Keeping one per historical thread would still be costly.

The reasons are visible in [CowMap](../../crates/vangogh-schema/src/cow_map.rs), [Doc](../../crates/vangogh-doc/src/doc.rs#L65) and [Draft](../../crates/vangogh-doc/src/draft.rs#L90). Clones share node and child-index chunks with up to 1,024 entries. Mutations copy affected shared chunks. Drafts also hold input operations, derived operations and original property values. [Saved drafts](../../crates/vangogh-server/src/drafts.rs) already store inputs and batch lengths so layout can be recomputed. [Versions](../../crates/vangogh-versions/src/chunk.rs) already reuse content-defined chunks. Keep these mechanisms.

## Where to spend the next engineering effort

### 1. Bound history reads before parsing

One local session contained 1,150 message records across 54 runs, 15,878,678 bytes in total. The project's run log reached 10,275,575 bytes. In that run log, inverse operations accounted for about 4.7 MB, context 2.5 MB and steps 2.5 MB, using compact JSON field sizes. These are observations from a changing project. No prompt text or screenshots are reproduced here.

[Sessions](../../crates/vangogh-server/src/sessions.rs#L263) and the [JSONL reader](../../crates/vangogh-server/src/jsonl.rs) read and decode the full conversation before [replay trimming](../../crates/vangogh-ai/src/history.rs). The existing replay filter removes old tool snapshots and trims whole earlier runs to a nominal 400,000-character budget, retaining the newest run even if larger. Disk size does not equal model input. [Activity](../../crates/vangogh-server/src/activity.rs#L70) and [run lookup](../../crates/vangogh-server/src/runs.rs#L244) can also read entire logs.

- Write a small summary and byte offsets per completed run. Page Activity and the thread list from summaries. Load detailed steps, transcript and inverse operations only when requested. Tail-read complete recent runs until the replay budget is met. Preserve tool call/result pairs and the newest-run exception.
- Keep the append-only source authoritative. Rebuild a missing index from logs. Validate offsets against file identity, length and record boundaries. Ignore an incomplete tail on recovery. Start with a small local index. Consider SQLite only if measured multi-project search or concurrent reads warrant it.
- Put large repeated screenshots and tool payloads in project-local content-addressed storage. Keep originals for user attachments. Teach garbage collection to follow draft, history, undo, library, export and Trash references before sharing existing blobs. Never expire a pending proposal to meet a cache limit.
- Provider-neutral handoff should contain approved decisions, current selection, affected layers and recent outcomes. Show what will be shared before switching services. Do not transfer private provider metadata or silently switch providers.

### 2. Separate a thread, a run and a live preview

| Object | Durable information | Lifetime |
| --- | --- | --- |
| Thread | Goal, project, file and layer IDs, preferred runtime, last activity, optional parent run | Until deliberately removed |
| Run | Thread ID, pinned service and model, scope, design-system versions, input revision, progress and outcome | Project history |
| Proposal | Ordered input batches, dependencies, conflict fingerprints, references to assets and recovery state | Until resolved, including restart |
| Preview | Materialized draft, derived geometry and visible rendering resources | Running or actively reviewed work |
| Checkpoint | Exact reconstructible document state, shared by content hash | While referenced by versions or pending comparisons |

The [file-open path](../../crates/vangogh-server/src/docs.rs#L390) currently restores saved drafts eagerly. Index pending proposals first. Build the selected preview on demand, retain at most a small measured cache, and release inactive views after a verified durable save. Start with one displayed preview per open file. For three directions, show thumbnails and build the full preview only for the selected alternative. If a proposal is still running, keep the working state it actually needs.

A follow-up reads today's design and the earlier decisions. A thread attached to a deleted layer should offer re-targeting. A fork references a parent run plus its own subsequent records. Pin a shared checkpoint only when exact historical reconstruction is needed. A revision number alone cannot recover data after log trimming. Preserve a fork's dependencies even if the original thread is archived.

### 3. Preserve work when manual and AI edits overlap

Persist original values or fingerprints **at staging time**, including structural dependencies. Current in-memory base values can be rebuilt against a changed file when restoring input batches. A restarted draft must still detect divergence from the original base. Check node existence, parent/order, property paths, library versions and dependent tokens. Recompute derived layout separately from direct edits.

Example. Codex proposes blue and increased padding. You change the fill to green. Keep green by default, allow the padding, and show a conflict only on the fill. If the layer was deleted, do not recreate it silently. Revalidate under the file lock before committing. Preserve batch order and one undo step. A durable decision ID lets a reconnect determine whether acceptance committed before the response was lost.

Queue overlapping work. Let non-overlapping planning proceed under a bounded global resource budget. Serialize commits per document. Keep the existing single-user model. There is no need for a distributed merge protocol.

## Workspace proposal

The [current server](../../crates/vangogh-server/src/main.rs#L115) uses `~/vanGogh` normally, and `./.dev-workspace` for `pnpm dev:server`. Both support an explicit workspace path. The [workspace implementation](../../crates/vangogh-server/src/workspace.rs#L272) already links external projects in place.

Recommended layout for a new installation, using the existing immediate-subfolder convention:

```text
~/vangogh-workspace/
  .vangogh-workspace/        workspace profile, linked project paths
  Checkout/
    vangogh.project.json    project identity, file IDs and paths
    Checkout.vangogh
    Components.vangogh
    assets/                 local originals, downloads and references
    .vangogh/               project knowledge, blobs, sessions, drafts and versions
  Marketing/
    ...
~/.vangogh/                 existing per-user skills and machine preferences
```

Keep the existing development sandbox independent. For a normal launch resolve explicit CLI path, then VANGOGH_WORKSPACE, saved workspace preference, existing legacy home workspace, then the new default. Never silently split a returning user's work across empty roots. If a configured volume is missing, offer reconnect or choose a different root. Do not create a replacement at the missing path.

Settings → Workspace should show the full path, Reveal, Switch workspace, Link project folder, storage breakdown and cleanable cache size. Distinguish switching from moving. Initially allow a controlled restart after outstanding edits and runs finish or are saved. Hold one writer lock per workspace and writable linked project. Validate canonical paths and collisions. Never move or delete a linked folder when unlinking it. Keep rebuildable thumbnails, search indexes and render caches outside the backed-up project, following [platform cache conventions](https://specifications.freedesktop.org/basedir/latest/) on Linux.

To try a different root today on a future launch, use `VANGOGH_WORKSPACE="$HOME/vangogh-workspace" pnpm dev:server`. This opens a different root and moves no existing projects. Back up the complete project folder including its hidden data. The current [portable export](../../crates/vangogh-io/src/lib.rs#L82) includes available referenced images, not all private project history.

## File extension

Zed's [VNG specification](https://zed.brimdata.io/docs/formats/vng) defines a columnar data format and its [lake layout](https://zed.brimdata.io/docs/lake/format) explicitly uses `<id>.vng`. A real collision exists. That does not establish exclusive ownership of the suffix.

**Decided.** Keep `.vangogh` as the sole native design extension. No `.vng` alias or migration. The [document tag](../../crates/vangogh-schema/src/document.rs#L11) remains `vangogh/0`. See [08 — Design projects and the agent harness](../design/08-project-harness.md) for the project layout and runtime requirements.

## Verification before adoption

- Compare 1, 10 and 100 inactive threads on the same design. Measure retained memory and cold-open latency. Creating a thread should write metadata only and leave the design, assets and version store unchanged.
- Measure scattered edits and deep component updates on 1k, 10k and 100k nodes. Track peak and retained server memory, browser and WASM heaps, bytes written, preview latency, pan/zoom time and acceptance latency separately.
- Compare a short conversation and a 100 MB history with the same recent turns. Instrument bytes read by Activity, opening one run and sending a follow-up. Verify bounded reads after indexing, including index rebuild and corrupt-tail recovery.
- Test a restart during staging, manual edits after staging, a lost acceptance reply, partial rejection, undo after restart, low disk space, linked folders and disconnected external storage. Retain the [large Accept All regression](2026-12-12-accept-all-fails-and-flickers.md).
