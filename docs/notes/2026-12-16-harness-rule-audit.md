# Harness audit · Fixed rules that affect design work

**Open · 16 December 2026 · source at `8f4d757`**

Companion to the font and live-editing handoff.
Start with the first three failures below. They can hide a missed requirement, change geometry or leave
an approved preference out of a run. The proposed fixes are for a later session.

## Reproduced failures

The probes used synthetic files, private drafts and the external runs API in disposable workspaces on
the installed server and local debug build. Both returned the same results. The probes exercised the
host directly, without generating new model responses. They establish what the host does and cannot
establish how often an agent will trigger it. No project files were used as test fixtures.

### 1. A checked result can miss both alignment and spacing

In Suggest mode, request three rows with a shared left edge and 8 px gaps. Create a 400 × 300 screen
containing three 300 × 20 rectangles, starting at y = 20. Record that exact requirement with `track_work`
and the screen as its target. Run lint, finish and inspect the work receipt.

| Left edges (px) | Gaps (px) | Lint | Work state |
| --- | --- | --- | --- |
| 20, 20, 20 | 8, 8 | 100/100 | Checked |
| 20, 21, 20 | 8, 8 | 100/100 | Checked |
| 20, 28, 20 | 8, 8 | 100/100 | Checked |
| 20, 20, 20 | 8, 24 | 100/100 | Checked |
| 20, 28, 20 | 8, 24 | 100/100 | Checked |
| 20, 20, 20 | 8, 9 | 89/100, off-scale spacing | Checked |

All six stayed in `awaitingReview`. The [spacing rule](../../crates/vangogh-lint/src/rules/spacing.rs)
checks scale membership on recognized stacks. Both 8 and 24 pass the default scale.
[Completion](../../crates/vangogh-ai/src/completion.rs) checks that referenced targets exist and that
the current draft passed the applicable [verification](../../crates/vangogh-ai/src/verify.rs). It never
evaluates the relationship described in `expected`. The 9 px warning is advisory by default.

**Next.** Allow the agent to attach measurable expectations to the existing work item when the request
specifies them. Compare final resolved edges, gaps, baselines or bindings in a common coordinate space
after layout. Return actual and expected values with IDs for repair. Mark missing evidence explicitly.
Keep generic lint and request fulfillment distinct in the receipt. Test all six rows above, plus deliberate
staggering and different spacing groups where no equality was requested. Avoid a global equal-gap rule.

### 2. The host can introduce alignment errors

| Reproduction | Observed result | Source |
| --- | --- | --- |
| Put a 400 px screen at (0, 0) and a neighbor at (500, 0). Duplicate the first as phone, then tablet. | Both copies landed at (500, 0), on the neighbor. Lint scored 100/100. The tool always adds source width plus 100 px. | [screen.rs](../../crates/vangogh-commands/src/screen.rs) |
| In a 400 × 300 frame, create identical rectangles at (40, 216), size 320 × 40, using markup and `shape.createRectangle`. Resize the parent to 500 × 400. | Markup inferred stretch and bottom pinning, moving y to 316 and width to 420. The direct command kept y = 216 and width = 320. Explicit `constraints="left top"` preserved geometry in markup. | [Markup creation](../../crates/vangogh-commands/src/markup/layout.rs), [inference](../../crates/vangogh-commands/src/layout_markup.rs) |
| Run `autoLayout.add` on a 200 × 300 plain frame with three 20 px rows at y = 10, 38, 82 and x = 20. | Gaps of 8 and 24 became 24 and 24. The last two rows moved 16 px. Height grew to 316. Inference picks the upper middle gap, rounds it and makes a populated non-screen frame hug. | [layout.rs](../../crates/vangogh-commands/src/layout.rs) |
| Create a top-level `<Frame>` and call `frame.create` on the page with no appearance or screen flags. | Markup made a plain unfilled frame. The command made a white custom screen. Both defaulted to 400 × 300. | [markup.rs](../../crates/vangogh-commands/src/markup.rs), [create.rs](../../crates/vangogh-commands/src/create.rs) |

