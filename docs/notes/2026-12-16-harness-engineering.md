# Harness engineering record

Started on `ui-harness-integration-2026-12-16` at `ae84d37`, including the working-tree plan and
[visual verification research](2026-12-16-visual-verification.md). The master queue
tracks work still required. Tests use synthetic designs, temporary workspaces and separate profile
directories. Timings are local observations, with no paid model or live provider involved.

## 1 · Approval and memory

### Separate summary text from authority

Before the change, the new `guidance::no_edit_suggestion_cannot_teach_a_project_preference`
test failed. Finishing an external Suggest run with a tagged 86-character line-length exception
wrote a dated record into `config/design-sense.json`. The next file received that text in its
automatic skill despite empty decisions. The automatic Apply control also failed.

Removed summary extraction, pending draft metadata and the writes at completion, full and partial
review and storage reconnect. Older draft fields are ignored. The original summary stays in history.
The settings endpoint retains stored `kept` entries across edits, including retired rule IDs. Only
explicit `off` settings reach skills and lint. The approved decision path remains independent.

The same no-edit and Apply controls now pass, with partial review, undo, rejection, invalid settings,
an explicit project choice, an actual fake-adapter request and a restart covered. Focused Rust gates
passed for guidance (7), external runs, sessions, skills and lint (33), AI skills and verification (30),
and draft recovery (32).

Loopback probe on the original and changed debug binaries, two files alternating, 30 warm requests
after two warmups per sample. Start medians were 2.59–2.68 ms versus 2.75–2.81 ms in two paired
repeats. Finish medians were 2.68–2.90 versus 2.71–2.81 ms. Context fell from 4,732 to 4,057 UTF-8
bytes, including a shorter automatic skill. No speedup established.

### Retrieve and correct approved choices

