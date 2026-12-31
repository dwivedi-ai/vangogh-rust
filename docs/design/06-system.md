# 06 — What the system must do

A screen can only be honest if the system behind it behaves a certain way. "Stop keeps your work"
is a sentence in a design and a property of the server. This file lists what the AI system has to
do for the screens in [03-ai.md](03-ai.md) to tell the truth, and what it does today.

It comes from three places: the code as it is on this branch, the harness-engineering study in
`research/harness-engineer`, and the earlier AI-harness research. Where those studies recommend
something, it is listed here only if a screen in this spec needs it.

**Baseline, 12 December 2026.** The first section describes the working tree. The second defines redesign targets and identifies gaps. [Implementation evidence](../notes/2026-12-12-astra-progress.md) distinguishes simulated services from installed CLI checks and live accounts.

## 1. Current behavior to preserve

### Runtime, context and permissions

- The server can expose Codex and the Claude adapter together. It also supports single-provider configurations, Demo and Off. A request resolves its provider and model before launch. History may lack either field on older records. Never infer an old runtime from today’s default.
- An interactive CLI with a scoped MCP connection has its own permissions and sign-in. The programmatic Claude bridge requires explicit metered configuration. No automatic fallback to another account, billing path or runtime.
- Canvas write scope and project read policy constrain vanGogh commands. Runtime permissions control native tools. Known native events have separate receipts. Rejecting a suggestion cannot reverse a source edit or download. Transcript rendering must never execute commands or fetch embedded URLs.
- Project guidance and research notes persist locally. Save explicit remember requests directly. Inferred guidance requires a proposal and a person's decision. Provider changes use portable outcomes and project context. Native session handles remain private to the original provider, project and thread.

### Stop, discard and recovery

| Event | Editor contract |
|---|---|
| Stop or Pause during in-app design work | Interrupt the original worker. If completed staged operations exist, retain them for review and prevent automatic Apply. An empty run can cancel immediately. Pause also blocks new work. |
| Cancel a code or external run | The in-app partial design guarantee does not extend to these runs. Check separate file and tool outcomes. A disconnected external Suggest client may finish its draft for review. |
| Provider failure or budget exhaustion | Keep completed staged work for review when available. Show the recorded reason. An empty failure has no draft. |
| Reject a property or the remainder | Remove only unresolved operations. Prior accepted changes and unrelated manual work stay intact. A confirmed rejection has no promised restore action. |
| Decision sent without acknowledgement | Keep the visible result stable. On reconnect reconcile the server's document and run state before retrying. Do not report Saved based on a local preview or a beacon. |
| Server restart | Recover durable transactions and saved drafts. New tagged journal entries can repair interrupted acceptance and Undo receipts. Recovering a partial accept requires the matching saved draft. Preserve unreadable or conflicting drafts for recovery where possible. Do not restart native commands or assume a pending approval survived. |
| Undo | During the three-second decision window Undo cancels an unsent decision. Another decision or leaving can flush it earlier. Committed edits use session history. Activity can Undo run after restart with a saved inverse and an intact dependency check. |

See [completion](../../crates/vangogh-server/src/ai/completion.rs), [review](../../crates/vangogh-server/src/ai/review.rs), [journal recovery](../../crates/vangogh-server/src/drafts/journal.rs) and [decision timing](../../apps/web/src/editor/review/decisions.ts).

### Work in parallel

A session refuses a second active request. Two-direction requests are sequential and retain independent suggestions. Provider capacity determines when work can start. Scope overlap and shared dependencies determine which changes can commit safely. Two proposals may concern the same screen. Even disjoint screens can depend on the same token.

Commits serialize per file. Validate current values, target existence and structural dependencies under the file lock. Keep a manual green fill when blue conflicts, accept independent padding and leave unresolved work reviewable. Preserve original batch order. Accept all for one proposal produces one undo step. Publish after a durable write and send acknowledgement after the corresponding editor updates.

A screen deletion or a deletion count reaching the project threshold requires human review, including in Apply mode. A-07 specifies the consistent confirmation still needed across all entry points.

### Status outside an editor

The shell can query `/api/ai/status` independently of an editor socket. The [web query](../../apps/web/src/api/queries/sessions.ts) refreshes every 60 seconds. Project sessions report pending and running work. Activity pages supply terminal receipts. File synchronization supplies the live document, runs and previews when opened. Reconcile by project, file and run ID. A stale list cannot authorize a review decision.

## 2. Redesign targets and remaining gaps

### Stopping and waiting

Expose structured stop reasons, retained counts, failure categories and retry timing when available. Distinguish optional design questions from live runtime permission prompts. A native prompt can expire or be cancelled. Durable questions and resumable plans are future work. Skip never grants permission or increases scope.

