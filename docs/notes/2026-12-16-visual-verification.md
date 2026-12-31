# vanGogh · Visual verification, recovery and live activity

Research and proposed experiments · 16 December 2026 · source at `ae84d37`

**Start with the question the agent needs answered.** A layout engine can tell whether three
baselines coincide. A renderer can show whether an arrowhead survives compositing. A designer
can judge whether the eye follows the intended path. Each answer has different evidence. Show
the designer which checks ran, where they ran and what remains uncertain.

## What the current harness sees

1. The [command path](../../crates/vangogh-ai/src/agent.rs) plans a write, checks access and
   references, then applies it to a private draft. The [write result](../../crates/vangogh-ai/src/check.rs)
   includes part of the resolved layout and the change in lint findings. This already saves a round trip.
2. On request, [get_snapshot](../../crates/vangogh-ai/src/tools.rs) returns a
   [native PNG](../../crates/vangogh-ai/src/snapshot.rs) of a draft layer. It can render a descendant
   inside its parent with padding, scale and optional numbered ID markers. The long edge caps at
   1,024 pixels. An isolated layer can omit its backdrop or siblings. The native image also cannot
   establish what the browser camera showed. [MCP](../../crates/vangogh-mcp/src/server.rs) and the
   [runtime adapters](../../crates/vangogh-adapters/src) transport the image to capable clients.
