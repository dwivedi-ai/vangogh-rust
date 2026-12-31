# Phase 4 · Requested outcomes and rendered evidence

Working record for assignment 3 of the engineering transfer
and Phase 4 of the next-session queue. The frozen
[criteria](2026-12-17-composition-evidence.md) govern every claim here. Phases 1–3 were
committed as `fa8b478` before any Phase 4 change.

Scripts, pinned binaries and raw outputs are in `~/.cache/vangogh-phase4/` (`scripts/`,
`bin/SHA256SUMS`, `baseline/`, `final/`). The archive was extracted there with
`git archive visual-verification-2026-12-17 …`; the branch was not checked out or merged.
The [criteria summary](#criteria-summary) maps each frozen criterion to its evidence.
[Decisions after Phase 4](#decisions-after-phase-4) records what the owner decided on these results
and what changed; where it supersedes a passage below, that passage says so.

## Baseline (pinned pre-change builds, before any change)

Pinned binaries are the Phase 3 builds of the committed tree (built 13:50–14:00; after them
only a CLI test and generated TypeScript changed). Same scripts and fixtures as the final run.

**Six row cases** (`rows6.py`; HTTP Suggest and Apply, real stdio MCP Apply). Three
declaration forms: prose only (the audit's original), a parent check, explicit row IDs.

| Form | Correct draft | Five wrong drafts (21, 28, 24 gap, 28+24, 9 gap) |
| --- | --- | --- |
| Parent check / row IDs | Passed, applied | Failed with the exact difference, held (Partial) on every path |
| Prose only | 100/100, Checked, applied | 100/100, run state Checked, item Unverified, **applied** in Apply |

**Measured-row presence** (`rowmatrix.py`; the archive's 35 witness cases, the 7 harness
boards, plus 8 composition variations). `InkProbe` held every blank archive case and all five
blank boards. It passed 7 rows the final image does not show: a row painted in the backdrop
colour, a row covered by a later sibling in the row, and five rows under a later opaque layer.
All 7 auto-applied. Isolated paint cannot establish final composition.

**Connector fixtures** (archive scripts, unchanged). Matrix: lint warned on 17/17 missing,
0/22 visible, 0/16 judgment. Offline proof 15/17. Holdouts 12/13 missing, 0/16 visible,
0/2 replacements, 0/6 partial, 0/2 unused. Gate: the rule refused Finish for `flipped` and
`kept`; `near`, `removed`, `no-ends`, `unknown`, `new-start` went to review; `different` and
`corrected` applied. These reproduce the archive's recorded numbers. All are development data.

**Timing and memory** (`bench.py`, pinned release server, 15 repeats × 3 blocks, warm):

| Workload | Median | p95 | Server high-water |
| --- | ---: | ---: | ---: |
| 64-row check: box / frame / text / mask | 0.27 / 0.65 / 0.61 / 1.32 ms | 0.34 / 0.91 / 1.01 / 1.50 ms | 84–92 MiB |
| 360-row check: box / frame / text / mask | 0.41 / 2.25 / 3.10 / 5.59 ms | 0.51 / 2.45 / 3.40 / 5.99 ms | 86–111 MiB |
| Lint, 100 lines: 0 / 100 arrowheads | 0.47 / 0.55 ms | 0.54 / 0.75 ms | 85–86 MiB |
| Lint, 1,000 lines: 0 / 1,000 arrowheads | 2.15 / 2.97 ms | 2.67 / 4.70 ms | 99–104 MiB |

Request bytes: 178 in / 972 out per row check; 46 in / 11.5 KB out per lint.

## C · The provisional endpoint rule is advisory (done)

*Superseded by [decision 3](#decisions-after-phase-4): the rule is now feedback for the author
only, whatever its configured severity.*

No frozen independent evaluation of `structure/hidden-arrowhead` existed, so it could not meet
the blocking criteria. It is removed from `FINISH_BLOCKING_WARNINGS`
(`crates/vangogh-ai/src/agent.rs`): it still reports in write feedback, lint and the review's
verification, but no longer refuses Finish or holds an automatic apply. A project that raises
the rule to `error` keeps the old behaviour, including positive evidence for a repair.

Evidence: `tests/arrows.rs` asserts the advisory default (reported, not refused, applies) and
keeps the seven repair cases under an `error` override; 221 `vangogh-ai` library tests pass.
`advisory.py` on the rebuilt debug server: HTTP Suggest, HTTP Apply and real MCP report the
warning and are not refused (Apply applies with the warning listed); the pinned build refuses
all three.

## A · Requested outcomes

**Presence is final composition.** A measured subject now counts only if it visibly adds to
the image its export shows. `vangogh-render/src/composition.rs` renders the same region of
the subject's export root twice, the second time with exactly that layer left out
(`Scene::leaves_out(Draw)`), and counts pixels whose colour changes by at least the CIE76
just-noticeable difference (2.3). The root is the reader's view, else the screen the subject
is exported with, else its page in paint order. A page's own colour is the backdrop. An
uncoloured page has none the engine knows (exports keep alpha, the editor canvas follows the
theme), so a change counts when it is noticeable over white or over black. Masks, layers inside
a mask, boolean operands (they shape other paint and never show their own), images that cannot
be loaded and unreadable layers abstain. A restricted reader composes the widest part of the
export it may read. `InkProbe` (isolated paint) is deleted.
The result reads "adds no visible pixels" or "cannot render to confirm" (Unverified, never
Passed).

**Images are part of what a row shows.** The first version measured with no image source, so
any image paint reaching a subject made the item Unverified (found by the boundary audit). The
work items and `decide_scoped` now measure with the run's own images, `RunConfig::images()`:
its blob store through the host's checked reader, plus images carried with the file, the same
source a snapshot reads. Reading them spends no snapshot budget. The server passes them when it
decides a run and when it checks an external client's partial accept. The CLI and evals pass
the run's images too. `decide()` without images is kept for callers that have none (tests,
recovery) and says that image-backed subjects stay Unverified there. Test
`rows_with_images_are_measured_with_the_runs_images`: three image rows pass and apply when the
blob is in the store, and stay Unverified with "an unloaded image" when it is not. With
`NoImages` restored in the measurement the loaded case fails, as before the fix. The server
measures off the async runtime (`spawn_blocking`), when it decides a run and when it checks an
external partial accept, since that renders and may read image files; neither holds a document
lock.

Row matrix, debug server: **1 of 50 disagree** with the 1× reference, against 7 before. All
seven occluded and backdrop-colour rows that `InkProbe` passed are now held. The one
disagreement is `self/near-color`: a `#FEFEFE` row on white changes 4,800 pixels by one 8-bit
level (ΔE ≈ 0.4). The reference counts any changed pixel. This is the ambiguous case recorded
in the baseline, not a miss.

**Edits composed with linked rows remeasure them.** `WorkItems::after_edit` remeasured an item
only for edits to its targets, their ancestors or descendants. A later sibling covering the
rows, or a changed overlapping layer, left a stale result, so a `finish` in the same response
was not refused for repair. Relevance now also includes any edit under the same composition
root (`vangogh_render::composition_root`, the root `Composition` uses), including edits inside
a screen for rows composed on the page around it. Tests
`an_edit_composed_with_linked_rows_remeasures_them` and
`an_edit_inside_a_screen_remeasures_rows_drawn_over_it` fail on the old predicates and pass now.
An unrelated layer on the same page leaves a screen's rows alone.

**Over HTTP and MCP** (`composed.py`, post-change debug server, rows in a list frame of a
screen; HTTP Suggest, HTTP Apply, real stdio MCP Apply):

| Case | First measurement | Finish (Suggest / Apply / MCP) |
| --- | --- | --- |
| Painted rows (control) | Passed | Checked / applied / applied |
| One row in the backdrop colour | Unverified, "adds no visible pixels" | held on all three |
| Rows covered by a later toast in the same screen | Passed, then reopened by the edit | held on all three, Unverified |
| A later edit outside the screen (control) | Passed, not reopened | Checked / applied / applied |

**Independent layout set C.** A subagent that never saw the checks, their code or any output
built and labelled 15 product screens (settings, dashboard, gallery, share sheet, table, kanban,
dark player, editorial, form, document, timeline, product grid, fitness, calendar, component
sheet) with 44 measured groups and 218 subjects from the brief and the actual renders: 189
clearly painted, 19 blank (white on white, own-colour text, 2/255 near-white, covered by a bar, a
sheet or a menu, opacity 0, clipped, masked, scrolled out, empty frames), 10 ambiguous. 30
groups have correct geometry, 14 are wrong by 1 px, 8 px, a gap on every pair, a missing or an
extra item. Six controls: staggered and tilted polaroids (count only), a wrapped chip row,
staggered boxes with a gap and no alignment, unevenly spaced dots with alignment and no gap, two
neighbouring toolbar clusters with gaps 4 and 8. Labels were hashed on arrival, the driver
(`rowsc.py`, HTTP runs API, post-change debug server) wrote the host's verdicts, and they were
hashed before scoring (`indep/rows-c/*.sha256`, `SCORES.md`).

| Criterion (frozen) | Set C |
| --- | --- |
| Groups with a blank subject that pass (must be 0) | **0 / 15**: 13 Unverified "adds no visible pixels", 2 Failed on geometry with the unseen subject noted |
| Subject named as not visible | 14 labelled blank, 1 labelled ambiguous (a 6/255 skeleton) and 0 painted |
| Clearly painted, correct groups that pass (≥ 90 %) | **15 / 15** groups, 69 / 69 subjects |
| Controls preserved | **6 / 6** |
| Wrong geometry, all painted: false approvals | **0 / 10**: every one Failed with the exact difference (count, gap, top, centreY, left) |
| Screens with a scored group | 15 / 15 |
| Ambiguous groups (reported, not scored) | 3 passed, 1 failed on geometry |

Set C has no instances (markup cannot place one in a fresh file; main components stand in) and
rotated containers appear only in a count-only control. Same shared-model blind spot as B.

**Configured severity decides blocking.** `verify::needs_repair` held any finding of a rule in
`FINISH_BLOCKING_WARNINGS` whatever its severity, so a project that lowered
`structure/text-overflow` to info still had Finish refused. Only warnings of those rules block
now. Test `configured_severity_decides_whether_a_warning_holds_finish` covers default, warning,
error, info and off.

**Missing evidence never repairs.** `a_refused_end_is_discharged_only_by_evidence` (endpoint
rule raised to error) holds for review after: deleting the line, moving only the other end,
a line with its own shadow (neither geometry nor the render can isolate its head), an unchanged
resubmission, and a view narrowed away from the line. A repair measured before the view
narrowed stays evidence, and so does a translucent repair the render shows (see B). All pass on
the existing `Rechecks` design (only `passed_part` discharges an end). In the seven repair
cases, a faded or nearly matching tip is now still reported hidden, not merely unproven.
Over HTTP Suggest, HTTP Apply and real stdio MCP Apply (`repair.py`, rule raised to error in
the project's lint config), a hidden head refuses the first Finish in every case. Recolouring
the covering box then applies (Checked). Deleting the line, or replacing it with a line whose
head cannot be judged (its own shadow), leaves the run held for a person (Unverified).
Server test `a_vanished_endpoint_finding_needs_a_person_after_restart_and_in_part`: after the
line is deleted the finding has vanished without evidence, and an agent's accept of the whole
run or of one layer is refused (403 policy), before and after a server restart. Severity
overrides, including info and off, are covered by `configured_severity_decides_whether_a_warning_holds_finish`.

**Layout variations.** Intentional stagger, instances with overrides, 20 and 360 rows were
already covered. `a_wrapped_row_is_measured_where_the_layout_places_it` adds wrapping and a
state change: narrowing a wrap container reflows the linked row and column, and the edit's
result reports both with exact differences.

**Six row cases, post-change debug server.** Unchanged from the baseline for every form: a
declared check (parent or IDs) fails all five wrong drafts with exact differences and holds
them on HTTP Suggest, HTTP Apply and MCP; the correct draft applies. Prose-only declarations
still give 100/100, run state Checked, item "Unverified · No measurable check specified", and
apply in Apply mode (refused since [decision 1](#decisions-after-phase-4)). The host cannot measure prose without a model call (checks must not spend
the agent's budget), and the audit's prescription was the measurable `check`, which the tool
description asks for. Whether an unmeasured linked outcome may auto-apply is a product policy
decision for the owner.

**Cost.** First paired release run (`bench.py`, pre vs post, 15 repeats × 3 alternating blocks):
the 64-row box check took 190 ms against 1.2 ms. The time scaled with changed pixels (box
4,800 px per row 190 ms, framed 1,728 px 72 ms, text 24 ms): every changed pixel was converted
to Lab four times. Failed experiment, recorded. The comparison now decides an opaque pair with
one colour difference, decodes sRGB with a 256-entry table, and reuses the verdict across runs
of identical pixel pairs. Second paired run:

| Rows | Box | Frame | Text | Mask (median ms, pre → post; p95 post) |
| ---: | --- | --- | --- | --- |
| 64 | 0.29 → 2.44 (4.10) | 0.64 → 2.31 (2.45) | 0.70 → 4.30 (4.63) | 1.81 → 3.22 (3.53) |
| 360 | 0.66 → 40.5 (43.3) | 2.38 → 40.3 (41.1) | 2.61 → 52.6 (54.4) | 6.44 → 49.7 (52.9) |

At 64 rows the check adds 1.4–3.6 ms, under the 10 ms target. High-water memory and request
bytes are unchanged. At 360 rows each subject's two renders walked every layer of its root, so
the cost grew with subjects × layers. Rendering the root once over all subjects would force a
lower sample scale for tall groups and lose thin strokes. Instead a `Composition` now records,
once per root, where each of the root's layers can paint, and a sample draws only those that
reach it (a mask always draws). Evidence is identical on every development and independent
connector end, and samples still equal the region renderer's pixels. Final paired numbers are
under "Final performance".

## B · Visual evidence for arrowheads

**Reproduction.** The archive's fixtures reproduce on the pinned builds (baseline above): the
paint walker found 17/17 and 12/13 missing tips on development data but abstains on anything it
cannot model exactly (partial covers, gradients, blends, fades, rotation, clipping by rotated
frames). These are development data only.

**Evidence.** `Composition::cap(id, vertex)` renders the cap's area of its export root with and
without that one cap (`Draw::Cap`; the shaft and every other paint stay). The head's footprint
is the pixels where the line drawn alone, with an opaque stroke at full strength, gains at least
half coverage from the cap; visible pixels are footprint pixels whose composed colour changes
noticeably (the same ΔE test as A). It is `None` for a cap the export does not draw (hidden, a
mask, inside a mask, a boolean operand), for unloaded images and for a layer with effects (its
shadow or blur is made from the whole layer). A sample draws the root's layers whose paint can
reach it, with room for miter joins; a root with effects or a boolean operation draws all of
them. `LintProvider` loads no images, so an end composed with an image paint is not judged. The lint rule asks the
host through `Provider::caps` (vangogh-lint stays independent of the renderer;
`vangogh-ai::lint::LintProvider` implements it with `vangogh-render`).

**Shipped rule** (`structure/hidden-arrowhead`, advisory warning). Geometry first: the walker
still proves a head shown (drawn last over one opaque contrasting paint) or hidden (exact
opaque cover, identical colour, a disjoint clip or mask, a frame border), with the layer to
inspect. Only the ends it cannot judge are rendered: hidden when under a fifth of the head's
pixels change at 1× and at 2× (2× only for ends 1× did not show); no evidence, no finding.
Connectors their export does not draw (hidden or fully transparent up to the export root) are
not judged. Rendered findings read "does not show in the rendered design: N% of its pixels
visibly change … unless it is hidden on purpose". A shown end is `passed_part` evidence for
repair; a `None` end is not. Tests: `geometry_first_then_the_rendered_composition`,
`a_connector_that_is_not_drawn_is_not_judged` (lint), `an_end_cap_shows_what_the_composition_leaves_of_it`
(render), the repair tests in `vangogh-ai/src/tests/arrows.rs`.

**Failed experiments** (recorded, not used):
1. Samples on an RGBA8888 surface differed from the region renderer in 20 pixels (Skia takes a
   different blending path); samples now use the export's native N32 surface and match exactly.
2. Skia antialiasing depends on the raster and clip size: a cut ellipse, a rotated rect, a path
   or a line differs from the whole export by up to ~51 levels on edge pixels. Paired renders
   share one device, so the comparison is internally consistent; contained shapes and text match.
3. On development data the only region/whole decision flip was a line with its own white
   shadow (region 0.33, whole 0.14 at 1×). Cap evidence now abstains on layers with effects.
   This and the threshold were fixed before either independent set was delivered (rule
   re-freezes 1–2 in `~/.cache/vangogh-phase4/indep/rule.md`).

**Independent sets.** Two subagents that never saw the detector, its code or its outputs wrote
and labelled scenes from the brief and the actual renders (pinned server, lint output hidden):
set A (diagrams: org charts, service maps, state machines, swimlanes, UML) and set B (product UI
and editorial: phones, toolbars, charts, maps, slides). Each: 15 screens, 40 labelled ends.
Uncertain cases are kept as ambiguous; both agents adjusted two scenes after their own first
renders (to realise the intended case, not against a detector) and kept every case. The 2×
render is capped at 1,024 px (snapshot limit), so wide scenes were judged at about 1.14×.
Labels, the frozen rule and every prediction file were hashed before scoring
(`indep/*.sha256`). One correction after the first scoring run: the walker's driver read layer
ids from an abridged write result (10 ends "missing layer"); it now looks layers up by exact
name. Only the walker's predictions were recomputed.

| | Set A | Set B |
| --- | --- | --- |
| Ends: visible / missing / intentional / ambiguous | 18 / 12 / 4 / 6 | 19 / 10 / 5 / 6 |
| Paint walker (old rule): recall · false alarms · false approvals | 3/12 · 0 · 9 | 3/10 · 1 (intentional) · 7 |
| Frozen composition rule: recall · false alarms · false approvals · abstain | 9/12 · 4 (all intentional) · 3 · 1 | 7/10 · 5 (all intentional) · 3 · 2 |
| Shipped rule: recall · false alarms · false approvals · unresolved | **9/12 (0.75) · 3 (intentional) · 3 · 2** | **7/10 (0.70) · 4 (intentional) · 3 · 3** |
| Shipped: decided by geometry / rendered / not drawn | 3 / 36 / 1 | 4 / 35 / 1 |
| Screens with a decisive end (composition and shipped) | 15/15 | 15/15 |
| False alarms on visible ends (every detector) | 0/18 | 0/19 |

The shipped rule's decisions equal the frozen composition rule's on every end except one per
set: a connector at opacity 0 (labelled intentional), which the rule has always skipped.
Ambiguous ends: all shown (set A); 5 shown, 1 not judged (set B).

**Misses** (the same six for composition and shipped). Four are faint heads at about 1.1:1
contrast (white on pale blue, a group at 6 % and 8 % opacity, a near-colour chip): their pixels
change by more than a just-noticeable difference (share 0.8–1.0), yet the labellers saw no
readable head. Two are slivers: 48 % and 26 %/15 % (1×/2×) of the head shows, reading as a
T-joint and a nub on a marker. A per-pixel share cannot express legibility; a contrast-based
legibility threshold is the next candidate and needs a new independent set to evaluate.

**Intentional heads.** Every head hidden on purpose (under a node, behind a pin or a custom
chevron, off the edge, under a spotlight ring) is reported: pixels cannot tell intent. Hence
the rule stays advisory and its message says so.

**Blocking criteria.** Not met: recall 0.75 and 0.70 (< 0.90) and 3–4 false alarms on
intentional controls (must be 0). The rule stays advisory (C). B closes on the advisory signal
with these numbers.

**Region versus whole export.** The same cap measurement over whole-screen renders through the
public `Scene` API (1× and 2×): every decided end inside the export agrees. Three ends differ
(set A one, set B two), all heads outside or cut at the export edge (x = 932 on a 900 px
screen, a curve bleeding off the corner, a clipped tilted strip): whole-screen renders crop
them away and give no evidence, the region sample finds nothing showing.

**After the independent code review** (fixes below, made after scoring): the rule's decisions
were recomputed with the same driver on sets A and B and on development data. All 40 + 40 + 93
decisions are identical, so the scores above stand (`FROZEN-SHIPPED-3`, `PREDICTIONS-SHIPPED-3`).

**Shared-model blind spot.** Author, labellers and reviewers are the same model family. Labels
reflect a model's reading of the renders; both sets put the missing/ambiguous line at about
1.1:1 contrast, which a human panel might draw elsewhere. The detector's threshold was not
tuned on these sets, and no human labels exist.

## Independent review and boundary audit

A read-only reviewer read the code (not these notes) and a separate audit checked the
agent-agnostic boundary. Each finding was checked against the code first; every fix has a test
that fails on the previous code.

| Finding | Resolution |
| --- | --- |
| Image paints made every image-backed row Unverified (`NoImages`) | Measure with the run's images (A, "Images are part of what a row shows") |
| A head stroked under 50 % alpha had no footprint and was never judged | Footprint drawn with an opaque stroke; `#1460CC66` shows, `#1460CC05` is reported hidden |
| A mask line, a line inside a mask group and a boolean operand were rendered and judged (a mask-group line counted as shown) | `cap()` and `layer()` abstain for layers that only shape others |
| Edits inside a screen did not remeasure rows composed on the page | Relevance: any edit inside the target's composition root |
| Nested read roots composed the inner one, ignoring a readable cover | The widest readable part of the export is the root |
| Culling by paint bounds dropped miter joins, a root's own shadow, a boolean's operands | Reach allows miter joins; roots with effects or boolean operations draw every layer |
| A sliver area could rasterise far beyond the sample budget | Scale also bounded by the long side |
| Two comments overstated the culling and a test's region overlapped its shadow caster | Reworded; the region now lies outside the caster |
| Images may be re-decoded per sample | Measured: 64 rows over a 2400×1600 photo take 20.2 ms (sRGB) and 37.2 ms (Display P3) with a per-composition cache, 19.6 and 37.4 ms without. No effect, so not kept |

Boundary audit: the core stays agent-agnostic. No agent names, adapter configuration or agent
behaviour were added to vangogh-render, vangogh-lint or vangogh-ai; the new `Provider::caps`
is a host observation like `painted_bounds`. The image finding above came from this audit.

Measuring outcomes renders, and since the image fix it may also read image files. The server
therefore now runs it on a blocking thread both when concluding a run and when checking an
external partial accept.

## Final performance

Paired optimized builds on this laptop (`bench.py`, `final/bench.csv`): the pinned pre-change
release server against the final release server, each workload on fresh disposable servers,
15 repeats × 3 alternating blocks, warm. Median and p95 in ms; HWM is the server's high-water
RSS. Request bytes are identical in both builds (178 in / 972 out per row check, 179 / 974 at
360 rows; 46 in / 11.5 KB out per lint). Workloads: rows are `track_work` with a parent check
(box, framed box, framed text, masked frame); lint runs over 100 or 1,000 lines with no
arrowhead (0), arrowheads geometry settles (100, 1000) and arrowheads over a gradient that
geometry cannot judge, all rendered (g100, g1000).

| Workload | Pre median (p95) | Post median (p95) | Added median | Target | HWM pre → post |
| --- | ---: | ---: | ---: | --- | --- |
| 64 rows: box | 0.36 (0.54) | 1.96 (3.07) | 1.6 | < 10 ms | 81 → 80 MiB |
| 64 rows: frame | 1.13 (1.24) | 2.23 (2.65) | 1.1 | < 10 ms | 83 → 82 MiB |
| 64 rows: text | 1.11 (1.44) | 3.43 (5.43) | 2.3 | < 10 ms | 92 → 92 MiB |
| 64 rows: mask | 1.66 (2.66) | 4.25 (4.60) | 2.6 | < 10 ms | 86 → 86 MiB |
| 360 rows: box / frame / text / mask | 0.60 / 2.93 / 3.60 / 11.9 | 9.40 / 8.57 / 18.2 / 15.4 | 3.5–14.6 | none set | 87–112 → 89–113 MiB |
| Lint 100 lines: 0 / 100 / g100 | 0.95 / 1.17 / 0.87 | 0.95 / 0.92 / 6.02 (6.78) | 0 / 0 / 5.2 | 20 ms per 100 endpoints | 79–85 → 79–88 MiB |
| Lint 1,000 lines: 0 / 1000 | 3.58 / 6.07 | 5.85 / 7.90 | noise (below) | no rendering | 96–99 → 93–98 MiB |
| Lint 1,000 lines: g1000 (stress) | 6.19 (10.4) | 67.0 (83.7) | 60.8 | 150 ms | 179 → 181 MiB |

**No-target path.** Lint with no arrowhead returns before any rendering (`heads.is_empty()`), and
geometry-settled ends are never rendered (`geometry_first_then_the_rendered_composition` asserts
no render request). Its timing is noisy on this machine in both builds: across six paired runs
the 0/1000 median ranged 2.4–9.1 ms (pre) and 2.5–11.2 ms (post), and a 40-repeat rerun of only
these cases (`final/bench-notarget.csv`) gave 9.13 ms pre and 2.86 ms post (four of the six runs
used intermediate builds with the same no-target path). The same holds for the 1000/1000 HWM
(94–112 MiB pre, 97–133 MiB post, median 101 MiB in both): allocator variance in a case that
renders nothing, not added work.

**Bounded work and memory.** A sample renders at most 262,144 pixels (`SAMPLE_PIXELS`, by area
and by long side) and draws only the root's layers that can reach it; renders happen per
measured subject or unresolved end and nothing is cached across checks. Rendered ends add about
60 µs each at the 1,000-end stress size (50 µs at 100) and 2–6 MiB high-water across runs.
Outcome measurement runs off the async runtime with no document lock held (A).

**Outside the defined bench.** Rows composed with a large image cost more: 64 rows over a
2400×1600 photo take about 20 ms (sRGB) and 37 ms (Display P3). Before the image fix these
returned Unverified at once. No budget covers this case; it is recorded as a follow-up, not
hidden. An earlier version of this note attributed the cost to image decoding per sample; the
cache experiment above refuted that, and the cause was measured afterwards
([decision 6](#decisions-after-phase-4)).

**Repository budgets.** `cargo run -p vangogh-bench --release -- --check`: every scenario within
budget (components 13.0 ms median of 16 ms, memory 149 of 200 MiB). The WASM engine grew by 965
bytes raw and shrank by 86 bytes gzipped. `scripts/bundle-size.sh` reports the engine and layout
within budget and both JS groups over (initial +14.4 %, lazy +5.8 % gzip), unchanged by this
work (no web code changed): the release blocker of Phase 6.

## Native and browser

The editor draws with the WASM build of the same renderer. Every independent screen (sets A, B
and C, 45 screens) was opened in the editor in headless Chrome at device scale 1 and 2, at 100 %
zoom on whole pixels, and the engine's pixels were read back (`browser/capture.mjs`, disposable
server and Vite). The native side renders the same markup whole through the public `Scene` API
(`browser_agree`). Each target's decision was then recomputed with the browser's pixels as the
final image (the counterfactual without the draw stays native): a cap shows at a share of 0.2,
a row subject with any noticeable pixel. Only pixels opaque in the native export are compared
(the editor draws its canvas behind transparent ones).

| Set | Targets (each scale) | Screen pixels not noticeably different, min · median (1× / 2×) | Cross-engine differences | Browser-paired divergences |
| --- | ---: | --- | ---: | ---: |
| A | 39 ends | 98.78 · 99.88 % / 99.39 · 99.96 % | 0 | 0 |
| B | 38 ends | 99.66 · 99.83 % / 99.85 · 99.91 % | 2 | 1 |
| C | 218 subjects | 99.57 · 99.95 % / 99.83 · 99.97 % | 3 | 0 |

Ends without a footprint (not drawn, or at opacity 0) are decided by neither engine and are not
counted. Captures and decisions are hashed (`browser/run.rdnp/CAPTURE.sha256`,
`browser/paired.*/PAIRED.sha256`).

The screens differ mostly in text antialiasing: the editor draws through the GPU, native exports
through the CPU raster, and glyph edges differ by up to ΔE 45. Five targets read differently
when the browser's pixels replace the native final image. Each was then measured in the browser
against its own counterfactual (`paired.mjs`: the same scene with the row at opacity 0, or the
line's end cap removed; natively that edit gives exactly the product's decision for each of
them). Four agree with native, with no changed pixel: the cross-engine difference was
neighbouring text. One is a real divergence: `arrow-heat` in `s13-dark-blend`, a `#52525B` head
in multiply blend on near-black, labelled missing. Natively its pixels change by ΔE 2.26 (not
shown, under 2.3); in the browser by 2.50 (shown, share 0.71 at 1×, 0.83 at 2×). The engines
differ by at most 0.77 ΔE on that head.

**The class this blocks.** A decision that rests only on pixels within 0.85 ΔE of the threshold
can depend on the engine. In the independent sets that is 3 of 295 targets at each scale, all
not shown natively: the head above, a second missing head (`arrow-billing`, ΔE 2.20 in both
engines, agrees) and the ambiguous 6/255 skeleton (2.11 in both, agrees). Under the frozen
criteria a near-threshold claim is therefore not established: a head reported hidden at that
contrast may show in the editor. The endpoint rule is advisory, so nothing blocks on it
([decision 2](#decisions-after-phase-4) acts on this class). Layout presence holds a
near-threshold subject as Unverified, the safe direction, and no clearly painted
subject in set C rests on near-threshold pixels. Fractional device scales (for example 1.5×)
were not captured.

## Phase 1–3 harness on the final build

`run_py.sh` on the final debug build (`final/harness-final/`, `CHROMIUM_PATH` set): every script
exits 0. Against the references, briefs (17 lines), mcp_review (10) and all 20 replays, including
the three browser replays, are identical once ports, IDs and timings are normalised. layout is
identical except 7 added lines from its `rows` function, which postdates the reference: the six
prose-only declarations in Suggest (each 100/100, Checked, awaiting review) and a wrong draft in
Apply, applied (the owner decision recorded in A). outcome, edits, partial, repeat, geometry and
review_check have no reference logs; they exit 0 and match the previous run on this tree line for
line. The restart (14 checks) and font parity (41) legs pass in the e2e session.

## Gates

All on the final tree, locally, one heavy job at a time (`final/gates/`):

| Gate | Result |
| --- | --- |
| `cargo fmt --all --check`, `scripts/check-crates.py` | Clean; 22 crates and the adapter boundary |
| Clippy `-D warnings`, per crate | 22 / 22 clean |
| `cargo test`, per crate | 2,168 passed, 0 failed, 14 ignored (all pre-existing: Chrome, profiling, adapter environment) |
| CI's `--ignored` groups: codegen fidelity and typecheck, adapter end to end | 5 and 2 passed |
| Contracts: `gen-contracts.sh --check --skip-tests` | Up to date |
| `pnpm -r typecheck`, `pnpm -r test` | Clean; 1,447 passed |
| WASM rebuilt; `bundle-size.sh` | Engine and layout within budget; both JS groups over, unchanged (Phase 6) |
| `vangogh-bench --release --check` | Every scenario within budget |
| e2e editor-verify, editor-review, editor-check, editor-skia | 14, 26, 30, 122 checks passed |
| Font parity and restart legs | 41 and 14 checks passed (WASM vs native 0.032 % of pixels > 8/255) |

## Criteria summary

Each frozen criterion ([composition evidence](2026-12-17-composition-evidence.md)) against what
was measured. "Met" means measured on frozen independent data or on the stated runs; nothing
here rests on unit tests alone.

| Criterion | Result | Evidence |
| --- | --- | --- |
| Per independent set: targets, coverage, visible/missing/intentional/ambiguous, decisive/unresolved, false approvals, false alarms, misses; abstentions against recall | Published | B table (sets A, B), set C table |
| A warning may refuse Finish only with zero false alarms on clear and intentional controls and ≥ 90 % recall | **Not met** (0.75 / 0.70 recall; 3 / 4 alarms on intentional heads), so `structure/hidden-arrowhead` stays advisory (author feedback only since decision 3) | B, C |
| No confirmed repair of an invisible, removed, unchanged or unmeasured end; repeated and insufficient-evidence submissions | Met at the time; since decision 3 the rule holds nothing, so there is no repair to confirm and that test was replaced | `a_refused_end_is_discharged_only_by_evidence`, `repair.py` (HTTP Suggest/Apply, MCP), server restart/partial test |
| Zero layout passes for demonstrably blank subjects | **Met**: 0 / 15 (set C), 0 of 7 baseline escapes | Set C, row matrix |
| ≥ 90 % coverage of clearly painted, correct subjects | **Met**: 15 / 15 groups, 69 / 69 subjects | Set C |
| Every stagger, spacing and count control preserved | **Met**: 6 / 6 | Set C, `a_wrapped_row_…` |
| Incomplete observation distinguished from disagreement; concrete differences kept | Met: Unverified (reason) vs Failed (differences) | Six row cases, set C |
| Sampled paths against whole native renders at 1× and 2× (edges, masks, text) | Met: every decided end inside the export agrees; samples equal the region renderer | B "Region versus whole export", render tests |
| Local regions against the browser engine; a divergence affecting a decision blocks that class | Measured: one divergence (a near-threshold multiply-blended head), so near-threshold claims (3 of 295 targets) are not established; the rule is advisory | "Native and browser" |
| Grant narrowing, cold replay, stale inputs, undo, explicit approval | Met | Restricted-reader test, narrowed-view repair case, replays, after_edit tests, restart leg, external accept tests |
| No agent image or model budget spent | Met: checks render on the host; image reads spend no snapshot budget | `rows_with_images_…` |
| < 10 ms added median per 64-row check; 20 ms / 100 endpoints; 150 ms / 1,000-endpoint lint | **Met**: +1.1 to +2.6 ms; +5.2 ms; 67 ms | "Final performance" |
| No rendering in the no-target path; bounded memory and work; off document locks | Met | "Final performance", `spawn_blocking` after the lock is released |
| Existing repository budgets and gates | Met, except the JS bundle budgets, over before this work (Phase 6) | "Gates" |

## Decisions after Phase 4

The owner decided seven points on these results (2026-12-17). Points 1–6 are implemented,
uncommitted, each verified natively (`vangogh-ai` tests), over HTTP (`vangogh-server`
integration) and over MCP (`vangogh-mcp` e2e). Point 7 reorders the queue.

**1. A declaration without a check is refused.** `track_work` with no measurable `check` is
refused at once with what to add (`{"count":3}`, `{"align":"left"}`, `{"gapY":8}`,
`{"children":true}`). It is not recorded, not auto-applied as Unverified, and never holds the run:
its attempt kind is `unmeasured`, which settles like a recovery. Tests:
`a_declaration_without_a_check_is_refused_with_what_to_add`, `…goes_back_to_the_agent_and_never_holds_the_run`
(native), `a_declaration_without_a_check_is_returned_and_never_holds_the_run` (MCP); a live probe
on a disposable server covered HTTP Suggest, HTTP Apply and MCP (`decision1/prose_refusal.json`).

**2. Near-threshold pixels are faint, not shown.** A pixel counts as clearly changed only at
ΔE ≥ 3.15: the 2.3 threshold plus 0.85, the measured native/browser difference (at most 0.77–0.84).
Between 1.45 and 3.15 it is faint; below, unseen. A row with no clear pixel but some faint ones
is "too faint" (Unverified, back to the agent); an arrowhead is faint when fewer than 20 % of its
footprint changes clearly but at least 20 % changes clearly or faintly. Geometry no longer
approves a head as shown: only pixels do. The rule was frozen before rescoring
(`indep/FROZEN-RULE-4.sha256`, `PREDICTIONS-RULE-4.sha256`) and nothing was tuned on the sets.

| Set | Measure | Before | After |
| --- | --- | --- | --- |
| A (40 ends) | recall · visible flagged · intentional flagged · false approvals | 9/12 · 0/18 · 3/4 · 3 | identical, 0 decisions changed |
| B (40 ends) | recall · visible flagged · intentional flagged · false approvals | 7/10 · 0/19 · 4/5 · 3 | 7/10 (5 hidden, 2 faint) · 0/19 · 4/5 · 3 |
| Development (94 ends) | recall · visible flagged | 30/30 · 0/38 | identical; 2 judgment ends hidden → faint |
| C (rows, HTTP) | blank passes · correct coverage · controls · wrong-geometry approvals | 0/15 · 15/15 (69/69) · 6/6 · 0/10 | identical; one reason "adds no visible pixels" → "too faint" (the 6/255 skeleton) |

Set B's two changes are the engine-sensitive heads (`arrow-heat`: 0 clear, 56 of 62 faint at 1×;
`arrow-billing`: 0 clear, 37 of 41 faint), both labelled missing and both still reported. On the
596 native/browser target-scales every natively shown target also shows in the browser; the three
engine-sensitive targets of "Native and browser" are now faint. Release timing of the extra
rendering (heads geometry used to approve) is pending, measured with the milestone gates.

**3. Hidden arrowheads are feedback for the author only.** `vangogh_lint::AUTHOR_FEEDBACK`
lists `structure/hidden-arrowhead`. Its findings reach the agent in write feedback and
`run_lint`, with "If it is hidden on purpose, leave it", at any configured severity. They never
refuse Finish (`needs_repair`, a write's `new_errors`), never enter the review's verification
(`Config::for_review`), the file's Design Check or the project's rule list. Part-level repair
evidence (`Sink::passed_part`, the endpoint in `CheckTarget`) had no other user and was removed.
The frozen predictions are unchanged by the edit (sets A, B and development re-predicted, every
verdict and reason identical). Tests: `a_hidden_arrowhead_is_feedback_for_the_author_only`,
`the_author_sees_whether_a_repaired_head_shows` (native), `a_hidden_arrowhead_reaches_only_the_author`
(HTTP, rule raised to error), `a_hidden_arrowhead_is_feedback_for_the_agent_only` (MCP).

**4. A person is asked only when evidence is missing.** The composition now says why it has no
pixels (`Unavailable`): a layer that only shapes others (a mask or boolean operand) is the
agent's to fix; an image that did not load, a layer the run cannot read, or a region that could
not be drawn is missing evidence. Such a deliverable's result is `unseen`, which never holds
Finish; the run ends Unverified with one sentence such as "Look at Hero: an image there did not
load, so vanGogh could not check that it shows." Everything the agent can act on (failed
geometry, too faint, no visible pixels, unlinked or deleted targets, an unmet standing
requirement) refuses Finish every time, on every path (the finish tool itself, so native, HTTP
and MCP agree), until it is met or listed in `remaining`. Before, native runs refused once and
external runs never, so these reached the person. Tests:
`finish_waits_only_for_what_the_agent_can_settle`, `rows_with_images_are_measured_with_the_runs_images`
(unseen image), `narrowing_a_failure_cannot_finish_until_the_standing_requirement_is_settled`
(native), `finish_waits_for_an_unmet_deliverable_and_then_applies` (HTTP),
`layout_promises_measure_the_last_draft_and_keep_failures_open` (MCP), render tests for each
`Unavailable` cause.

The other paths that reached a person, each routed by who can settle it:

| Path | Before | Now | Tests (native · HTTP · MCP) |
| --- | --- | --- | --- |
| Lint error resubmitted unchanged | Refused once, then passed to review | Refused every time until fixed or listed in `remaining` with why; only that hand-over reaches a person (Partial) | `finish_is_checked_against_the_whole_draft_until_fixed_or_handed_over` · `finish_is_checked_like_the_in_app_ai`, `only_repairing_the_flagged_layer_resolves_a_refused_finish` · `finish_returns_what_the_agent_can_settle_and_nothing_else` |
| Refused declaration never made again | Native finish refused only in the same response; external runs never | Every finish refused until it is declared again as intended and holds, or listed in `remaining` | `a_rejected_declaration_holds_finish_until_it_is_made_again`, `declaration_changes_cannot_discharge_failures_and_equivalent_restatements_keep_credit` · same MCP test |
| Failed read (missing id, bad argument, refused project read) | Unresolved: the run waited for a person, even in Apply | Attempt kind `read`, settled: a read that failed changes nothing, like a read never made, and the result is verified on its own | `a_failed_read_needs_nobody_and_a_failed_edit_needs_its_retry` · `a_failed_read_leaves_the_result_to_its_own_verification` (reverses Phase 3's `a_different_read_does_not_replace_missing_evidence`) · same MCP test |
| Failed edit without a confirmed retry | Unresolved, person | Unchanged. Only an exact corrected retry is confirmed. Whether another route reached the same intent is a judgement only a person can make. Refusing Finish would add a turn and still reach the person | `a_failed_read_needs_nobody_and_a_failed_edit_needs_its_retry` |
| Missing font | Person | Unchanged: the font file is absent, so only a person can install it or approve a substitute (the brief's family is kept) | `missing_fonts_preserve_the_brief_and_are_reported_once_per_layer_through_review` |
| Snapshot budget exhausted | Person | Unchanged: a resource limit, not the agent's to settle | — |

Evidence for the read change: in the 13–16 December record, 11 of 77 failed steps were invalid
or missing read targets ([visual verification](2026-12-16-visual-verification.md)); each held its
run. A probe on the current tree (a failed `get_node`, then a correct edit) ended Unverified
before and Checked after.

A refused finish (`WorkOpen`) is recovered only when the final, checked submission hands
nothing over in `remaining`: handing work over is not a recovery. The harness rerun found the
gap (a refusal over a declaration never made again showed as recovered once handed over); the
test `a_rejected_declaration_holds_finish_until_it_is_made_again` now pins it.

**5. The receipt is one line.** Deliverables that passed fold into one line such as "Checked: 3
layers, 8 px gaps, left-aligned, all visible", details collapsed, in the disclosure row of
Atelier's C-01 study (Chat · Decision, evidence and receipt) that the design check already uses.
Still-open work and "Look at …" sentences stay in view. No new styles.

**6. Image-row cost, measured.** Release build, 64 rows over a 2400×1600 photo, seven runs each
(`image-cause.txt`; driver `scripts/examples/image_cause.rs`):

| Variant | sRGB | Display P3 |
| --- | ---: | ---: |
| No image (solid fill) | 3.5 ms | 3.6–4.0 ms |
| Shipped: a new image source per check | 25–26 ms | 50–54 ms |
| One image object kept across checks | 15.6–17.8 ms | 17.1–17.9 ms |

Each check calls `image()` 128 times (two renders per row), but Skia decodes a lazy image, and
converts it to the document's colour space, once per image object. The cost is therefore one
decode per check (about 10 ms; 33 ms with the P3 conversion), because `RunConfig::images` builds
a new `BlobDir` for every check, plus drawing the photo into 128 small renders (about 12 ms,
0.1 ms each). Per-sample decoding is ruled out. Keeping one image source per run would remove
the per-check decode; not done, as no budget covers this case. A trap for that change: handing
the renderer a predecoded raster is slower, not faster (265 ms sRGB, 13 s P3), because
`in_color_space` copies a raster image on every call. That variant exhausted the machine's
memory during the measurement.

### Phase 1–3 harness after the decisions

Same scripts on the current debug build (`decisions/harness*`), compared with the Phase 4 run
(`final/harness-final`) with ports, IDs and timings normalised. review_check is identical;
briefs and mcp_review differ only where decisions 3 and 4 say they should (the refusal now
points to `remaining`; an Unverified row whose cause the agent can fix is refused back instead
of held). Five scripts finish over work left unmet on purpose: their `finish` now does what a
correct agent does, handing the work over in `remaining` after a `not_finished` refusal. With
that, every final state matches the Phase 4 run except the intended changes: the added
refusals, `read` for a failed read, Partial where work is handed over, and decision 1 in
partial (prose-only declarations refused; the Apply run applies, Checked). layout's `rows`
function was not run: its six prose-only declarations are what decision 1 refuses, and its
Phase 4 lines show why (rows 1 or 8 px off and a 24 px gap reported Checked, one applied).

The 20 replay scripts are lost. They lived in `/tmp/vg-layout.7mBS1j/spacing/replay`, which the
reboot at 21:53 on 17 December cleared; their reference logs survive in the harness folder.
Their behaviour (spacing scales, roles, wrappers, metadata, cold starts) is not re-verified here
beyond the crate tests.

### Gates after the decisions

On the current tree, one heavy job at a time, each under a memory cap:

| Gate | Result |
| --- | --- |
| `cargo fmt --check`, `check-crates.py`, Clippy `-D warnings` (render, lint, ai, server, mcp) | Clean |
| `cargo test`, every crate | All pass (ai 232, server 281 + 4 + 37 + 1 + 224 + 6, mcp 7 + 20 + 24, and the other 17 as before) |
| CI's ignored tests (adapter end to end, codegen fidelity and typecheck) | 2, 4 and 1 pass |
| Contracts | Up to date |
| `pnpm -r typecheck`, `pnpm -r test` | Clean; 37 + 1,414 pass (+4: receipt and transcript) |
| e2e editor-verify, editor-review, editor-check, editor-ai | Pass. editor-verify now asserts that a failing deliverable is refused back before it is handed over, and that a checked run's receipt is one folded line that fits the chat |
| e2e editor-skia | Failed once (⌥-drag copy) in the full run, passed in both reruns; no canvas code changed |
| Font parity, restart legs | Pass |
| Receipt capture (`decisions/receipt-capture.mjs`, two external runs) | "Checked: 3 layers, 8 px gaps, left-aligned, all visible", folded; a damaged stored image gives "Look at 2:3: an image there did not load, so vanGogh could not check that it shows." and the run waits as Unverified |

The capture found a layout defect in the receipt: in the chat the folded line overflowed the
panel, and expanding it scrolled the whole message sideways. `.work-summary` is a grid whose
implicit `auto` column took the unwrapped line's full width; its column is now
`minmax(0, 1fr)`. The editor-verify guard fails without the fix and passes with it.

Not run here (release stage): `vangogh-bench --release --check` with the faint band's
rendering cost, and the WASM rebuild (the engine does not compile the changed composition code).