### While a run works

The editor receives staged batches and selected native events. Design a separate state for waiting on a tool. Render provider-supplied progress without requiring private reasoning. Steering, dropping individual parts during generation and a durable queue remain targets. Surface manual changes that affect a proposal without freezing unrelated edits.

### What a run may use, and what it reports

Keep supported models and controls specific to each runtime. Effort currently uses server configuration. Expand receipts to cover library version, mode, overrides, typed values, missing tokens, guidance consulted and dependent layout changes. Distinguish verified facts from a model summary. Show unavailable references and unsupported attachments before Send.

### Checking

These are what "Checked, not claimed" needs. The study's evidence for them is in 07.

| Need | Why | Today |
|---|---|---|
| **The target was changed.** A run asked about a place changed something in that place | the commonest silent failure on a second request is editing something else while the old result still looks fine | not checked |
| **Still editable.** A changed layer is the same kind of thing it was: text is text, an instance is an instance | a picture of a layer can match it exactly and be useless | not checked |
| **Outside the scope is identical** | proves promise 3 instead of asserting it | writes are refused; the proof isn't shown |
| **Text not asked about is unchanged** | removing content can make a layout "better" | not checked |
| **Dependent layers are looked at.** A change inside an auto layout can clip or push its neighbours without changing their records | the stored data doesn't show it | partly: the design check runs |
| **A render that failed says so** | a failed render that returns an empty picture looks like a result | *(confirm)* |
| **The preview is of this result** | a file that exists isn't proof it was made from this draft | *(confirm)* |
| **Checks decide; a model looking at its own picture doesn't** | measured checks help a model correct itself; a model's opinion of its own work doesn't, and is lenient | the finish check is measured |

### Without a model

| Need | Today | For |
|---|---|---|
| **A fix is a command.** Every design-check fix runs with no model | exists for the check | A-16, E-15 |
| **Replay.** The exact change from an edit or an accepted run, applied to matching layers elsewhere | not built | A-16 "Apply to the others" |
| **The route is computed by rules** from the selection, the attachments and the words, and shown before sending | not built | A-02 route line |

### Alternatives and plans

| Need | Today | For |
|---|---|---|
| **Directions.** More briefs and automatic similarity checks | two editable briefs with separate previews | A-18 |
| **Difference comes from the briefs,** never from randomness | | A-18 |
| **Drafts side by side,** and an accept that takes parts from several | partial accept exists for one draft | A-18 combine |
| **A plan freezes what may be touched** | not built | A-17 |

### Outside agents

| Need | Today | For |
|---|---|---|
| **Runs are marked with who made them** everywhere they appear | external model attribution exists, presentation varies | A-12 |
| **A first-contact question** per project | not built | A-12 |
| **What design data vanGogh supplies** follows project settings | read roots exist | S-06b |
| **Text from the design is marked as content,** in what vanGogh gives an agent | *(from the research; confirm)* | A-12 |

### Lists and status

| Need | Today | For |
|---|---|---|
| Status over the socket, not by polling | runtime status polled every 60 s | 04 |
| Paged lists of files and activity | Activity supports Load more. Verify file-list coverage separately | S-04, S-07 |
| A light list of a file's screens | the whole document is parsed | S-09, S-03 |
| The run budgets in the AI's status | server flags | A-13 |
| Notification events, kept until read | not built | S-14 |
| The measures in the README, recorded locally | partly, in the activity log | README |

## 3. What not to build

The research is as useful for what it rules out.

- **A step where the model is asked to check its own work with nothing new to look at.** It
  doesn't reliably help and costs a turn.
- **A second model that fixes what it criticises, automatically, before the person sees the
  result.** A model's critique is well below a person's and too generous. Show its notes; let the
  person decide.
- **More revision rounds as a route to quality.** Measured results show extra rounds can make
  work worse.
- **Judging geometry from pictures.** The engine knows where things are.
- **A model that reads every message to decide where it goes.** It adds a wait to the most common
  requests. Route by rules.
- **Concurrent unvalidated commits.** Separate drafts can overlap. Serialize and revalidate commits.
- **Randomness as the source of variety.**
- **Automatic network requests triggered by rendering a transcript.** A deliberate research or download action remains available to the agent.
- **Silent promotion of guesses into standing instructions.** Agents can record research, working notes and explicitly requested memories.

## 4. Verification order

Preserve native permissions first, then exercise switching, workspace recovery, evidence and long-lived threads. Use [J-12 through J-16](05-journeys.md) as acceptance exercises. Verify failure and restart behavior alongside the happy path. A simulated response verifies integration behavior only.