3. [Final verification](../../crates/vangogh-ai/src/verify.rs) checks the draft revision and lint
   changes. [Completion](../../crates/vangogh-ai/src/completion.rs) checks that tracked target IDs
   survive. The free text in `expected` has no evaluator. In the [row test](2026-12-16-harness-rule-audit.md#1-a-checked-result-can-miss-both-alignment-and-spacing),
   an edge displaced by 8 px and gaps of 8 and 24 px still earned 100/100 and “Checked”.

The diagram run requested six snapshots using only a layer ID. Two requests were for the same
unchanged heading. Across the project's 1,024 recorded snapshot attempts, every input contained
only `node`. The crop option landed late in this period. Older runs cannot establish whether agents
would use the current schema. Test offering a ready-to-use crop with a specific finding.

## Replay of an actual missed defect

I replayed the architecture diagram through the local server's external Suggest API in a disposable
workspace. I stopped after the central flow appeared, then applied the recorded connector correction.
These are intermediate drafts. The experiment used the native renderer and existing tool inputs,
without asking another model to grade the output. Both drafts scored **98/100 across 63 layers,
with zero lint errors and zero warnings**. Two blue arrowheads blended into the blue driver block.

**Measure what a mark contributes.** For each endpoint and revision, render the same enclosing
board twice, once as drawn and once with only that end cap suppressed. Restore the cap before
testing the next line. Keep the crop, scale, fonts and background identical. Here each image was
776 × 1,024. Sum the absolute differences of the 8-bit R, G and B channels across corresponding
pixels. The control arrow already pointed into a contrasting background.

| Connector | Original contribution | After correction | Observed change |
| --- | ---: | ---: | --- |
| Start worker | 372 | 6,648 | Downward point becomes distinct |
| Result by ID | 446 | 6,799 | Upward point becomes distinct |
| Tool call, visible control | 5,471 | 6,703 | Visible in both |

The two affected endpoints moved 16 design units out of the block. That distance belongs to this
example. The numbers measure pixel change, not perceived legibility. Size, antialiasing, opacity
and background affect them. Treat this as a promising diagnostic on one diagram. Avoid a global
pass threshold. A nearly invisible mark can still change pixels. A mark can also be visible and point
the wrong way.

**A close-up costs less here.** The original Result by ID crop used the board as root, the line as
`crop`, padding 42 and scale 2. The 212 × 436 image had 88% fewer pixels than the overview and
4.1× its linear detail. Those figures compare alternative images. Actual model billing, latency and
accuracy require separate measurement. Keep the overview for reading order and the surrounding flow.

## What other systems contribute

| Primary source | Useful mechanism | Application to vanGogh |
| --- | --- | --- |
| [tldraw canvas agent](https://github.com/tldraw/tldraw/blob/main/templates/agent/README.md) and [spatial context](https://tldraw.dev/blog/harnessing-the-agents) | One view plus simplified nearby shapes and distant clusters | Pair a crop with nearby layer IDs, measured bounds and a compact map of the rest. Let the agent's inspection view move independently of the user's camera. |
| [Figma MCP workflow](https://developers.figma.com/docs/figma-mcp-server/add-custom-rules/) | Design context plus a screenshot of the relevant variant, followed by comparison to the result | Preserve styles, bindings and component identity alongside the visual reference. Check the actual state and size requested. |
| [Playwright MCP](https://github.com/microsoft/playwright-mcp) and [visual comparisons](https://playwright.dev/docs/test-snapshots) | Structured accessibility reads for interaction, stable renders for baseline comparisons | Use the scene graph inside the editor. For a working prototype or generated UI, exercise the real browser and assert behavior. Compare pixels only where appearance should be preserved. |
| [Chromatic TurboSnap](https://www.chromatic.com/docs/turbosnap/) | Trace affected tests through dependencies | Start with existing changed areas. Include linked instances, fonts, wrapping, clips and overlapping siblings. Expand coverage when dependencies are uncertain. |
| [ScreenSpot-Pro](https://arxiv.org/abs/2504.07981) and [RegionFocus](https://arxiv.org/abs/2505.00684) | A smaller search region helps agents locate targets in high-resolution interfaces | Use known layer geometry to select detail directly. These results address localization. Aesthetic judgment needs its own evaluation. |
| [Anthropic's design harness experiments](https://www.anthropic.com/research/harness-design-long-running-apps) | A separate evaluator navigated the result with explicit criteria. The author sometimes preferred earlier iterations. | Trial an independent review for ambiguous, consequential work. Keep the best revision available. Avoid a compulsory critique loop or one designer's taste embedded in the core. |
| [Design2Code](https://aclanthology.org/2025.naacl-long.199/) | Fine-grained measures alongside human judgments | Evaluate correctness and design quality separately. Compare variants blind against the brief. |

## Recommended engineering order

### 1. Prove the request and explain a failed call

Extend existing `track_work` and write checks with optional, typed relationships for directly measurable
requests. Use resolved geometry in one coordinate space. For “align these rows and use 8 px gaps”,
report “Row 2 starts 8 px too far right. The second gap is 24 px. Expected 8 px.” Attach target IDs,
the source of the requirement, actual measurements and revision. The agent chooses how to correct
the cause. Keep intentional indents and stylistic judgments outside automatic failure rules.
Where a request has no evaluator, show the limit of coverage. Never infer that an omitted requirement passed.

The [UI](../../apps/web/src/editor/ai/RunMessages.tsx) renders every failed attempt in red, including
in a collapsed completed run. A green operation means that operation succeeded. A red one can mean
invalid input, unavailable evidence or a correctly functioning quality check.

In one local project, 13–16 December IST, 223 distinct runs across three files recorded 4,282 steps.
77 steps returned `ok=false` across 48 runs. All 48 eventually reached Applied. That status alone
cannot establish recovery. All 77 came through the external path, which does not establish model identity.
The originally linked session recorded zero failed steps over six runs and 262 steps. Four of those
runs stopped early on time or call limits. Early termination is a separate signal.

| Cause in the recorded steps | Count | Response |
| --- | ---: | --- |
| Write or command rejected | 31 | 27 markup calls and four property, mode or import calls. Return a precise diagnostic. |
| Cumulative snapshot pixel allowance exhausted | 26 | Report the remaining allowance and available alternatives before rendering. |
| Invalid or missing read target | 11 | Refresh permitted references in the current revision. Preserve scope. |
| Finish held for quality findings | 9 | Surface the actual issues. Five were followed immediately by another finish. Recheck outcomes. |

#### Compiler diagnostics and recovery

**First release.** Make valid shorthand legal and make ambiguous errors precise. Keep one execution
path. [Clang](https://clang.llvm.org/docs/InternalsManual.html#fix-it-hints) attaches edits to source
ranges. [Rust](https://rustc-dev-guide.rust-lang.org/diagnostics.html) distinguishes mechanically
applicable changes from suggestions that need judgment. Apply that distinction at the point where
vanGogh already knows what a value means.

| Recorded issue | Smallest useful change |
| --- | --- |
| Five rejected edits used bare keywords | Accept exact keywords for the appropriate attribute at a complete token boundary. Give them the same representation as the quoted form. |
| Four malformed vector paths | All four contained an incomplete coordinate pair after a relative line command. Report the command, missing coordinate and offending segment. Preserve the author's geometry until the agent supplies the correction. |
| Four duplicate layer IDs in markup | Keep the first source position in the [existing duplicate check](../../crates/vangogh-commands/src/markup.rs). Point to both uses. Merging conflicting edits requires judgment. |

One 50,442-character payload succeeded after changing only `gap=auto` to `gap="auto"`. A second
29,966-character payload succeeded after quoting four instances of `w=hug`. Those two retries are
confirmed. Other rejected edits may still have unrelated errors.

I tested the current server in an isolated Suggest run. Bare `w=hug`, `w=fill`, `gap=auto`,
`maxW=none` and a combined case failed. Their quoted counterparts all succeeded. Five negative
controls covering a misspelled size, broken vector, unmatched tag, wrong layer kind and duplicate
target failed with an unchanged draft outline. Retain those controls and test identical planned
operations for equivalent spellings from identical starting state.

- The [parser](../../crates/vangogh-commands/src/markup/parser.rs) rejects these words before
  [typed attributes](../../crates/vangogh-commands/src/markup/attrs.rs) and
  [layout](../../crates/vangogh-commands/src/markup/layout.rs) see them. Share their existing keyword
  definitions. Preserve numeric and boolean precedence. Leave free text, IDs, bindings, quoted
  strings and escapes untouched. Avoid global substitutions and separate agent-specific grammars.
- Keep the existing error code and readable message. Where a repair needs a location, preserve
  the parser's original UTF-8 byte range alongside its human-readable line and column. The
  [path parser](../../crates/vangogh-geometry/src/path.rs) indexes the decoded path. Map back to
  source only when exact. Test Unicode and escapes. Report independent errors together where
  parsing can safely continue. Never stage a partial result.
- **Defer a replacement API.** Measure remaining repeated payload bytes, repair turns, failure
  rate and successful-call latency after the grammar change. If large retries still dominate,
  [internal](../../crates/vangogh-ai/src/agent.rs) and [external](../../crates/vangogh-server/src/external.rs)
  runs already retain failed step inputs. Allow the agent to replace an exact span of its own failed
  step within the same active run. Check the original text and draft revision. Revalidate the whole
  command with current permissions and stage once. Avoid another payload store or a retry service.

The [existing dry run](../../crates/vangogh-commands/src/lib.rs) alone cannot validate all host
permissions. A second mandatory validation call duplicates work. A schema can constrain the outer
request but still accept an invalid string inside it, a [documented limitation of structured outputs](https://openai.com/index/introducing-structured-outputs-in-the-api/).
Use [tool error analysis](https://www.anthropic.com/engineering/writing-tools-for-agents) to prioritize
the failures that persist after these changes.

Link a retry to its failed call and verify the same intended result. Summarize confirmed repairs as
**Recovered** and preserve raw attempts in details. Keep limits, unresolved failures and review
requests distinct. The [finish gate](../../crates/vangogh-ai/src/agent.rs) intentionally allows
resubmission for human review. A resubmission alone proves nothing about the defect.

### 2. Give the agent the smallest sufficient visual evidence

- After an edit, use existing layout and changed-area checks first. Check connector direction,
  clearance and occlusion against nearby geometry. For text, inspect the resolved face, glyph
  coverage, line breaks and clipping. Include the before and after extents of moved or deleted layers.
- For a suspicious endpoint, render a small, fixed region with context and an unmarked comparison.
  Suppress paint only on a scratch render after layout. If bounds change or unrelated content moves,
  discard the comparison. A zero difference needs a geometry-derived target because no changed pixels
  can locate it. Check at the intended viewing scale too. A zoomed image can hide poor legibility at 1×.
- Return a concise finding and offer the relevant image, nearby IDs and overview. Send images when
  they help the agent decide. Avoid forcing every agent to call another model or inspect every layer.
  Use a fresh overview after composition changes. Verify the delivered export or browser separately
  where fonts, viewport, scaling or interaction matter.
- Estimate size before rendering. The [default limits](../../crates/vangogh-ai/src/agent.rs) are
  eight images and four million cumulative pixels, checked before the next request. Show both
  balances and effective resolution. Offer an affordable crop or scale. Keep requested full views
  available under the configured policy. Separate renderer work, transmitted images and billed inputs.
- Start with exact reuse within an authorized run and revision. Include root, crop, bounds, scale,
  marks, renderer settings, background, font and asset versions. Recheck access on retrieval. Resend
  an image if context was lost. Only reuse across revisions once dependency invalidation is tested.
  Rerun affected checks on the final draft. Mark stale, missing or inconclusive evidence explicitly.

### 3. Show where work is happening

The [current overlay](../../apps/web/src/editor/canvas/SuggestionOverlay.tsx) searches backward for the
last nonempty changed list. The [start event](../../crates/vangogh-server/src/wire.rs) only names a tool.
In the diagram trace, 14 changed IDs remained the latest set for about 146 seconds through a snapshot,
work tracking and an outline read. A later write returned 97 IDs. Neither set describes a pointer path.
[External batches](../../crates/vangogh-server/src/external.rs) publish their results together.

Fix draft framing
first. Derive a quiet corner marker from the same permitted target or crop used for verification.
Keep it out of exports, agent images, selection and pointer hit testing. For multiple edits, group
related changes by meaningful container and show a count for other regions.

| Observable event | Canvas behavior |
| --- | --- |
| No spatial target, generation or wait | Clear the live marker. Show elapsed activity in the session. |
| Authorized read or render underway | Mark its actual region with a brief “Inspecting” label. A snapshot request cannot prove the model looked at a specific detail. |
| Draft change visible | Briefly indicate “Updated” after the corresponding draft revision paints. Late batch events describe past work. |
| Verification complete | Show the specific result and scope. Let the designer reveal the evidence and steer from that selection. |
| Actual pointer samples available | Smooth measured positions only. Across disconnected regions, fade out and reappear at the new target. |

Use the existing run event stream. Correlate by run, call, page, draft version and sequence. Filter
for viewer access. Derive bounds in the displayed scene and expire on completion, cancellation,
supersession, stale revision or disconnect. Coalesce rapid operations. Keep history separate from live
presence. Offer **Show** and opt-in **Follow**. Stop following on manual navigation. Respect reduced motion.

This follows [workspace awareness research](https://grouplab.cpsc.ucalgary.ca/grouplab/uploads/Publications/Publications/2002-DescriptiveFramework.JCSCW.pdf)
on communicating through changes to the shared artifact, [tldraw's follow behavior](https://tldraw.dev/sdk-features/user-following),
[Liveblocks' handling of real cursor samples](https://liveblocks.io/blog/how-to-animate-multiplayer-cursors)
and [W3C reduced-motion guidance](https://www.w3.org/WAI/WCAG22/Techniques/css/C39.html).

## What would justify shipping

Use synthetic fixtures for the row cases, hidden and visible arrows, intentional overlaps, small
text, fallback fonts, multiple boards and a shared component change. Compare the current harness,
measurements plus suggested crops, and selective paint comparisons on identical drafts. Compare
independent critique separately on open briefs. Blind reviewers to the system used.

Track missed defects, false alarms, repair success on the final revision, additional turns, image
bytes, actual billed usage, median and p95 time to verified result. For presence, compare current
pulse, no marker and target corners. Measure time to find the active change, wrong or stale targets,
steering success and interruptions. Test reduced motion, multiple runs, reconnect and manual pan.
Keep the cheaper path where quality is equivalent. Remove superseded paths after parity.

Keep checks, rendering and evidence in shared design tools. Adapters own provider protocols,
capabilities, image encoding and continuation. Test a vision-capable runtime, a text-only runtime
and an external client. Preserve useful measurements and explicit uncertainty on every path.
Keep project decisions scoped and require deliberate consent before persisting taste. This research
does not change the memory-first priority or ship application changes.