**Next.** Honor explicit placement first. For automatic placement use occupied bounds, sibling rhythm and
available space. Check the proposed rectangle before staging it. Share creation semantics or make different
intents explicit across tools. Report inferred constraints. For layout conversion compare solved geometry
against the original, preserve intentional groups and distinguish conversion from requested normalization.
Test repeat duplication, fractional spacing, intentional overlaps and resizing in both creation paths.
Keep existing documents stable.

### 3. Approved guidance can disappear from the starting context

Save 13 short project decisions of equal scope. Make the oldest relevant to the prompt. Place a unique
requirement after character 2,500 of the brief. In a new run, 12 decisions arrived. Both the oldest
requirement and the tail of the brief were absent. The context flagged both omissions and still included
the default 4/8 spacing guidance.

[guidance.rs](../../crates/vangogh-server/src/guidance.rs) ranks scope and recency, caps decisions at 12
and normally budgets 5,000 escaped bytes, with an exception for the first complete entry. The brief gets
2,500 characters. The design tools lack a dedicated way to page through omitted approved guidance.
This is a plausible source of repeated corrections. It does not prove a particular historical omission.

**Next.** Preserve scope and retirement filters. Rank within scope by task relevance as well as recency.
Expose compact references and a scoped, paginated read of omitted guidance through the shared tools.
Test an older relevant rule, a newer exception, private siblings and a long multilingual brief.

### 4. Repeated snapshots can exhaust visual inspection

Request the same unchanged 1600 × 1600 frame four times. Each snapshot was 1024 × 1024. The fifth
request failed, as did a subsequent small crop-sized layer request, despite the displayed eight-shot
allowance. The [budget check](../../crates/vangogh-ai/src/agent.rs) tests accumulated pixels before
the next render. The fourth shot crossed 4,000,000 pixels. [Snapshot rendering](../../crates/vangogh-ai/src/snapshot.rs)
also caps the longest side at 1024. Both limits matter for detailed multi-board work.

**Next.** Show remaining pixels and count together. Reuse identical valid renders, report effective scale,
and offer an affordable crop or lower resolution before exhausting the budget. Keep a route to inspect
the final corrected state. Measure cost and legibility before choosing new defaults.

## Additional fixed choices found in source

These are review candidates. The probes above did not measure how strongly individual instructions
influence a model. Avoid treating every constant as an execution limit.

### Design guidance and defaults

