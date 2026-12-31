# vangogh-store

`FsStore` persists local documents and images. The server implements `FsLayout`
to resolve project folders and file names, including moves and renames.
`fs::layout` defines the paths used by both the server and the store.

```
<project>/<File>.vangogh          snapshot          vangogh_io::write_atomic (temp + fsync + rename + dir fsync)
<project>/.vangogh/oplog/<id>.log records           one JSON line each; one write + fdatasync per batch
<project>/.vangogh/oplog/<id>.base recovery base   exact pre-edit bytes while a checked log is active
<project>/.vangogh/recovery/<hash>.vangogh         preserved external bytes
<project>/.vangogh/ids/<id>.json  session counter   {"nextSession":N}, atomic write
<project>/.vangogh/blobs/<hash>   images            private staging file, fsync, exclusive publish
```

## Recovery

Each file has one writer. `DocStore::append` rejects out-of-order records
and syncs each accepted batch to disk. Snapshots are written before log
truncation. A partial snapshot preserves the uncovered records.

Sequence numbers live in memory. On restart, the snapshot starts at zero
and the remaining records start at one. Only an incomplete final JSON record
without a newline counts toward `Loaded::dropped`. Recovery normally writes
a fresh snapshot. If an external edit prevents that save, the next append
checks the exact journal digest before replacing the torn fragment. Complete
records lacking their final newline receive a separator before the next append.

Malformed complete records, invalid transactions, mismatched review markers
and edits that cannot replay stop the editor with `damaged_journal`. The design,
log and pinned base remain in place. Preserve a copy of the project including
the hidden metadata before attempting recovery. Import a copy of the saved
design into a separate project or restore a verified backup to continue.

After a crash between snapshot replacement and log truncation, a byte-for-byte
match with the replayed document allows recovery to finish automatically.

The editor compares the open snapshot's SHA-256 with the current file before the
first edit of each unsaved batch. If the file changed, that edit is refused.
Otherwise the store pins the exact base alongside the journal. This adds one
snapshot-sized copy per dirty file and one read, hash and synced write on
the first edit after a save. It lets recovery replay acknowledged edits even
when a different program replaced the file before the server restarted.
Legacy logs without that copy still replay against the visible snapshot.

When a run finishes or stops, the server checks the open design on disk
even if the canvas had no pending edits. This costs one read and hash per run.
Autosave checks the visible bytes again after staging and before rename. If
they differ, **Changed on disk → Resolve → Keep both** preserves the external
bytes under the project's `.vangogh/recovery/` folder, then saves the open
canvas at its original path. Missing files require explicit recreation.
A second change invalidates the confirmation. All tabs see the same conflict.
The journal and base remain until the snapshot commits. Before returning to
an older server, resolve any conflicts and flush the workspace so no journal
needs its pinned base. These checks detect divergence at write boundaries.
They cannot lock out another program racing the final filesystem rename.

`BlobStore` uses SHA-256 hashes as image names. Each project has its own
blob directory. Reads and deduplicated imports check existing bytes against
the hash. A mismatch leaves the damaged file untouched and reports an error.
`fs::read_checked` streams a regular image of up to 32 MiB and verifies its
digest for the store, exports and backup checks. The caller decides when a
blob can be deleted. Explicit `put_upload` renews the grace period before a
reused revision can be collected. Inventory reconciliation uses `put` and
leaves the modification time of existing bytes alone.

Run `cargo test -p vangogh-store` for byte-level file compatibility, recovery,
sequencing and blob tests. The server's `local_golden` suite checks the
entire workspace layout.
