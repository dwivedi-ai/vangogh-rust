# vangogh-versions

Version history of a vanGogh project (TODO S4.4, from `docs/research/version-control-git.md`): a
git repository **private to the project** at `<project>/.vangogh/versions.git`, written with
[`gix`](https://docs.rs/gix) (pure Rust, no `git` binary). It is never the user's own repository
(a project folder inside the user's repo is untouched: this repo is bare, has no work tree and
lives under `.vangogh/`), and the AI agent never touches it: only the server calls this crate.

The op log (`.vangogh/oplog/`) stays the source of truth for crash recovery and per-change undo.
Versions are coarser restore points you browse, compare, name and return to.

## API

```rust
let v = Versions::open(&project.join(".vangogh"))?;          // creates versions.git on first use

// One commit per accepted/applied run, idle checkpoint, file close or manual save.
let meta = CommitMeta {
    kind: VersionKind::RunAccepted { run_id, session_id, accepted_by: person.clone() },
    summary: run_summary,                     // first line is the list title
    author: Person::vangogh_ai(&run_id),         // "vanGogh AI · run <id>" <ai@vangogh.local>
    co_authors: vec![person],                 // written as Co-authored-by trailers too
    time: None,                               // now
};
match v.commit(&[Change::design("Home.vangogh", vangogh_io::to_bytes(&doc))], &meta,
               |hash| std::fs::read(blobs_dir.join(hash)).ok())? {
    CommitOutcome::Created { version, missing_images } => { /* version.id … */ }
    CommitOutcome::Unchanged => { /* same content as the latest version: nothing recorded */ }
}

v.list(&ListQuery { file: Some("Home.vangogh".into()), limit: 30, after: None })?; // Page { versions, next }
v.get(&id)?;  v.head()?;  v.files(&id)?;
v.read(&id, "Home.vangogh")?;                    // canonical JSON bytes (vangogh_io::parse_document reads them)
v.images(&id, "Home.vangogh")?;  v.read_image(&id, "Home.vangogh", &hash)?;
v.diff(Some(&a), &b)?;                        // [FileChange { path, change: Added|Modified|Removed }]

let named = v.create_tag(&id, "Before client review", "notes", &person)?;   // NamedVersion { id, … }
v.rename_tag(&named.id, "Client review v1", None, &person)?;  v.delete_tag(&named.id)?;  v.tags()?;

v.purge(&id)?;   // PurgeReport { removed, rewritten: [(old, new)], tags_removed, gc }
v.gc()?;         // delete unreachable objects (interrupted commits, deleted names)
```

- `VersionKind`: `RunAccepted {runId, sessionId, acceptedBy}`, `RunApplied {runId, sessionId}`,
  `Checkpoint {reason: idle|close}`, `Manual`, `Restore {from}`. All public types are serde
  camelCase (`{"type":"checkpoint","reason":"idle"}`), ready to return from REST endpoints.
- `Change::design(path, json)` (canonicalized, images found and stored), `Change::raw(path,
  bytes)` (verbatim), `Change::remove(path)`. A rename is remove + design. Paths are
  project-relative, `/`-separated.
- `canonical_json(bytes)` / `canonical_value(&Value)` are public: the same document always gives
  the same bytes — keys sorted, one top-level member per line, **one node per line**, compact
  inside a line. `parse(canonical(x)) == parse(x)`, `canonical(canonical(x)) == canonical(x)`
  (property-tested).
- `image_hashes_in(bytes)`: the 64-lowercase-hex runs of a file, the same rule as the server's
  image collector (`vangogh-server/src/blobs.rs`).
- `Versions` is `Send + Sync`; one per project, shared (`Arc`). All calls block on disk I/O:
  call them from `spawn_blocking`.

## Storage layout

```
refs/heads/main                      linear history, one commit per version
refs/tags/v-<16 hex>                 named versions: annotated tags (message = name, blank line, description)
commit
  message   "<summary>\n\nvanGogh-Kind: …\nvanGogh-Run: …\nvanGogh-Meta: {json}\nCo-authored-by: …"
  author    who made the change     committer  vanGogh <versions@vangogh.local>
  tree      files/<path with / → %2F, % → %25>/
                content/<group 000000…>/<chunk 000000…>   the canonical bytes, in order
                images/<sha256>                             every image the file references
```

- **Why chunks.** gix writes loose objects and cannot compute pack deltas, so one blob per
  version of a 10 MB file would cost megabytes per version. The canonical text is cut at line
  ends into content-defined chunks (FNV-1a of a line, ≥ 4 KB, ≤ 64 KB, `src/chunk.rs`), and
  chunks into content-defined groups (subtrees). An edit rewrites ~1 chunk + 1 group + the small
  group list; everything else is the same git object as before. Concatenating `content/` in name
  order gives the file back byte for byte; plain `git` can read it (`git cat-file`).
- **Images** live with the file that references them, so purging a version takes its images
  with it unless another kept version still has them. Git dedupes identical images, and an image
  already in the history is never loaded or hashed again.
- **Empty change skip**: the new root tree is compared with the latest version's tree; equal
  means `Unchanged`, no commit.

## Concurrency and crash safety

- **One writer**: every write takes an OS advisory lock (`flock`) on `.vangogh/versions.lock`;
  reads take it shared (so a purge never deletes objects under a reader). The OS drops the lock
  when the process exits or crashes. Separate processes and separate handles serialize; a test
  runs 4 threads × 8 commits through separate handles and loses nothing.
- **Refs move last, by compare-and-swap** (`MustExistAndMatch(previous)`), after every new object
  is written and **fsynced** (gix persists loose objects by rename without fsync; we sync the
  files, their directories, then the ref). A crash at any point leaves either the old history or
  the new one, plus at most unreachable objects that `gc`/`purge` delete later.
- Stale git `*.lock` files and half-written temp objects (from a crash) are removed under the
  writer lock before each write (holding the OS lock proves they are stale). A crashed first
  `open` (repo built in `versions.git.init-<pid>` and renamed into place) is cleaned on the next
  open.
- The repo is opened with `gix::open::Options::isolated()`: the user's git config, hooks and
  environment never apply. No hooks directory is created.

## Purge guarantees (honest version)

`purge(id)` rewrites history so the version is gone: later versions are re-parented onto its
parent (their trees, messages and authors unchanged, **their ids change** — `PurgeReport.rewritten`),
names on it are deleted, names on later versions are moved, then vanGogh's own gc deletes every
object no ref reaches: loose objects; packs (reachable packed objects are first written out
loose, then every pack, `.idx`, `.rev`, bitmap, multi-pack-index and commit-graph is deleted);
`packed-refs` (unpacked to loose refs); reflogs (`logs/`) and `*_HEAD` files. The test suite
scans every file of the repository, raw and zlib-inflated, for the purged content (summary, tag
name, layer text, image bytes) and finds nothing; `git fsck --full --strict` passes after.

What it does **not** cover — the UI must say so in its hold-to-confirm text:
- Content a kept version also has is kept (purge removes a version, not a string from every
  version). The next version's diff now shows the combined change.
- Other copies: the live file and its op log, drafts, run logs, `.vangogh/blobs/`, trash, the
  user's backups, Time Machine/btrfs snapshots, sync clients, copies of the project folder.
- The disk itself: deleted files are unlinked, not overwritten; on SSDs/copy-on-write file
  systems the old blocks can survive until reused. Purge is "unrecoverable from vanGogh and from
  git", not forensic erasure.
- Anything that stored a rewritten id (Activity links, run → version) must be remapped with
  `PurgeReport.rewritten`.

## Measured (`cargo run --release -p vangogh-versions --example measure`)

20 000-layer design file: 19.1 MB as `vangogh-io` writes it (pretty JSON), **10.1 MB canonical**;
200 versions, each editing 3 layers (every 20th also adds 50).

Measured 2026-10-15 on the dev machine (8 cores, NVMe, btrfs, load ≈ 7 from other builds):

| | |
|---|---|
| Repository after 200 versions | **3.5 MB** logical (17 KB per version), 14.9 MB allocated (loose objects round up to 4 KB blocks) |
| Later commits | **p50 0.40 s, p95 0.86 s, max 1.5 s** — ~0.2 s is parsing + canonicalizing 19 MB of JSON, ~25 ms chunking/hashing, the rest fsync |
| First commit (≈ 1 300 new objects, each fsynced, 8 threads) | **1.2 s** (0.3 s without fsync; 3–30 s seen at load 20) |
| List 50 versions / read latest (10 MB) | 9 ms / 71 ms |
| Purge 25 versions back (rewrite 25 + gc) | 0.7 s; repo size unchanged (only the purged version's own objects go) |

Retention is not needed at these sizes (200 versions of a 10 MB file < the file itself). If it is
later: squash old idle checkpoints = purge them (same mechanism). Known cost: the first commit of
a big file fsyncs ~1 300 small files; writing a (delta-less) pack instead would cut that to one
file and remove the 4 KB rounding — a later optimization.

## Integration (lane A)

The server side (items 1–5 and 7's remap note) is wired in `vangogh-server/src/versions.rs` (S4.4b; contract:
docs/api/local-server-api.md § Versions): a file's path in the history is `<fileId>.vangogh` (its history follows renames);
the public types export TypeScript (ts-rs; `Page` as `VersionPage`). Still to build: the web Versions panel (6). The
original plan:

1. **Server state**: one `Arc<Versions>` per project, opened lazily from the project's `.vangogh/`
   (`Versions::open`). All calls in `spawn_blocking`. Add `.vangogh/versions.git` and
   `.vangogh/versions.lock` to anything that copies/exports a project only if versions should travel
   (a "copy without history" export should skip them).
2. **Commit hooks** (server-side only; never an AI tool):
   - Run accepted (Review mode, on accept): `commit([Change::design(file, to_bytes(doc))],
     RunAccepted { run_id, session_id, accepted_by }, author Person::vangogh_ai(run_id),
     co_authors [accepter], summary = run summary)`.
   - Run applied (Apply mode, when the run finishes and its changes are in the doc): `RunApplied`.
   - Idle checkpoint: per open file, a timer reset by every human transaction; after ~3 min
     quiet → `Checkpoint { reason: Idle }`, author = the editing person, summary "Checkpoint"
     (or an auto summary of the layers touched). On file close / switch / server shutdown →
     `Checkpoint { reason: Close }`. `Unchanged` is the normal outcome when nothing happened.
   - Snapshot the doc state that the version describes (after the run's transactions applied),
     serialized with `vangogh_io::to_bytes`; the image loader reads `.vangogh/blobs/<hash>`.
3. **Endpoints** (add to `docs/api/local-server-api.md`, both sides together):
   `GET /api/files/:id/versions?limit&after` (→ `Page`), `GET /api/projects/:id/versions`,
   `GET /api/files/:id/versions/:vid` (→ `VersionInfo`), `GET …/:vid/content` (canonical JSON, for
   a read-only preview render), `POST /api/files/:id/versions` (manual save, optional name →
   `create_tag`), `PATCH/DELETE /api/projects/:id/named-versions/:tagId`,
   `POST /api/files/:id/versions/:vid/restore`, `DELETE /api/projects/:id/versions/:vid` (purge;
   hold-to-confirm in the UI, Decision Kit: destructive, never batched).
   WebSocket: broadcast `versions.changed { fileId }` after a commit/tag/purge so the panel updates.
4. **Restore = an undoable transaction** (never a checkout): `read(vid, file)` →
   `vangogh_io::parse_document` → compute ops that turn the live doc into it (lane A's op diff),
   apply as one transaction through the command registry (undo restores the pre-restore state).
   First copy back any `images(vid, file)` missing from `.vangogh/blobs/` via `read_image`. Then
   `commit(…, VersionKind::Restore { from: vid })` so the history shows the restore.
5. **Compare** ("these 12 layers changed"): `diff` says which files changed; per file, read both
   versions and run vanGogh's op diff — not a text diff.
6. **Versions panel** (per file, Figma's version history; linked from Activity): list newest
   first with kind icon, summary, author (+ co-authors), relative time, named versions on top
   with rename/delete; click = read-only preview; actions Restore, Name this version, Purge.
   Activity rows for runs link to the version whose `kind.runId` matches.
7. **Purge**: after `purge`, remap stored version ids with `PurgeReport.rewritten`, and offer to
   also purge the same content from the op log / drafts / run logs if it should be gone
   everywhere (outside this crate).
8. **Note for the workspace**: this crate enables serde_json's `float_roundtrip` feature (exact
   float parsing, so canonical bytes are stable and restore is exact). Cargo feature unification
   turns it on for every crate in the same build (the server): parsing is exact and slightly
   slower; no behaviour change otherwise.
