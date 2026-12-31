# What this redesign taught us about designing — and what vanGogh's harness should learn from it

> **16 December update.** Treat the concrete styling conventions below as evidence from this project.
> Follow the [current design direction](../engineering-standards.md#product-decisions) when translating
> these observations into shared harness behavior. The original proposals remain here for context.

Written 2026-12-15, at the end of the frontend redesign (studies C-01, P-01, A-09b, M-01, Q-04, C-02, I-01, I-02; pixel
audit; implementation rounds). Written from Claude's side, including where Claude got it wrong.

## The honest headline

The creator asked, from the start, for a design that is **consistent, concentric and aligned**. Claude kept fixing the
*instance* that was pointed at (this gap, that button, this row) instead of the *rule* that produced it. So the same class
of defect reappeared on the next screen, and the creator had to say it again, many times. What finally worked was turning
the request into **a system plus a measurement**: role tokens and geometry formulas that every surface shares (C-01), and
an audit that measures every screen against those rules instead of trusting the eye. The result is visibly better — and
the lesson is that "make it consistent" is not a styling task, it is a *systems* task with a *verification* step.

## Learnings

Each item ends with whether it belongs in vanGogh's design harness (the AI that designs inside vanGogh):
**Harness: yes** — encode it (lint rule, finish check, skill or brief); **partly** — guidance, not enforceable;
**no** — process lesson for whoever drives the work.

### A. Consistency is a system, not a judgement call

1. **Fix the rule, never just the instance.** Every reported defect is a sample of a class. Find the rule that produced
   it, change the rule (token, formula, shared component), then re-check every surface the rule touches.
   **Harness: yes** — when the design check finds one violation, the harness should search the whole file for the same
   class before declaring the fix done.
2. **Sizes come from roles, not numbers.** Control 32, row 40, icon 16, inline 8, inset 12, panel gap 16, list gap 4,
   section 40, heading-to-content 20. Every measurement derives from a named role; raw values are a defect.
   **Harness: yes** — already partly enforced (off-scale spacing, unbound colours); extend to sizes, radii and gaps.
3. **One edge per container.** In a panel, every row, field and button shares the same left and right edges and the text
   shares one start line. Two edge systems in one panel (8 vs 16) was the most common "misaligned" complaint.
   **Harness: yes** — lint: children of a container whose left/right edges differ by 1–6 px ("near miss").
4. **Neighbours share a height.** Controls that sit side by side are the same height (32 next to 32, never 24 or 30 next
   to 32). **Harness: yes** — lint: siblings in a row with mismatched control heights.
5. **Concentric corners.** Outer radius = inner radius + padding (track 10 = segment 6 + inset 4; dock 20 = item 12 + 8).
   **Harness: yes** — lint: nested rounded shapes whose radii don't satisfy the formula.
6. **Fills never touch.** Stacked rows/buttons with fills need a list gap (4) so their surfaces don't merge; 0 px gaps
   read as one blob. **Harness: yes** — lint: adjacent filled siblings with 0 gap.
7. **Spacing carries hierarchy.** A heading must sit visibly closer to its content (20) than sections sit to each other
   (40). Equal or "negligible" gaps flatten the page. **Harness: yes** — lint: heading→content gap ≥ section gap.
8. **One type role per job.** Request and reply use one reading size; neighbouring rows don't mix 12/13 px or 500/600
   weight; buttons share one weight (500). No monospace in prose. **Harness: yes** — lint: mixed size/weight among
   siblings of the same role.

### B. Brand and personality

9. **Restraint is not grey.** Removing colour made the app "boring". Colour should carry meaning — violet for the AI,
   amber for what waits on you, the brand primary for the one action — rather than being stripped out.
   **Harness: partly** — a check for "at least one meaningful accent on key surfaces" is fuzzy; keep it in the brief.
   But colour *fills* carry signal too: a large amber/brown surface read as a **warning** to the creator even though it
   meant "work is ready for you". Put attention colour on small elements (count, glyph), not whole surfaces.
   **Harness: yes** — lint: large surfaces filled with a warning/danger-hued role outside actual alerts.
10. **The ban list ("AI slop").** No focus/selection rings on click, no decorative or leading bars and stripes, no
    uppercase tracked micro-headers, no badges where text works, no boxed icons for decoration. Selection = filled
    surface; current nav item = filled pill with an accent icon. **Harness: yes** — these are detectable patterns.
11. **Icons are a family, not a collection.** One grammar (24 grid, 2 px stroke, round caps, optical sizes), and distinct
    silhouettes for distinct meanings (asset vs component vs instance vs variable). Every menu item gets an icon.
    **Harness: yes** — lint: menu items without icons; mixed icon families/stroke widths in one file.

### C. Behaviour is part of the design

12. **Design every state, not the happy screen.** Empty, loading, error, overflow, long text, narrow (390), short windows,
    light and dark, keyboard. The "empty then suddenly filled" picker and wrapping review bar were undesigned states.
    **Harness: yes** — a finish check: a UI design run lists which states it covered and which it didn't.
13. **Nothing moves after it appears.** Reserve slots for late content (thumbnails, counts); crossfade in place. Measure
    layout shift. **Harness: yes** — for prototypes/flows: placeholder slots must match final size.
14. **Overflow is designed, not discovered.** Row caps, pinned search, scroll cues only where more exists, smart
    truncation with the full text on hover. **Harness: yes** — lint: truncated text without a full-text affordance;
    menus without a cap.
15. **Motion has an interaction contract.** A 90 ms close animation broke typing, focus and Escape because the closing
    surface was still live. Motion specs must say what the closing thing can and can't do. **Harness: partly** — the
    designer specifies the contract; implementation tests enforce it.
16. **Whole targets, in-place feedback.** Whole tiles clickable; copy confirms in place (no toast); one primary action
    per view. **Harness: yes** — "one primary action" already exists; add "action target smaller than its visual tile".

### D. How the work is organised

17. **Designer and implementer are different roles.** The design lives in Atelier frames; implementers follow frames and
    report every deviation; deviations flow back (C-02) so Atelier stays the source of truth. Claude drifting into
    designing caused regressions. **Harness: yes** — reconciliation: after implementation, the harness compares shipped
    screens with frames and proposes frame updates or build fixes.
18. **Render and look at native size before claiming done.** Astra's self-critique passes caught stranded words,
    inherited glyphs and 12 px-short keys. **Harness: yes** — a mandatory render-and-critique pass at 1× and 2× before
    finish.
19. **Measure, don't eyeball.** The pixel audit found 566 unique defects in screens that "looked done". Rules worth
    keeping: gaps on the ladder, equal neighbour heights, shared edges, text start, icon sizes, rings, wraps, uppercase,
    contrast, layout shift, menu overflow. **Harness: yes** — this is the core of the proposal below.
20. **Centring by transform + entrance animation = slide-in bug.** Centre floating things with margins/insets, not
    `translateX(-50%)`, when they animate. **Harness: no** — implementation detail; belongs in frontend guidance.
21. **Ship to the creator first; one audit and one test at the end.** Long audit/re-audit loops delayed delivery and
    frustrated the creator. **Harness: partly** — the harness should verify once and stop, not loop.
22. **Respect the machine.** Parallel agents each running builds and browsers crashed the session. **Harness: no** —
    operational.

## Count

Of 22 learnings (one extended after creator feedback on the Home review card): **16 belong in the harness (yes)**, **4 partly**, **2 no**; plus the warning-hue surface lint.

## Proposal: what to build into vanGogh's harness

The single biggest upgrade is to make **alignment a first-class, measured property of every design the harness makes**,
so nobody has to ask for it repeatedly.

1. **Alignment lint pack** for `run_lint` / the finish check, operating on the document (not pixels):
   shared container edges (near-miss 1–6 px), neighbour height equality, concentric radii, fill-touch gaps,
   gap-on-ladder, heading-vs-section rhythm, mixed type roles among siblings, icon size/stroke family, menu items without
   icons, truncation without full text, ring/bar/uppercase-micro-header bans, contrast. (Items 2–8, 10, 11, 14.)
2. **Systemic fix behaviour:** when a lint class fires once, the harness sweeps the file for the same class and fixes the
   rule (token/component) rather than the instance. (Item 1.)
3. **State coverage in the finish check:** a UI run declares empty/loading/error/overflow/narrow/short/light/keyboard
   coverage; missing states are reported, not silently skipped. (Items 12–14.)
4. **Render-and-critique pass** at native size before finish, with the critique written into the run. (Item 18.)
5. **Reconciliation mode:** compare an implementation capture with the frames and propose updates in either direction.
   (Item 17.)
6. **Brand brief as a skill:** the ban list, "restraint ≠ grey", colour meanings, the role token table. (Items 9, 10.)

The audit script built during this redesign (`apps/web/scripts/pixel-audit.mjs`, rules R1–R13; deleted on 18 December,
still in `13ebd62`) was a working prototype of item 1 for rendered UI; its rules, listed in the
ledger, are the starting list for the document-level lint pack.
