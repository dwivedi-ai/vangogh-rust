# Accept doesn't stick: "326 changes staged" keeps coming back (2026-12-12)

**Fixed and verified on a copy of the backup, 2026-12-12.** The original incident and
manual recovery are recorded below. The live project was left untouched during verification.

New drafts store transaction boundaries. Accept All replays them atomically with one undo
step. Partial decisions retain the boundaries of the remaining edits. Old drafts have no
boundaries, so restore retries missing-node edits after applying the preceding operations.
A failed replay moves the original JSON to `.vangogh/drafts/<fileId>/recovery/`.
The server clears the draft before acknowledging the decision. Refusals are logged and stay
visible in a dismissible notification.

The restored example displayed 314 grouped changes in Chrome. Accept All took the document
from 3,846 to 6,227 layers and survived reload. Both navigation layers had the expected fills
and variable bindings. Four runs produced byte-identical saved designs.
An intermediate run showed a different canvas checksum just after acknowledgement. After
caching the decision snapshot, a 600 × 400 sample had zero changed pixels during the undo
window, after acknowledgement and 1.3 seconds later. This sample cannot rule out a transient
repaint elsewhere. Rust replay matched the staged ops and restored the base in one undo.

## What was seen

In `.dev-workspace/test`, an AI suggestion (run `01M9KCN0P035A9X0MJ76HKVKR1`, Codex, stopped
early at the 2000-change limit) kept showing "326 changes staged" after Accept, many times.
On Accept the canvas showed the changes, then a moment later it flickered back, sometimes leaving
some old things in place.

## Core issue (backend, confirmed)

Accepting replays the suggestion as **one transaction**, but the suggestion was staged in
**several**, and it only works staged that way.

- The AI created a component instance in one batch, and in a later batch set `fills` and
  `boundVariables` on layers **inside** it ("Nav Home (current)" `2463993161:3663362658`,
  "Nav All files" `2680567510:4231013681`).
- Layers inside an instance aren't created by the suggestion's own ops: the instance pass creates
  them after a transaction's ops are applied (`Doc::apply`, `crates/vangogh-doc/src/doc.rs`), with
  ids derived from the instance and the layer's path (`derived_id`, `instances.rs`).
- Staged batch by batch, the pass ran in between, so the layers existed by the time they were
  edited. `Draft::accept` (`crates/vangogh-doc/src/draft.rs`) replays all input ops as one
  transaction: the edit comes before the pass, the layer doesn't exist yet, and the whole accept
  is refused: `409 conflict: the suggestion no longer fits the design (node 2463993161:3663362658
  does not exist)`.

Only 4 of the 1452 ops were affected; all of them fail together.

## Related backend bugs

1. **A saved draft is deleted on restart.** `drafts::restore` (`crates/vangogh-server/src/drafts.rs`)
   replays a saved draft the same single-transaction way when the file opens; when that fails it
   marks the run failed **and deletes the draft file**. Confirmed on a copy of the workspace: the
   suggestion was dropped as soon as the file opened.
2. **A successful Accept all doesn't clear the draft in browsers.** `accept_all` (`ai.rs`) marks
   the run applied but, unlike reject and partial accept (`resolve`, `restage`), never publishes an
   empty `ai.draft`, so clients keep the run's old staged ops.
3. **Errors sent back to the browser aren't logged** by the server, so the 409 left no trace in the
   server log.

## The flicker (UI, follows from the backend bug)

The UI behaves as designed (`apps/web/src/editor/decisions.ts`):

1. Accept shows on the canvas at once (a local preview of the staged ops).
2. The decision is sent after the 3 s undo window (`COMMIT_MS`).
3. The server refused it (409), so the preview is removed and the suggestion comes back.
   The status line says "Couldn't accept … It's back to review." for only 6 s: **easy to miss**,
   so it reads as a flicker.

"Leaves old things" (likely, not reproduced): earlier partial accepts of this run had succeeded
(18 undo steps recorded), via the pick path, which works around the bug. So part of the suggestion
stayed applied while the rest bounced back.

## Possible jump after a successful accept (unconfirmed)

The preview is built in the browser from the staged ops, which include stored derived geometry;
the server replays only the input ops and recomputes layout. If the two disagree (text measured
differently, auto layout settling differently), the canvas jumps when the server's result replaces
the preview. Not reproduced.

## What was done

- Backed up the project to `.dev-workspace-backup-20261212-020502/` before anything else.
- Accepted the suggestion on the live server in two partial accepts (the pick path):
  everything except the 4 ops (1415 layers created, 3846 → 6227 layers, the instances expanded),
  then the 4 remaining edits. The run is `applied`; every created layer and final property value
  is in the document. The accept is on session 259's undo history.

## Original checklist

1. `Draft::accept`: commit the draft so it fits the way it was staged (e.g. replay the staged ops,
   which include the instance pass's creates, or apply per staged batch as one undo step).
2. `drafts::restore`: rebuild a draft op by op (as `Draft::rebase` does) and never delete the
   draft file when restoring fails.
3. `accept_all`: publish an empty `ai.draft` when it succeeds.
4. Log decision errors on the server.
5. UI: make a refused accept obvious (not only a 6 s status line).
6. Tests: a suggestion that creates an instance and later edits a layer inside it, for Accept all
   and for restore after a restart.
7. Reproduce the possible preview/server jump on a copy of the workspace.
