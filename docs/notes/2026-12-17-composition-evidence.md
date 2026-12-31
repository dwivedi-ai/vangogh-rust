# Composition evidence · experiment and release criteria

17 December. Preregistered before seeing the independently authored screens,
labels or predictions. The repeated geometric connector cases, 55 development
screens, 39 earlier holdouts, 35 small row cases and all subsequent variations
of those are development data. The new blind suites have separate authors.
They render with pinned pre-change servers, examine the brief and actual
output, and freeze both before scoring. Keep uncertain or substituted cases
in the data. Never tune to new labels and then call the rerun independent.

## What is being tested

* Layout boxes establish counts, relationships in supplied order, alignments
  and distances in page space. A blank row can satisfy every equation.
* Isolated paint establishes that a layer can draw in the region. It ignores
  unrelated foreground paint and cannot certify contrast. Current development
  prototype passed the 35 small row cases. One stress probe exposed a test
  harness bug. The requested image scale exceeded the tool's 1024 px side
  limit. Use the emitted bounds and scale, or test the native export directly.
* For contribution, compare the same rendered region with and without exactly
  one draw. Retain layout, transforms, clips, masks, stroke caps, effects,
  text shaping, sibling order and pixel alignment. Never edit the document.
  Color and alpha deltas can demonstrate a change at the measured scale.
  The intended direction, usefulness of a cue, wording and the whole brief
  still need inspection. No marginal change could mean a replacement cue.
* Use an isolated screen as the root for a screen export, page paint order
  for page connectors. A restricted run's inspection may only use the
  authorized view. Never infer a hidden sibling from a diagnostic. Handle
  unavailable pixels, work limits and insufficient contrast explicitly.

## Frozen decision criteria

* For each independent set, publish the number of targets, per-screen
  coverage, visible, missing, intentional and ambiguous counts, decisive
  results, unresolved results, false approvals, false alarms and misses.
  Count abstentions against end-to-end recall on known defects. Do not hide
  partial overlap or low-legibility cases inside a clean pass rate.
* A warning allowed to refuse Finish needs zero false alarms on clear and
  intentional controls and at least 90% recall on unequivocally missing
  tips. An uncertain signal can be advisory. No confirmed repair of an
  invisible tip, removed tip, unchanged image or replacement by an
  unmeasured end. Include repeated and insufficient-evidence submissions.
* Zero layout passes for demonstrably blank measured subjects. At least
  90% coverage on clearly painted and geometrically correct subjects.
  Preserve all intentional stagger, spacing and count controls. Distinguish
  an incomplete observation from measured disagreement. Keep concrete
  differences available when another group is uncertain.
* Compare sampled paths with actual whole native renders at 1× and 2×,
  including crops near edges, masks and typography. Check local regions
  against the browser engine. Any divergence affecting a decision is a
  blocker for that class of claim. Check grant narrowing, cold replay,
  stale inputs, undo and explicit approval. Never spend agent image or
  model budgets to perform these checks.
* Profile paired optimized builds. Report wall time, median and p95,
  high-water RSS, input and output bytes, workload and reproduction.
  Target under 10 ms additional median per 64-row check, 20 ms for 100
  endpoints, 150 ms for the 1,000-endpoint stress lint. Bound both memory
  and work. No rendering in the no-target path. Existing repository
  budgets and quality gates continue to apply.

## Alternatives

An object-ID buffer cannot establish same-color loss or replacement cues.
An analytical paint walker has to replicate the renderer's blend, path,
mask, filter and text behavior. Evaluate direct raster comparisons first.
Skia already applies the [canvas transform and clip](https://skia.org/docs/user/api/skcanvas_overview/)
and [blend operations](https://skia.org/docs/user/api/skblendmode_overview/).
A [recorded picture](https://api.skia.org/classSkPictureRecorder.html) can
avoid repeated traversal, but still needs a way to omit exactly the
relevant drawing operation. Require a measured need before introducing
a display-list cache.