On the old server the 13th decision hid the only matching one. A brief longer than 2,500 characters
also lost its tail. Both run paths now share one projection. The first excerpt ranks visible targets,
then distinct matching terms, then recency. It keeps whole records and pays for escaped bytes. A
matching scope can include a main component or a containing frame. The per-run `get_guidance`
tool reads either section again with the current policy and mount. A file, thread or private profile
cannot be supplied as an argument. The tool reuses the existing revision-checked text reader, so
multi-byte boundaries and edits between pages behave like the other canvas reads. See also the
[MCP guidance on pagination](https://modelcontextprotocol.io/specification/2025-11-25/server/utilities/pagination).
The 18-tool budget still holds. The low-level `node.setProperties` escape hatch remains accessible
through `find_commands` and `run_command`.

Two other reproductions changed the design. Editing only the words of a layer decision widened
it to project scope. Edits and supersessions now preserve omitted targets and require explicit
retargeting to widen. Replacing a project directory was refused at the HTTP boundary but a
worker with an open document still read the other project's brief. Its inner tool call now verifies
the host's project binding too. Retrieval and asset reads share one ordered asynchronous path.

A designer can supply an optional topic. Distinct active answers on the same topic at the same
scope surface a conflict in the editor and agent context. Topic and exact scope are intentional.
No semantic contradiction detector runs over arbitrary prose. The structured targets come from
the designer or editor, including when a model proposes a preference.

### Keep personal choices and replay separate

The local server has no authenticated person identifier. A session ID names shared design work.
Personal defaults therefore belong to the editor's browser profile and origin, after an explicit
confirmation. The editor re-reads them on direct design submissions. Edits require the revision
the designer reviewed. Concurrent tabs serialize updates with [Web Locks](https://developer.mozilla.org/en-US/docs/Web/API/Web_Locks_API)
when available. [Origin storage](https://html.spec.whatwg.org/multipage/webstorage.html#the-localstorage-attribute)
does not distinguish people sharing a profile. This choice follows the distinction between personal
and shared settings in [Git configuration scopes](https://git-scm.com/docs/git-config#SCOPES).

The runtime adds these defaults to the outbound user context only. The initial system prompt, shared
transcript, project files, review, external agent and research tools never receive that input block.
A provider still sees the text and can repeat or reflect a choice in shared output. The confirmation
explains this. Revocation changes future requests and preserves history.

Before the replay change, both historical messages and an opaque native handle could carry a
superseded choice into a new request. Continuation now depends on the active file, read scope
and membership, approved evidence, temporary context, personal choices and explicit rule settings.
Changing prompt wording alone does not reset a compatible conversation. The whole-file case skips
the membership walk. A run that reads a new guidance revision is ineligible for later replay even
after a revert. Open tasks use access identity separately, so editing a brief does not discard pending
work or revive a superseded task.

The shared read path passed 45 integration cases across guidance, history, external calls and
research. These include direct replacement under an open document, moving a child out of an
authorized selection, a fork, two profiles, multiple files and projects, same-provider continuation,
revocation and scans of saved project bytes. Web type, import and style checks and 203 focused web
tests passed. The real editor journey covered opt-in, two browser profiles, reload, cross-tab
revocation, checks of outbound WebSocket messages and unchanged project decisions.

### Independent review and follow-up

The isolation review found three gaps beyond ordinary replay. A concurrent edit during admission
could change a draft after read scope was computed. The worker could save a reference into a
replacement project. A new external agent could inherit another agent's unfinished request.
The host now builds a turn from a single document snapshot, validates the live project binding
on worker operations and restricts continuation by runtime and profile. Handoffs with restricted
reads use a local summary. Selection membership is rechecked after document changes. Component
instances inherit accessible decisions on the main component while local exceptions take priority.
The session retains original user instructions and stable task IDs after an edited brief, but
withholds the prior model's pending prose. Confirmed by the session test and a two-agent server
replay with a revised brief. The matching agent kept the original request. Neither received the
old palette direction.

Isolated server probes covered a project replacement during a turn, tightened asset permissions,
component inheritance, two external agents and edits to scoped decisions. No new files appeared in
the replacement project. Two further paired warm probes measured 3.12–3.97 ms versus 3.11–3.20 ms
for admission. With 13 decisions, 4.22–5.01 ms versus 4.88–5.00 ms. The latter excerpt shrank from
14,083 to 13,393 bytes and included the formerly omitted decision. The remaining brief was readable
on demand. Regression runs during this stage included 266 server library and 207 integration tests,
34 engine and 1,349 web tests, and the editor memory and project guidance journeys in Chrome.

An independent adapter audit moved native question handling behind registration, retained explicit
runtime choice for a single installed runtime and split truncated-call behavior from resume support.
The previous bridge test lost a cut tool's ID. Both bridge cases passed against the local scripted
endpoint after the change, including the MCP round trip. Duplicate or missing IDs stop the turn.
The third-runtime registration and continuation tests exercise the public interfaces. Paid services
and other operating systems have not been exercised.

### A permission change during a live run

* File → pages, file → selection and pages → selection could leave an active
  run reading private coordinates with `get_node` and `track_work` and committing
  a rename. Other reads already refused. A temporary restriction followed by
  restoring the old setting still allowed automatic Apply. A delayed native turn
  acknowledged an update with 204 after its access should have ended.
* Bind the read grant, whether the scope is genuinely selection-only and the
  original deletion threshold to each prepared run. Replace the separate
  transient Apply limits. Recheck at registration, handoff, provider delivery,
  the start of each external request, review and final acceptance. A changed
  read grant needs a fresh context. Write-only restrictions keep the design
  reviewable. A native refusal is still permitted. No new model call.
* Saving the policy retires all affected active grants in that project under
  their document locks. Signal the existing stop mechanism and cancel blocked
  provider work outside the locks. Recheck on disk at the boundaries too.
  A manual change followed by a restore **between** checks cannot be observed.
  Once observed, restoring the old file never reactivates the interrupted run.
  An already completed record can be read under its own original grant again.
  A record predating grant evidence stays available to the person.
* The editor retains the transcript, measurements and recovery information.
  External polling has its own endpoint. Never send private steps to the
  client for filtering. A revoked response carries only ID, state and a
  generic explanation, including the interruption signal. The original MCP
  path also crashed on a work declaration without an active run. All run-only
  tools use the same admission check now.
* Replay included direct policy file changes, failed saves, identical grants,
  project replacement and reconnection, another project, a third runtime,
  blocked native requests and steering. Approval and undo after a cold restart
  matched the pre-interruption preview. Four six-call batches changed grant
  during a real render at 3, 9, 18 and 30 ms. In a second five-run replay, all
  four replies per batch were withheld including completed reads. No later
  edit ran. The earlier edit stayed with the designer. Ordinary Cancel used
  to reply with a 29,304-character image, private text and a successful later
  rename in five of five trials even after cancellation was acknowledged.
  All five now return invalid state and no data. Independent unit coverage
  holds the actual tool lease while cancellation runs.
* The focused gate passed 69 server library checks, seven runtime checks and
  60 integration cases with three existing ignores. MCP passed seven library,
  17 end-to-end and 24 protocol tests before the last cancellation fix.
  The stricter external check adds disk work. In a 64-request warm sample
  debug medians were 1.653 → 1.861 ms for one read and 3.450 → 3.759 ms for
  eight. Other batches varied in both directions under shared load. Preserve
  the disk check before considering combining worker dispatches.

## 2 · Command diagnostics and recovery

On the previous stdio MCP build, a valid repair and an unrelated rectangle after a vector error both
qualified for automatic Apply. Deleting the text flagged by a refused finish also qualified. So did
reading a different layer after a failed lookup or exhausting the snapshot allowance. The completion
receipt has to connect a diagnostic to a surviving result on the verified draft.

The [Clang diagnostic model](https://clang.llvm.org/docs/InternalsManual.html#fix-it-hints) and
[Rust diagnostic guidance](https://rustc-dev-guide.rust-lang.org/diagnostics.html) inform the
separation of precise source ranges from certainty that a change is safe. Preserve incomplete
geometry as an error. A syntax fix alone cannot establish that the requested edit survived.

### Parser, evidence and cost

The typed parser accepts bare layout keywords in their own attributes. The quoted and unquoted
forms yield identical ops, scope, selection and warnings. Free text and bindings retain their
grammar. The original UTF-8 range survives escaped attributes. The underlying path parser reports
the offending segment, missing operand and coordinate. Duplicate attributes and repeated patch
targets point to both locations. All 14 negative controls left the draft outline unchanged, even
when the source created a layer before the error. Failed planning can still consume fresh IDs.
The SVG comma rules follow [the path grammar](https://www.w3.org/TR/SVG2/paths.html#PathDataBNF).
Only an argument decode error needs the outer command schema. One MCP vector error went from
532 to 82 bytes. The next call corrected that single operand.

With the same 50,442 and 29,966 byte inputs, the two successful requests eliminated two failures
and 80,418 bytes of repeated markup. In two local debug runs of ten samples each, the larger bare
case had 78 and 181 ms medians, quoted 77 and 157 ms. Smaller medians were 46 and 52 ms versus
47 and 50 ms. The original failure plus resend took 353 and 93 ms for the larger case and 198 and
55 ms for the smaller one. Load and timing varied. The established saving is in calls and bytes.
No retry API, correction model or extra validation pass was added.

The receipt indexes the original attempts and any confirmed repairs. A successful write must
match the canonical command and all arguments outside the diagnosed token or a unique field
spelling correction. The value and other fields stay identical. Consecutive proven corrections can
lead to one successful edit. An unrelated write, ambiguous correction, missing layer, stale base
or later overwrite cannot clear a failure. Later edits to the same layer, even a rename, currently
err toward review. A separate outstanding task can remain partial alongside a recovered attempt.
Stored attempts from before this feature have no invented classification.

The first review implementation incorrectly allowed removal of text paint, off-screen rotation
and deletion of the 51st failing layer. The finish gate now retains unsampled rule and layer pairs.
The same lint pass must positively remeasure those checks, with the same rules, on resubmission.
Contrast that cannot be measured, unpainted spans, fully clipped text, deleted targets and a
disabled rule stay pending. Rules without positive evidence can still go through human review.
The persisted display sample remains capped. Partial acceptance and restaging invalidate the
original repair proof. Seven real MCP cases, 14 syntax corrections, a 51-layer run and a
second independent replay covered these controls.

A refused external finish previously disappeared on cancellation. The live and saved transcript
now receive the same suffix, including both kinds of finish, without cloning earlier payloads.
With 60 prior 50 KB failures, two alternating local debug pairs (17 reads per sample) gave median
outline latency 1.38–1.59 ms before, 0.89–0.93 ms after. Empty-history medians were 0.75–0.88
and 0.76–0.88 ms. No release latency claim. The real Chrome journey covered disclosure and
reopen, export, interruption, partial work and acceptance after a concurrent edit. Focused gates
passed for commands and geometry, 174 AI tests, 26 lint tests and 23 external integration tests.
The wider regression and release checks remain required.

### Reproduced for following stages

* Invalid unquoted markup values cost two failed calls and 80,418 bytes of repeat input across two
  large fixtures. Duplicate attributes silently targeted the first ID.
* One Apply result left an 8 px edge error and 24 px gap discrepancy. Explicit resize constraints
  worked through `node.resize` but were ignored by an equivalent markup patch.
* With 95 installed Liberation Sans layers and 25 unavailable IBM Plex Mono layers, lint gave
  100/100 and the fallback rendered byte-identically to Geist. The browser cleared the warning
  after a fixture rescan but fetched no font. Reload alone changed 37,368 pixels across 25 rows.
  The 923-family catalog needed 217,236 bytes and took 12.7 seconds cold on the isolated debug host.

## 3 · Typography, rendering and layout

### Font discovery and evidence

An isolated external Apply run with IBM Plex Mono missing on 25 of 120 text layers returned
100/100, no problems and an automatic commit. The other 95 requested Liberation Sans, available
in the fixture environment. The missing 25 looked exactly like explicit Geist. After the fix
the same edit, snapshot, lint and receipt identify all 25 IDs. The first finish returns a
reviewable suggestion in the same turn. The server refused the external client's own acceptance.
The original names survive. A control using available families still applies. A styled-range
regression covers two missing spans in one layer and a fully overridden missing base.

* Use `find_fonts` to browse 20 names at a time by substring. A continuation carries the font
  generation. Exact checks accept weight, italic, variation coordinates and up to 256 sample
  characters. The offline catalog is shared with the install endpoint. No network or installation
  occurs on discovery. One listed tool replaced `node_setPosition` in the ordinary 18-tool set.
  That command remains callable and indexed. Verified in the shared design toolset and through a
  local stdio MCP process talking to a disposable server.
* The first name search took 13.5 ms with the style scan still running. Next two pages took
  2.8 ms each. Warm reads of the full server catalog fell from 48–70 ms to 7.5–9 ms by encoding
  each revision once. The 923 style records matched after JSON normalization. Cold scan still
  took 6.8 s in that run. These are illustrative local debug timings, sensitive to concurrent
  builds. Name discovery folds duplicate case variants.
* Selection, glyph fallback and synthesis are different. Use the renderer's collection for
  selection, including the browser file endpoint. A mixed-script snapshot reported Liberation
  Sans with Noto Sans Arabic and Noto Sans CJK KR. A missing Latin family drew the embedded face.
  See [CSS Fonts matching](https://www.w3.org/TR/css-fonts-4/#font-matching-algorithm)
  and [SkParagraph's runs and visitors](https://github.com/google/skia/blob/main/modules/skparagraph/src/ParagraphImpl.cpp).
  The local Skia cache restored glyph runs but lost unresolved code points on the next layout.
  Exact samples therefore inspect painted glyphs and report the Unicode clusters containing a
  missing glyph. Snapshots inspect the existing shaped runs without a second layout.
* The managed disk registry replaces files rather than accumulating them. Independent capture
  registrations survive. The server's revision changes on resource updates and restart. A real
  rescan in a second client, a deliberately stalled face transfer, same-family replacement,
  removal and reinstall exercised the browser cache. In Chromium the corrected canvas matched
  a full reload. One replacement changed the label width from 201.609375 to 148.546875 px.
  The old behavior left 37,368 pixels stale. Browser regressions cover explicit replacement
  selection and undo. An alias backed by a different internal family is a usable registration.
* Native agent PNG and CLI PNG matched byte for byte with a fixture absent (`cb94da8bb525`)
  and present (`7cc43284e94c`). PDF inspection showed embedded Geist or JetBrains Mono
  respectively alongside Liberation Sans. Removal and reinstall restored the matching pixels,
  warning counts and availability without rewriting any of the 25 requests.

### Layout refresh and cache checks

* With an isolated server and an absent alias, an external markup call created a 176.5 px
  label. After installing the alias the PNG used the new face while the outline still said
  176.5 until Finish. The repaired outline measured 244.81 and removal returned 176.5. A row
  test also checks its neighbour and the accepted layout. Reflow seeds the existing derived
  geometry pass using the document's font index. No fake text edits, user history entries or
  changes to original proposal batch boundaries. A final submission sees no new tool result,
  so a change in geometry at that point invalidates prior evidence and requires review.
  Other live cases covered a normal completion, a missing face and a shape-only frame.
* Independent Chromium checks covered a selected After view across reload, process restart
  and return from Home. A replacement request deliberately blocked while a subsequent removal
  finished used to keep drawing the old face in the new box. The browser now cancels the
  superseded requests. Exact fallback pixels survived the obsolete response. Saved previews
  rederive only their displayed geometry from original inputs, leaving indices and conflict
  evidence intact.
* A shape-only run sometimes entered review during the first font load. In an independent
  24-launch sample six fresh hosts failed. All warmed or isolated controls passed. Another
  sample reproduced five false holds among 18 launches with downloaded faces. Discarding
  irrelevant font changes and restoring managed faces before the first edit cleared all 54
  cold trials with 0, 1 and 12 managed faces. Warming now overlaps opening the workspace.
  Another paired sample saw six holds on 48 old launches and none on 48 new launches.
  Wall times were noisy under concurrent builds. With 12 managed faces median time from
  launch to finish went from 565 to 482 ms for text and 139 to 146 ms for a frame.
  With one face, the frame median rose from 150 to 226 ms. Recheck this in release mode.
* Replacing bytes under a family produced the same file and layer preview on disk even as
  the editor changed. The new render matches the live PNG on both sides of replacement.
  The disk entry includes one 20-byte [private PNG chunk](https://www.w3.org/TR/png-3/#5Chunk-naming-conventions)
  identifying the saved time and font resources. Pixels and key are written atomically.
  `crc32fast` was already in the server's dependency graph. Older cached images warm on first
  use. A published chip previously stayed 216 px wide. Its remeasured library view is 82 px
  wide after replacement. Publish and import still use the original stored definitions.

### Defaults, installation and evidence

* The bundled asset declares one shared family in the schema. Old files and explicitly
  authored choices keep working. `document.setDefaultFont` takes a family or explicit null.
  The editor's Page inspector, new text, a new local text style and SVG import without a
  family follow it. Changing the file setting never rewrites an existing layer. Direct
  commands, markup and linked styles share the rule. A four-label Apply run rendered
  the original first and last labels in the bundled face and the middle two in an alias
  for JetBrains Mono. A selection-only command could not change the root. The file
  default initially appeared in restricted context. The context and font tool now use
  the same read check. The failing fixture and the randomized read/write suite pass.
* A failed request for a second face left a working first face installed and could
  overwrite an existing installation. The server now validates and stages all faces
  off the catalog path and publishes under the same lock used by scans, with backups
  for rollback on I/O errors. A local HTTP service proved both failures left the
  original revision, installed state, effective family and files unchanged. This does
  not provide a multi-file transaction across power loss or independent servers.
* Static, variable and competing styles under one name exposed incorrect picker
  weights and priority. The bundled family wins, then registered aliases, then system
  fonts. Skia breaks ties for inferred presets only where same-slant faces compete.
  An independent check matched catalog, search, resolution, rendering and file bytes
  for 51 styles and eight mixed-face cases. Warm catalog median was 4.10 to 3.80 ms
  on 100 paired requests, refresh 23.46 to 24.56 ms. The differences are small relative
  to host load.
* An intervening font query used to consume a pending refresh. Replacing a face after a
  fixed-size snapshot could also apply changed pixels as checked. Text evidence now
  tracks the actual labels in each crop. Family versions are shared across snapshots
  without pinning font bytes. Ten live cases covered unrelated downloads, fixed labels,
  new faces, sibling and shape crops, hidden parents, explicit replacement, targeted
  and whole-frame recapture. A sibling crop leaves a hold naming just the affected layer.
  A fresh crop of that layer clears it. A system rescan or script fallback can affect any
  family, so those changes remain conservative.
* Chromium exercised creation, style, explicit and implicit SVG families, reset, undo
  and reload. With a managed alias the initial editable width used to be 153.81 px
  while the server drew 201.61 px. Live and committed widths now agree at 201.61 px
  through one font request. Replacement in an active session, weight 700 and removal
  matched at 148.55, 154.05 and 163.61 px. An unused file default costs no face download.

* The active text session owns history while inspector buttons have focus. Form fields
  retain native undo. The editor releases the session on unmount, so a click from
  label A into B can no longer redirect the next panel action to the saved document.
  The direct-switch, undo and style checks ran in Chromium. Families with quotes,
  controls and escapes use [CSS string serialization](https://drafts.csswg.org/cssom/#serialize-a-string).
  A real editor and imported SVG exercised the original names.
* Twelve real position edits used to run six used-family walks and twelve calls each
  to WASM missing fonts and characters. All three counts fell to zero. Two style
  changes still made one of each call per change. An isolated selector benchmark
  across 40 transforms of 100,003 layers went from 40 walks to one and 25.89 to
  0.0022 ms median. This measures lookup work alone. The production WebGL script
  comparison counted 0.154% of pixels above 8/255 and 0.061% above 24/255 in the
  163,200-pixel sample. Rerun after the remaining renderer changes.

### Painted text and clipping

* A 210 × 42 label passed inside a 260 × 70 clip with most of the sentence
  missing. Increasing the declared width to 350 made a visible “OK” fail. A
  cropped accent, half an emoji and boxed missing characters passed. A Japanese
  label reported the default Latin family even though only Noto Sans CJK KR drew it.
* For text inside clipping frames, inspect the [glyphs Skia visits](https://skia.googlesource.com/skia/+/refs/heads/main/modules/skparagraph/include/Paragraph.h)
  at the painted line positions. The comparison with native PNGs covers seven text
  settings with a 1.5 px limit per edge. Use the intersected clip in the scene index
  and find the responsible ancestor only for crossings. Auto-layout padding remains a
  constraint on the layout box. Ordinary glyph overhang into padding is possible.
  Rotated clips, masks, rounded corners and decorative effects need separate inspection.
* [Glyph zero](https://learn.microsoft.com/en-us/typography/opentype/spec/recom#glyph-0-the-notdef-glyph)
  after fallback produces a resource warning with Unicode clusters. Hidden spans
  and an intentionally truncated suffix do not generate missing-glyph reports.
  A missing authored family remains a resource issue even when its run is transparent
  or truncated. The two checks are distinct. Preserve the authored text and give the
  designer a choice about substitution. The first 33 cases and 15 additional edge
  cases ran through external calls with native snapshots and completion. The
  512-distinct-missing-character stress case took seconds on both debug builds.
* Moving a clear container clipped an unchanged descendant, but the change filter
  discarded its finding. Keep the ancestor dependency, including through partial
  rechecks. Under selection-only access the agent receives the repair request
  without learning the clipping frame's name or id. The editor retains the full
  verification report. The server external suite passed all 24 cases.
* Worker-local paragraph caches caused a mixed-script lint median of 75.75 ms
  versus 10.46 ms before the new checks on 120 labels. With compact measurements
  shared across workers by weak identity of the immutable layer and font generation,
  another paired run measured 7.57 versus 7.55 ms. The first write still costs
  more, 108.73 versus 82.72 ms for this case. PNGs matched across five workloads.
  Thirty-two cancelled 360-label drafts increased resident memory by 237 MiB
  versus 32 MiB on the control. A lint-only inspection now retains measurements
  without keeping the Skia paragraph alive. The repeat finished at +46.8 MiB versus
  +29.7 MiB, with stable usage across the last five iterations on the new build.
* Actual ink in a crop now determines the family and missing-character notices.
  Across 14 fixtures and two regions apiece, all 28 PNGs were byte-equivalent by
  hash. Blank, transparent and ellipsized areas stopped claiming substitutions.
  U+10FFFE is reported only where its missing glyph appears. Clip bounds are
  conservative near antialiased edges. This does not prove absence of occlusion.
  The full and cropped snapshots, 33 completion cases and 15 edge cases were
  repeated through external tools. Across five paired 120-label workloads, all
  snapshots and dispositions matched. In the last mixed-script run, write time
  rose from 96.59 to 151.57 ms, repeated lint went from 7.84 to 6.64 ms,
  snapshot from 129.91 to 128.32 ms and full-loop CPU from 400 to 410 ms.
  These are debug medians on a shared host during compilation. The extra work
  on the first write is still visible.
* A family arriving just before submission exposed a stale layout check. Compare
  remeasured copies at the finish gate only after a font generation change.
  The server still holds an unseen change for review. Both isolated arrival tests
  passed, including the local Google Fonts fixture. The long-copy design-system
  reference actually clipped three labels in a fixed desktop-height screen.
  Keep that failing control and verify all component boxes and paragraphs on a
  content-height screen. The AI and lint suites passed 186 and 100 cases at the
  next checkpoint.

### Defaults and the evidence a designer sees

* The automatic skill and system prompt set conflicting rules. One required the
  observed palette, a global grid, type sizes and a single focal point. Another
  forbade any stack in a poster. Review also prescribed applying every warning.
  Choose layout per relationship. Preserve the existing rule IDs, project switches,
  accessibility checks and factual guidance. Manual skills now use related
  examples, tokens, reported issues and the intended result. The markup tool
  illustrates its syntax with a short bound stack instead of a sample sign-in UI.
  [WCAG text spacing](https://www.w3.org/TR/WCAG22/#text-spacing) concerns
  user overrides. [Contrast](https://www.w3.org/TR/WCAG22/#contrast-minimum)
  and [minimum target size](https://www.w3.org/WAI/WCAG22/Understanding/target-size-minimum.html)
  have distinct thresholds and exceptions.
* A dense operator console with a requested 6 px rhythm, a narrow typeset essay and
  a concert poster with free lettering and a flowing venue block all rendered
  identically through the external tools. The snapshot hash prefixes were
  `7126d0f973`, `bf2256a392` and `9f3ef03c46`. The old feedback offered
  to replace every 6 px gap and shrink each 110 px title line to 96 px.
  Keep counts, severities, suggested calls and scores (40, 64, 53). Name the
  lint or token scale, show advisory alternatives as options, and list finish
  blockers first within a severity. Configured errors remain errors.
  The external start message shrank by 795 bytes in all three cases.
  These are controlled tool replays. They measure information supplied and
  engine output, not model taste or free-form generation success.
* In a file with eleven display samples and sixteen body labels, the body style
  was absent. Frequency now determines inclusion before size. Ties still favor
  larger examples. Show omitted counts and the sampled subtree ID. Restricted
  grants now select the relevant readable subtree even if listed second.
* The existing 8 px default for a new grid with no gaps and square packing
  remains overridable and covered by conversion tests. A direct grid gap edit
  left 8 px in both tracks even with 13 requested. A token set to 21 left 13.
  A fixed gap in a stack retained space-between at x=160 instead of x=49.
  Direct settings and markup now share numeric gap semantics. Bind the track
  fields, with explicit axis choices winning in either order. Reject automatic
  distribution on grids at its source. The existing document fields and
  history format suffice. In Chrome, both grid gap fields followed one variable,
  a literal override detached one axis, and undo and redo restored the exact
  relationships. Testing the review evidence across layout switches.

### Stack conversion and paint order

* The old inferred median gap could move rows by hundreds of pixels. A bare conversion
  now preserves physical geometry or declines atomically, including fractional and
  negative gaps, padding, local alignment and stacking. Explicit reflow remains available.
  The transaction checks solved boxes against its rollback log. No second solve or public
  operation format change. Private proposal dependencies keep stale layout inputs from
  applying after rebase and restore. Ambiguous overlapping paint bounds can conservatively
  refuse a conversion. Use an explicit layout or separate the affected groups.
* Visual traversal now preserves reverse stacking across Skia, hits, SVG and contrast.
  Logical children, layout, keyboard traversal and generated DOM order stay intact.
  Hidden and empty masked contents skip shaping and decoding. Native grids with split
  parents retain an export warning. SwiftUI and Compose were inspected but not executed.
  Pointer masks use geometry without sampling per-pixel alpha.
* All 34 conversion cases and ten HTTP scripts passed. Add and remove kept PNG
  `de78f4ff8a53`. After a concurrent 4 px move, the recovered proposal remained
  blocked and the moved row survived the restart. The property suite keeps the
  explicit reflow history and separately requires exact geometry and undo or a clean
  refusal for arbitrary selections. Browser checks covered inspector stacking, pixels,
  Ctrl-click, mask selection, component SVG, undo and three generated HTML overlaps.
* On 900 pre-existing ordered rows inference added 4.9 ms to the median HTTP command
  versus an explicit gap and 9.2 ms to conflict checks. Shuffled rows added 18.9 and
  10.0 ms respectively. The old and new whole-command debug CPU medians over 900
  shuffled creations were 161 and 133 ms. A 160-row run was about 3 ms slower. With
  32 consecutive masks, 21 paired snapshots fell from 51.8 to 24.8 ms with identical
  PNGs, one active mask stayed at 22.9 ms. Indexed drop targeting on 100k nodes fell
  from 60.6 to 0.042 ms in a synthetic benchmark.

### Placement, resize and spacing · checkpoint

* Automatic placement and frame presets use measured paint bounds where permitted.
  Explicit positions remain authored. A later collision can hold an acceptance. External
  calls now return each changed ID once. The 180-child case shrank from 362 entries to
  181. The 437 document and command checks, 25 external cases and 170 Chromium checks
  passed in isolation. A new font rescan case exposed a stale reservation on an otherwise
  clear placement. Revalidate on the original operation before considering this complete.
* Resizing compiles manual constraint intent into ordinary transactions for live replay,
  review and undo. Direct and markup footer, device and wrapped-caption PNGs match. The
  34 focused tests, eight undo properties, 75 nested cases, 225 pin examples, nine cold
  reviews and four real SyncClient reconnects passed. A new 900-child responsive copy
  uses 901 operations, down from exceeding the unchanged 2,000 limit above 666 children.
  Six paired debug samples under load took 128 → 87 ms on 601 layers directly and
  47 → 68 ms via markup, which now updates 601 layers instead of the incorrect 301.
  Local drag previews retain the last measured wrapped text height until settlement.
* Nine grid cases covered direct, update, markup and token forms. The six evidence
  probes now find the active gaps, including grid row and column spacing, and omit
  inactive fields. The 323 command checks and 79 Chromium auto-layout checks passed.
  Independent review found two further issues. Non-wrapped automatic spacing can still
  use a dormant token as a minimum. Numeric cross-gap editing can retain distribution
  and grid commands still allow incompatible alignment options. Test the solver on a
  historical file, plus command, outline and actual browser round trips.
* Forty-six conversion cases include mask ordering, repeated inference and directionally
  transformed effects. Three rapid Chromium review decisions required a preview fix.
  Full workspace Clippy passed before the outcome changes. Rebuild layout and renderer
  WASM and repeat the integrated suites after the remaining edits.
* New independent font probes found stale evidence after a partial crop, a fallback
  font replacement, an unreadable default flowing into new text, and unused text
  bases and hidden layers entering the style digest. Reproduce and close each.
  Run repeated briefs on a quiet machine before interpreting timing differences.

### Reference files, defaults and approval history · integration

* The first cross-agent Checkout test lost the earlier proposal summary after
  adding an approved decision. Compare effective decisions in approval order,
  including scope and conflict state, before sorting for the current question.
  Append-only approvals allow the existing short public summaries. Private
  messages and native handles still require an exact match. A new conflict,
  edit, grant change, working note, personal choice or revised brief interrupts
  continuity. Rechecked the two-agent checkout and 23 session and guidance cases.
  The continuation keys live only through admission and history selection.
* Direct and markup text creation leaked a private file default into page and
  selection grants through the authored text and completion details. Both now
  take the same permitted default as discovery. Replayed both paths at all three
  scopes with installed and missing aliases. Only the file-wide run inherited
  the default. Explicit families and stored settings survived throughout.
* The style sample counted six unused base fonts and ten hidden labels ahead of
  the six actual rich labels. Four external replays now report their effective
  14/700 style once per visible label and retain the distinct 16/400 control.
  The sample skips hidden subtrees and invisible paints. The new shared traversal
  skips whitespace ranges. On 4,096 alternating spans with supplementary Unicode
  characters, a local debug probe took 2.59 s slicing from the start versus
  3.24 ms advancing through the string. Type scale and contrast use the same path.
* A non-wrapping 100 px row with two 40 px items and a stored 40 px minimum
  placed the second at 80. Editing the inactive token moved it to 92. Feeding
  the solver its existing automatic gap keeps it at 60 in six states, preserves
  the dormant binding and reactivates it when switched to Start. Wrapped rows
  keep their minimum. Editor layout WASM went from 12/16 to 16/16 cases.
  The published layout module measured 276,389 bytes gzip and 214,027 Brotli.
* The existing derivation stamp advanced to 2. No format change. The 12 historical
  files retained all 3,050 nodes with the fixture fonts installed. With host
  substitutes 53 boxes changed in the reference file, with no authored value
  changes. The second normalization was a no-op. First import and serialization
  across all 12 went from 1.02 to 1.79 s with fonts on this debug build.
* The generator contained five duplicate stroke attributes and relied on
  38 implicit pins. Preserve the effective strokes, spell out the pins and
  use one grid gap. The registry owns nested instance overrides on their
  outermost instance. A combined property and layout patch now matches two
  separate edits byte for byte. Exact regeneration, reset and undo passed.

### Placement after font changes and restoring components

* A late font change could invalidate a clear automatic slot if a later edit
  resized the object or a neighbor. On a changed font catalog, replay the
  preceding inputs with fresh text before testing a reservation. Keep authored
  coordinates. Real intervening collisions still block acceptance.
* A create, delete and restore sequence reused IDs and attached the final
  reservation to the first creation. Review separately rejected live IDs
  released by the earlier deletion. Only the surviving creation owns the slot.
  Only a checked deletion frees its subtree IDs. Selecting a new descendant
  retains the destructive decision on its replacement ancestor. Ordinary
  document checks still run under the file lock. No new persisted fields.
* Fifteen lifecycle replays gave 12 cold approvals with exact undo and redo,
  two conflicts and a refusal to restore outside the grant. Fifteen font
  replays gave 11 cold approvals and four protected overlaps. Repeated six
  lifecycle cases with the override edits. In the combined probe a replacement
  face took the main and peer from 312 to 132 px. The overridden instance
  went from 67.20 to 51.61 px and retained its own label. Preview and committed
  PNGs, layer IDs and redo matched. All 67 editor review tests, 32 placement
  tests and the strict document check passed.
* Four interleaved debug samples with 120 instances measured 2.62 → 2.20 ms
  on the control read. With a replacement font and a later explicit resize,
  replay took 178 → 277 ms for 120 instances and 112 → 123 ms for one. Revisit
  if font changes during a run are common. Ordinary reads avoid that replay.

### Grid, wrap and fractional outlines · integrated

* Destination layout determines which fields are valid. Keep dormant settings and
  bindings in storage while exposing only the active settings in reapplicable
  markup. Rejected six incompatible edits and restored a wrapped stack through
  grid and back with an identical PNG. An 8 px cross gap now puts the second row
  at y = 28 via commands and markup. Binding it to 12 and 17 px puts that row at
  32 and 37. Explicit distribution keeps y = 100 with a minimum gap.
* Patching the row gap previously erased the column token and both fractional
  axes, moving child four from (106, 66) to (0, 81). It now moves to (106, 63.5).
  An absent field preserves existing tracks. Clearing the array or setting the
  markup axis to `none` restores implicit tracks, including historical grids.
  Dragging a track merges remote edits to the other axis. The original drag
  overwrote a concurrent 14 px row gap.
* Preserve authored track and gap precision. Compare echoed geometry to the
  exact printed value. An absolute tolerance once moved ±47.125 to ±47.13 and
  swallowed deliberate edits of 0.001. The six fractional replays and 11 ordinary
  replays now report no change. The deliberate edits all applied.
* The isolated server and Chrome runs covered 29 native states, 128 WASM preview
  boxes and 98 browser checks. Passed 352 command, 540 web and eight spacing tests.
  A 180-column grid produced 320 bytes of lint feedback, down from 4,505, and the
  fix retained distribution. Alternating four-child debug edits took 3.45–3.95 ms
  before and 3.51–4.22 ms after. With 64 children median changes ranged from
  −0.49 to +0.45 ms amid concurrent builds.
* Free-positioned siblings have a separate cost. With 180 aligned layers,
  individual fix payloads repeated 16,110 IDs. At 1,440 layers the editor got
  9,614,369 bytes. Some suggestions exposed siblings outside the grant. Investigate
  independent compact fixes, scope filtering and stale membership checks.

### Component change ownership and partial review

* A create could be accepted with neither its component nor its label. A copied
  child's 0.5 opacity could be approved while the document retained 1.0. A
  rejected legacy opacity could even return with a later name approval. The
  review planner now uses the authoring inputs and component dependency evidence.
  Preserve independently editable current overrides. Show the actual value and
  group the necessary source, instance and property writes for legacy commands
  and wired properties. Refuse incomplete decisions in both directions.
* In the legacy path, prefer the saved path. Only use current membership to
  establish a required joint decision when the old snapshot has no links.
  The original owner cannot be reconstructed when both sources are gone.
  Grouping covers writes from the same command. No new operation or journal format.
* External calls, scoped stdio MCP, saved previews and deliberate restarts covered
  ordinary properties, wired text, independent sizing tokens, partial rejection,
  stale sources and synthetic legacy data. Thirteen follow-up Chrome flows
  passed, including exact undo and redo. All 39 draft and 80 relevant web tests
  passed. On paired debug runs with 128 instances the median conflict read went
  from 51.63 to 56.42 ms for old proposals and from 52.20 to 53.06 ms for current
  proposals. Legacy replies included 2,465 additional bytes for 256 links.
  Paired samples varied under load. Treat these as local costs.

### Conditional spacing edits and review

* A recommendation of 11 → 12 px ended at 6 or 24 px after a reference
  moved or the parent doubled in scale. A short translation could also move a
  newly locked or reparented layer. A negative token caused an 8 px overlap.
  Recommendations now use `node.setStackGaps` for any tail length. Recheck
  the stack, absolute gap and inverse basis. Move each sibling once per batch.
  A singular basis or exclusively negative scale can yield observations without
  an offered edit. Authored overlap and explicit translations remain available.
* The review dependency is the checked suffix, its reference, direction,
  inverse, locks, positions and extents. Linked properties share a decision.
  `variable.bind` with `asMinimum` retains the distribution on a wrapped axis.
  Minimum fixes include the expected layout and the current token value.
  An inherited mode change had changed an unbound alias from 11 to 18 and
  still accepted. Check its resolution at the actual target on replay.
* The 14 concurrent changes held. Two parent translations preserved 12 px.
  Of 32 minimum changes, 28 held and four independent edits passed.
  Repeated alias, split, concurrent lock and two-restart tests against the
  integrated server, including an inherited mode change preserving 11 px.
  89 focused Rust tests, 76 web tests and type checking passed. Across 1,440
  rows the editor returned 926,433 versus 9,614,369 bytes. The agent reply
  fell from 710,334 to 16,777 bytes. At 720 rows checking 718 links cost
  ~7 ms each in staging and preflight, and 5,651 extra preflight bytes
  (paired debug medians, shared host).
* One combined operation remains under investigation. Wrapping two consecutive
  corrections can assign a transform to both wrapper and spacing decisions.
  Check full, partial and restarted review before closing this stage.

## 4 · Outcome evidence

The six row cases reproduced in Suggest. Seven out of ten Apply cases automatically
accepted wrong layouts, including a later edit and a promise declared before creation.
A language-only work item cannot prove its own interpretation of the request.

* The shared track_work tool accepts an optional check. Use explicit IDs in order,
  or children to measure each named parent separately in document order. Compare the
  first edge or text baseline, signed consecutive gaps and optional count. Use the
  same solved page-space layout boxes after transforms and reflow as Doc::world_bounds.
  [CSSOM View](https://www.w3.org/TR/cssom-view-1/#dom-element-getboundingclientrect)
  and [Figma’s bounding boxes](https://developers.figma.com/docs/plugins/api/FrameNode/#absoluteboundingbox)
  informed the geometry choice. Effects and aesthetic judgments remain outside it.
* The first external replay held all seven incorrect submissions and refused each
  external acceptance attempt. The correct, repaired and intentionally staggered
  controls applied. All ten PNGs matched the baseline byte for byte. Eight additional
  geometry probes included nested translations, fractions, wrapping and alternative
  densities. A single shared-source edit fixed both linked lists and left the 5 px
  instance override intact. Switching variants replaced children. Missing old links,
  mismatched new links and parent checks all held the draft until correction.
* Explicit IDs for 600 rows took 4,821 request bytes against 161 for one parent and
  a count. Six debug samples per form gave 9.55 and 7.70 ms median HTTP time.
  Remeasuring unrelated work nearly doubled 16 edits to a neighboring layer, from
  116 to 215 ms. Inspecting the changed layers and their ancestors first brought the
  two forms to 135 and 156 ms against a 156 ms control on a busy machine. Final
  completion always remeasures. Neither path asks a model to evaluate the numbers.
* Tests cover repair in the same response, unreadable links, selected edits, opacity,
  nested clips, transforms, count mismatches, first baselines and partial replays.
  Meeting a clip at a single edge now counts as invisible. A 39-difference result
  includes four examples and the full count. Prose-only work records remain
  unverified at the item level. There is no inference of equal spacing from prose.
* The 40 MCP cases and 198 AI unit tests passed. A new Chromium case caught the
  final single-property acceptance dropping its measurements. If a pick matches
  the entire staged operation list, keep the measurements and the original decision
  key. True subsets and stale approvals invalidate the evidence. Reran the external
  suite with six scope cases, warm and cold decisions, partial rejection and revert.
  In Chrome two named discrepancies stayed visible on acceptance and undo restored
  the previous positions. Pending independent review and the full server gate.

### Layout review and correction

* Independent replay showed a count-only update discarding the checked gaps
  and alignment. Merge supplied fields, validate the combined declaration
  and retain the previous one on error. The real MCP process held the bad
  and count-only submissions, refused external acceptance and applied the
  corrected geometry. Matching prose on two work IDs no longer marks both open.
* All 13 native PNG row probes agreed with the resulting decisions. A group
  needs drawn content inside its box, including nested clipping. A mask is
  insufficient. Visible text, strokes and a painted child each passed. This
  is a paint and bounds check. Occlusion and contrast need separate evidence.
  Replayed the ten submissions, geometry, grant boundaries, component
  and variant changes, review, reconnect and actual Chrome acceptance and undo.
* A rejected declaration with a uniquely correctable field or duplicate ID
  previously blocked even an exact successful retry. Keep the failed step.
  Only credit its correction on the final verified draft, with the same
  work ID, targets and values. An in-app finish in the same response could
  seal the proposal before the model saw the error. Allow one corrective
  turn. An exact repair in that response takes no extra turn. Changing the
  alignment, skipping the check or leaving the geometry wrong still holds.
  All 28 focused AI tests passed. The active-run policy narrowing case
  was subsequently covered by the grant checks in section 1.

### Subpixel clipping · renderer experiment

The reference screen release check found 101 overflow warnings. On a separate
transparent export of each layer, all 101 had a pixel at 1× beyond the 0.5 px
tolerance. At 4×, 16 exceeded it. A prototype using the shaped glyph outlines
reported exactly those 16. The [SkFont implementation](https://raw.githubusercontent.com/google/skia/main/src/core/SkFont.cpp)
uses glyph strike rectangles for bulk bounds. [SkPath](https://api.skia.org/classSkPath.html)
also exposes the curve extrema. Keep bitmap fallback and the existing tolerance.
Repeated outlines are measured once per font within a paragraph. The native
text tests pass, including a regression for both a fractional overhang and a
cut display letter. The two reference-file CLI tests, including 16 unchanged
goldens, and 27 command and import checks passed. The static marquee wraps, the
project metadata and contact text fit, the rail is legible, and plain heading
groups allow optical overhang. All 2,133 text strings survived. Pinned-font
ds-check retains only the documented Code 13 cut. Across all goldens the sole
new differences were a single pixel in each of two S03 modes. The worst existing
fraction remains 0.015741% under the 0.2% gate. Recheck with the final renderer.

Four paired local samples with only the renderer optimized, 1,401 labels
and 13 forced layouts each, cost a median 2.61 → 2.86 CPU seconds, about
14 additional microseconds per label. Peak RSS was about 102 MiB on both
paths. A shortcut keeping only candidate edges disagreed with the full path
on 215 labels and was discarded. The current per-paragraph cache agreed
with uncached outlines to 0.01 px on all 1,401. Measure warm and mixed-script
workloads before calling the cost settled.

### Which glyphs an image actually checks

* Changing the lower line's font changed a whole image from `ca8513585b7e`
  to `211579b64737`. Its upper crop stayed `49aa2f4c9bbf`. The old label-wide
  record let an upper or 30 px lower crop clear the whole stale result.
  Conversely a run that only saw the unchanged upper line was held.
* Inspect painted clusters using transformed UTF-8 source positions, paragraph
  and marker. Retain compact intervals and gaps only for observations. A new
  crop intersects pending ranges with its gaps. Resolve the script-specific
  fallback choices against the actual Skia typeface and shaping variations.
  Retaining every fallback on every paragraph made unaffected aliases appear
  stale and cost memory even without a snapshot. Discarded that prototype.
* All six lower-line cases now match the changed pixels. All four fallback
  replacements that changed Arabic, Bengali, Devanagari and Thai are held.
  Three additional changed cases and three unaffected primary aliases all
  agree with PNG comparisons. A subsequent full image cleared the holds.
  One more regression emerged in independent review. A 6 × 6 white crop
  entirely inside a 120 px O equalled a blank crop (`f5e9a91cc50798`) but
  cleared a stale whole glyph. This was a separate coverage failure.
* Four alternating local trials ran eight forced layouts each, only the renderer
  optimized. Median cold costs for integer strike bounds, precise outlines and
  outlines with scoped evidence were 60.91, 72.12 and 72.12 ms for 1,401 labels.
  Warm medians were 0.645, 0.670 and 0.680 ms, peak RSS around 102 MiB. For
  280 mixed-script labels cold medians were 63.24, 72.26 and 72.61 ms, warm
  0.150, 0.155 and 0.140 ms, peak RSS around 108 MiB. Geometry matched on
  both precise builds. These costs exclude provider time.

* Use the device clip. [SkCanvas](https://api.skia.org/classSkCanvas.html)
  expands its local clip bounds for antialiasing. Only a partial cut on
  multiple sides or a transformed edge needs an
  [outline intersection](https://api.skia.org/SkPathOps_8h.html).
  A crop inside the O, a painted 6 × 6 fragment and its top half all hold
  for review. A fresh full view clears the hold. Rechecking an originally
  partial view suffices for that view. Missing bitmap outlines fall back
  to the strike rectangle. Geometry cannot prove visibility through every
  mask, occluder or effect.
* A single cluster start missed a split ligature after a font changed.
  Seven of 20 one-sided inspections incorrectly passed. Store source
  extents up to the next logical boundary and the paragraph's actual last
  line end. Four initial fonts, fi and ffi plus three controls including
  combining marks, now hold all 20 single crops and allow all 20 paired
  crops in external Apply. A native test checks both orders. Fourteen
  snapshot and completion tests and five isolated font tests passed.
* All 450 pairs of full and cropped PNGs were identical across these two
  evidence changes, with 120 labels on each board. Over 30 warmed pairs per
  combination the median paired local call difference was −0.44 to +0.39 ms
  on whole boards and −0.07 to +1.02 ms for crops. The initial prototype
  intersected every clipped outline. That added up to 4.58 ms on cropped
  Arabic. Skipping intersections where an aligned tight box has only one
  side cut retains an opposite extremum and reduces the cost. These are
  debug-server observations under variable load.

### Image capacity and revisiting evidence

* On a 1600 × 1600 board the old tool sent the identical 15,339-byte
  PNG four times, exceeding the 4,000,000 pixel budget by 194,304.
  It refused the next look, the affordable detail and the corrected
  overview. A 532.02-unit edge also produced 1025 pixels after rounding.
* Resolve export and crop bounds before making marks or fetching images.
  Size the surface with the same f32 transform as the renderer. Reject
  overdraw before allocation and find the largest affordable scale by
  searching positive float representations. Five real retries, including
  fractional and thin views, matched the promised dimensions exactly.
  A last pixel cannot certify an entire checkout screen.
* The same live grant, run, base and staged revision, root, crop, padding,
  effective scale, marks, background, profile and resources can refer to
  the earlier image. Retain references for the eight latest deliveries
  only. Reopen used originals through the checked reader. No PNG cache or
  additional model turn. An explicit resend renders and charges again.
  The original failure now applies with three PNGs including the correction,
  2,121,728 pixels. Text references, including after exhaustion, still count
  as ordinary calls. A mid-batch grant change withheld three of three tested
  batches and excluded their PNGs from recorded usage. No provider costs
  were estimated.
* A new attempt can recover a size refusal by inspecting that region on
  the final draft. A sibling crop, different marks, later edit without
  recapture, collapsed spatial axis or reference after a requested resend
  cannot close it. In the first implementation a valid reference at the
  suggested scale falsely needed another million pixels. Independent
  review caught this and a missing-original failure that survived
  restoring the original bytes. Both retries now recover. Losing an
  inspected original before Apply held the proposal. Losing an unrelated
  original did not. Real stdio MCP delivered references and resends,
  refreshed after a rename and refused a read outside the grant.
* In paired local debug trials, median whole-board repeat latency fell
  67.49 → 2.81 ms, 20,748 → 468 JSON bytes over 12 pairs. An earlier
  build still took 46 ms on a 96 × 64 crop in a 1,440-layer draft because
  it serialized every op on every call. Compute the same digest once in
  Draft and invalidate on authored and derived appends. Repeated small
  crops took 64.38 → 2.62 ms in 24 paired requests, first call 64.33 →
  47.43 ms in six. Same PNGs. Other builds ran at the same time.
* Numbered marks hid digits of three sizes completely. Both marked PNGs
  hashed to `90e281562dd5` while plain PNGs changed. A mark touching
  a previously unobstructed label’s ink bounds now prevents that view
  clearing a stale font. A clear control still passes. This conservative
  check may ask for an unmarked view near a rotated letter. The same
  evidence now drives completion, outlines, font lookup and snapshots,
  including after an unrelated edit or an intervening node read.
* The remaining gates for this stage passed. 23 targeted library cases
  and six isolated font tests cover the native model loop and direct
  dispatch. Three server library tests and all 30 external integration
  tests passed. The last integration case distinguishes corruption from
  deletion. Clippy passed for doc, render, ai and server including tests.
  The standalone dispatch fallback also rejects changed bytes and absent
  storage. Raw renderer callers that deliberately request no images
  retain their established behavior. The [protocol](../api/local-server-api.md#snapshot-results)
  describes the optional image and explicit resend.

### Arrowhead replay before the rule

Both the original and corrected 1,600 × 2,112 synthetic diagram score
100/100. The plain crops show two missing tips, then two clearly readable
ones. The third arrow reads correctly throughout. Removing only the
upward arrow while retaining its round shaft ends gives a 2× crop delta
of 263 → 112,527 RGB units. Removing the round ends too would inflate
the first measurement to 6,723. A 63-layer replay took median 67.37 ms
for the overview, 12.32 ms with context and 3.72 ms using a page slice
(36 samples each, local debug server, other builds active). Context used
89,040 pixels against 794,624. The tiny slice was evaluated on a temporary
document to compare measurements. Do not insert helper layers in user work.

For 55 synthetic scenes rendered at three scales, an endpoint-only test
hit 10 of 22 visible controls. A conservative offline full-head proof
caught 15 of the 17 missing heads, none of the controls and none of 16
ambiguous cases. It missed a constant gradient and a masked-out target.
These are development fixtures and one reviewer's labels. Verify the
implementation on independent cases as well. Compare [SVG markers](https://www.w3.org/TR/SVG2/painting.html#Markers),
[compositing](https://www.w3.org/TR/compositing-1/#porterduffcompositingoperators_srcover)
and the scope of [non-text contrast](https://www.w3.org/WAI/WCAG22/Understanding/non-text-contrast.html).

### A partial decision can retain a discarded fix

* Accept an orange panel. Restart. Reject a change that hid a visible
  connector, either explicitly by layer or as the remaining proposal.
  Both paths ended as applied and showed the residual verification,
  including a Delete action for the visible connector. The independent
  replay and both new Rust regressions failed before this fix.
* Invalidate the discarded proposal, gate and work evidence together,
  including on an older proposal without a work receipt. Share the
  acceptance check with journal recovery. A wholly rejected proposal
  retains its own history. Recheck a remaining proposal off the document
  lock as before. A failed rejection still restores the checkpoint.
* All 41 targeted review, persistence and run tests passed. Six external
  review histories covered two restarts, both rejection paths, the other
  order of acceptance and an intervening edit. Remaining proposals kept
  their own report. The applied receipts dropped residual findings and
  never claimed verification of the subset. The accepted canvas pixels
  did not change on rejection. Undo restored the earlier document.

### Endpoint visibility · in review

* Share cap placement and actual vertex indices with the renderer.
  Compute incident segments in one pass. After the extraction 482
  corresponding native PNGs were byte-identical. The new structural
  warning uses cap paths, the open stroke radius, ancestor clips, masks
  and ordered paint. The same spatial buckets support contrast and
  indexing cap footprints. No extra image or model call. No automatic
  position or color change.
* The original flow reports two new warnings on 2:4 and 2:5. 2:6 is
  unchanged. Finish holds once, an intentional resubmission stays in
  review. At 16 px further back the board passes. In 55 development
  cases all 17 missing heads were found and none of 38 controls were
  flagged. In 39 separately labeled boards the initial 9/13 improved
  to 12/13 after checking group opacity, the top fill and frame borders.
  Zero alerts on the other 26 boards. Two had visible replacement cues.
  Two flush covers are still unverified. They hid every pixel at 1× and
  2× but the seam exposed a pixel at 1.125×, 1.2× and 1.375×.
* Deleting a highlight originally skipped immediate feedback. Carry over
  the old container. The write, explicit lint and review now agree on 13
  edits including removal, clipping, paint order and one wing. Public
  evidence matched for eight pairs of restricted views on different
  boards. Wider read scopes saw the expected distinctions.
* Further probes showed four Apply misses after moving text, effects or
  strokes, or clipping overflowing children. The linter had already
  measured those screens, but a post-filter discarded relevant findings
  outside changed fill boxes. Compare the reports on the same affected
  screens instead. The four replays now require review. The single-view
  changed-layer API retains area filtering for its callers.
* A double-ended line could pass resubmission when the failed end was
  removed but the other was still clear. Track that end independently
  through refusal and recheck. Of eight live Apply histories, the two
  corrected ends passed. Removing one or both, changing just the start,
  fading, flipping and retaining the defect all held for review.

### Export isolation and paint order

* A white frame stroke over a blue child caused a false warning. A blue
  stroke over a white child allowed an invisible end to pass. A border
  outranks its subtree in paint order. Account for its inner edge, per-side
  weights and transform. Abstain on partial and dashed edges. An offset
  shadow can put a mark back inside a clip or mask.
* Moving a private screen, enabling a sibling mask or changing an enclosing
  section changed the verdict on byte-identical exports. Index each screen
  under its own export root in world space. All 52 authored variations now
  agree between local or file access, write feedback, lint and review.
  The 55 development and 39 independent cases retained their results.
  418 paired native images remained identical.
* A page connector sees all screens. Editing a screen lost the warning in
  immediate feedback and led to eight automatic approvals. Include page
  connectors in the affected set, pruning screen subtrees. Expose that
  evidence only with page access. The 18 edit replays on pages, in sections
  and in frames agree across all three checks. A clipped row still needs
  its own ink test.
* Exact equality can warn. A color rounded to four decimals left the PNG
  unchanged. Extremely thin or faded strokes changed at most two pixels by
  a single level. None of those edits now confirms a repair. Require
  contrast at 8-bit precision at the project's line threshold and no group
  fade for automatic confirmation. A near match alone produces no warning.

### Layout and correction holdouts · reproduced

* Five sets of three clipped rows matched the blank 90 × 96 control byte
  for byte. Geometry passed all five. One received a separate text warning.
  Four auto-applied. Include a rectangular stroke, ellipse corner, circle
  stroke, right-aligned text and disjoint mask in the acceptance tests.
* A partial retry could use a changed target list or gap to clear an error.
  A correct retry followed by an unchanged count update lost credit.
  Also check a source-only write grant with readable repeated instances.

### Reassessing visual verification · 17 December

The provisional paint walker is a baseline. Freeze the
[composition experiment](2026-12-17-composition-evidence.md) before
reviewing the new independent cases. The full lint run passed 145 tests.
That does not settle rendered correctness.