| Where | Fixed behavior | Engineering direction |
| --- | --- | --- |
| [In-app design prompt](../../crates/vangogh-ai/src/agent.rs) | Directs free-form compositions to use x/y on every layer and no auto layout. It also prescribes auto layout for UI. This is guidance, not a renderer restriction. | Choose layout per relationship. A poster can use a flowing text stack inside a freely positioned composition. Preserve intentional free placement. |
| [Design sense](../../crates/vangogh-ai/skills/design-sense/SKILL.md) and [loading](../../crates/vangogh-ai/src/skills.rs) | Automatically loaded on design runs. Includes a 4/8 fallback grid, 1.5–2× grouping, 16 px body minimum, 1.4–1.8 line height, at most three emphasis levels per block and one primary action per view. Brief and file take precedence. Projects can turn individual rules off. | Keep accessibility checks. Make stylistic guidance sensitive to medium, existing system and content. Test a dense editor, article, poster and diagram. |
| [Spacing](../../crates/vangogh-ai/skills/fix-spacing/SKILL.md), [states](../../crates/vangogh-ai/skills/generate-states/SKILL.md), [icons](../../crates/vangogh-ai/skills/icon-variants/SKILL.md), [responsive](../../crates/vangogh-ai/skills/make-responsive/SKILL.md) | Only when invoked. Prescribe a 4/8 grid, 24 px copy offsets, disabled opacity around 0.5 or checks at 375 and 1440 px. | Resolve project scales, state tokens, real breakpoints and free space first. Test systems with other scales and existing state components. |
| [Markup description](../../crates/vangogh-commands/src/markup.rs) | Repeats a blue sign-in example with a rounded button, fixed padding and gaps. These literals illustrate syntax. They do not force a palette. | Test a shorter structural example with bindings. Compare repetition on unrelated briefs before blaming the example. |
| [Other command defaults](../../crates/vangogh-commands/src/layout.rs) | Grid tracks start with 8 px gaps and roughly square packing. [Component variants](../../crates/vangogh-commands/src/variants.rs) use 20 px padding and gap. [Restore main](../../crates/vangogh-commands/src/components.rs) places the component 100 px to the right. | Reuse local layout, token values and collision-aware placement. Keep explicit overrides and test existing sets. |
| [Page creation](../../crates/vangogh-schema/src/node.rs), [shape and text creation](../../crates/vangogh-commands/src/create.rs) | New pages use #1E1E1E. Default screens are white, shapes gray and text black. Authored colors can override these defaults. | Separate the editor theme from document paint. Resolve defaults deliberately for new content. Never recolor saved documents by guessing from a hex value. |
| [Lint configuration](../../crates/vangogh-lint/src/config.rs) | Defaults include a 4 px spacing base, extra 0/1/2 px values, a 96 px stack-gap cutoff and a type scale. Spacing and type rules can consume tokens. | Reconcile the effective lint configuration with the skill guidance. Show which source supplied a suggestion. Distinguish advisory style findings from blocking defects. |

### Visibility and execution limits

- **Context.** [Initial context](../../crates/vangogh-ai/src/context.rs) shows up to six selected
  subtrees and twelve comments. The scope list still includes all selected IDs. The style summary takes
  ten colors, eight named text styles, eight raw text combinations sorted by size first, and six radii.
  Smaller but frequent body styles can lose out to display sizes. Prioritize relevant roles and show
  omissions. Use existing paged outline and node reads before raising limits.
- **Tool discovery.** The [shared toolset](../../crates/vangogh-ai/src/tools.rs) advertises eight
  common editing commands directly in ordinary design runs. Other command names remain discoverable.
  Keyword search shows eight matches with arguments for the first three. Exact-name lookup gives a fuller
  schema. The diagram run used three discovery calls. Measure whether compact related schemas reduce
  round trips without increasing prompt cost. Keep the complete command registry available.
- **Feedback.** [Immediate checks](../../crates/vangogh-ai/src/check.rs) budget 2,500 bytes of outline,
  two levels for created subtrees and six problems. [Design-system evidence](../../crates/vangogh-ai/src/verify/evidence.rs)
  samples up to 384 nodes and 16 lines. Its raw numeric checks cover radius, gap and four padding sides.
  Present partial evidence as partial and provide targeted follow-up reads. These display limits do not
  mean verification stops at the first six findings.
- **Run budgets.** [In-app defaults](../../crates/vangogh-ai/src/agent.rs) are 60 turns, 200 calls,
  2,000 operations and 20 minutes. The [driver](../../crates/vangogh-ai/src/driver.rs) gives a wrap-up
  instruction at 80% of turns, calls or time. The server has an unlimited option. [External runs](../../crates/vangogh-server/src/external.rs)
  separately default to five minutes idle, 30 minutes total and 200 calls. Test long productive runs
  and stalled ones separately. Surface the limiting resource, preserve progress and allow continuation.
  The real diagram run reached none of these stopping limits.

## What to preserve

Keep write scope, project permissions, explicit user choices, accessibility checks, reversible drafts,
stale-revision protection and adapter independence. Make design assumptions visible and overridable.
When checking new behavior, compare the same fixture through the in-app and external paths, including
explicit overrides and existing documents. Keep these tests independent of any particular model.
