# 19 — The v2 interaction model (research direction)

> Status: **direction, not scope.** v1 (phases 0–8) ships first. This doc exists so v1 is built with
> these interactions in mind, and so nothing in v1 closes doors on them. Written from the user's design
> discussion with the orchestrator (2026-10-08).

## The thesis

Most AI design tools today are a **chat window bolted onto a canvas**: you describe, it generates, you
regenerate. v1 vanGogh already does better than that: point-and-ask, `@ai` comments, sessions, drafts,
review, run history. But that is still the common way to work with agents in any app.

The breakthrough is to make AI **a material of the design tool**, not a chat window next to it. The
user's words: "a new and better, Steve Jobs level way of hooking people up with their AI-native design
system."

vanGogh can do this because of how it is built:
- **Every change is a reviewable, attributed command.** Nothing the AI does can bypass review.
- **The Rust engine is fast enough for real-time ghosts.**
- **`vangogh-lint` and `vangogh-codegen` give verifiable signals**, so AI results can be checked, not just
  produced.

We built the substrate first. That is the moat.

Principle for every interaction below: **rules do what's predictable, AI does what needs taste, humans
approve.**

## Directions

### 1. Design autocomplete (the first breakthrough to build)
The Copilot moment for design, and the one most likely to make people say "I can't go back."
- You draw a rectangle inside a list. A ghost of the likely component appears: the matching row,
  on-system, with your tokens.
- **Tab** accepts the ghost. Keep drawing or typing to override it.
- Ingredients vanGogh already has:
  - drafts: a ghost is a tiny draft
  - ghost rendering: `SuggestionOverlay`
  - fast layout: `vangogh-layout`
  - lint, to reject off-system suggestions before they show
  - the command registry, so an accepted ghost is one undo step
- New pieces:
  - a low-latency prediction path: local heuristics first (repeat the sibling pattern), the model
    second, with streaming partial ghosts
  - a confidence threshold, so it shows nothing rather than noise
  - per-project acceptance stats

### 2. Spellcheck for design
`vangogh-lint` runs continuously and shows subtle canvas underlines ("contrast 2.9:1", "13 px, off-scale").
- Click fixes it: the lint finding's fix is a registered command.
- ⌥-click asks the AI.
- The system watches over you without interrupting you.
- Builds on the v1 lint panel (P5.8 integration).

### 3. Show, don't describe
Intent comes from direct manipulation, with language as the fallback.
- Point at two things and say "make this like that".
- Drag a card, and the AI rebalances the rest.
- Select a messy group, and auto layout plus spacing are inferred (P4.8 is the deterministic seed).

### 4. Explorations as a contact sheet
"Try 6 directions" creates 6 parallel draft branches, shown as live thumbnails.
- Pick one, combine them ("the header from 2, the spacing from 5"), or discard.
- Threads made visual.
- Needs:
  - cheap drafts (copy-on-write, P0.4.15)
  - several runs on one file
  - accept-time conflict detection when two drafts touch the same node

### 5. Sessions with threads
- A **session** is a goal ("redesign onboarding").
- **Threads** are branches of exploration inside it. They can be compared side by side and merged or
  dropped like git branches.
- Forking already exists at the conversation level. It needs a matching document branch.

### 6. Trust UX (mixed-initiative design)
Grounded in Horvitz, "Principles of Mixed-Initiative User Interfaces" (CHI 1999) and Amershi et al.,
"Guidelines for Human-AI Interaction" (CHI 2019): the AI acts when it is confident and an interruption
costs little; otherwise it asks, shows its uncertainty, and degrades gracefully when wrong.
- **Plan, then act.** For non-trivial requests the AI first shows a short plan ("I'll change 3 screens:
  …; I won't touch components"). You approve or edit it before any change happens. This is the
  biggest trust lever.
- **Intent and rationale per change**, not per run, plus **verified deltas** from lint ("contrast
  issues 4 → 0").
- **Project memory.** Brand rules, past decisions ("we never use pure black"), and accepted or rejected
  patterns persist across sessions. The AI shows which memory it used.
- **Calibrated autonomy.** Per project, choose one of:
  - suggest only
  - auto-apply small safe changes
  - autonomous within a scope

  The trust level is earned and visible. The policy and gate mechanism exists (P2); it needs a UX.

### 7. Onboarding that sells it
"Install vanGogh, point it at your website, screenshot or codebase, and get an editable design system in
minutes." That is what makes someone switch from Figma on day one. `vangogh-codegen` and `vangogh-tokens`
already cover half of the reverse direction.

## Responsiveness as three layers
The user's device-switch observation (Phone → Desktop only resized the screen) generalizes into how
responsiveness is owned:

| Layer | Owner | Behavior | When |
|---|---|---|---|
| Geometry | Layout engine (auto layout, constraints) | Deterministic, instant reflow | v1 Phase 4 (TODO P4.9) |
| Components | Design system (device or breakpoint variants, linked device variants via `variant_of`) | Deterministic swaps; edits sync across variants | v1 Phase 5 |
| Judgment | AI "adapt for device" | Restructures what rules can't (reprioritize, collapse); a suggestion in a draft | exists; improves with 1 + 2 |

## Measuring it
One north-star metric: **time from intent to an accepted, on-system result.** Track it with:
- first-try tool success (TODO P2.1.8)
- acceptance rate (accepted vs. rejected changes)
- rework rate (accepted changes later reverted)

A new interaction ships only if it moves these, so we know it's better, not just newer.

## What v1 must not preclude (checklist for lane A)
- Drafts stay cheap and composable (copy-on-write, P0.4.15) for ghosts and contact sheets.
- Several concurrent runs per file, with accept-time conflicts (`Draft::rebase` is the seed).
- Every lint finding carries a registered-command fix. `vangogh-lint` already does this; keep it in
  integration.
- Command latency stays inside the docs/14 budgets, so ghosts can stay sub-frame.
- Run, step and change records keep the intent and rationale fields (doc 16) so per-change rationale is
  possible.
- Instrument intent → accept timing in the run log now (cheap), so the metric has history.

## Order
1. v1 foundations.
2. A **hardening checkpoint** (see docs/ORCHESTRATION.md): a review pass, consolidating duplicate
   geometry/paint paths, fixing user-reported UI bugs, and real-editor performance against the 100k
   budgets.
3. **One** breakthrough interaction done exceptionally well: design autocomplete first.
4. Then spellcheck, contact sheets, and the trust UX.
