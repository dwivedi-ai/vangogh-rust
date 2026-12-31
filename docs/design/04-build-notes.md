# 04 — Performance requirements

## Measured baseline · 12 December 2026

These figures describe the [Linux release candidate](../notes/2026-12-12-astra-progress.md#release-measurements)
on an Intel i7-1165G7 and Iris Xe. Chrome used the embedded production editor.

| Fixture | Observation |
|---|---|
| 10 MB design, engine cached | Median time to interactive 1,164.2 ms |
| 100,000 layers | Open in 4.69 s. Pan and zoom median 16.7 ms per frame, p99 17.2–22.2 ms across three zoom levels. Combined JS and engine heaps 289.82 MiB. |
| Native edit of a component with 5,000 instances | 15.1 ms p10, 16.2 ms median |
| Native Undo of a 100,000-layer deletion | 79.6 ms p10, 110 ms median |

The native suite gates on p10. Record the median and tail separately to expose stalls.
The synthetic page and the 10 MB design exercise different workloads.

## Redesign targets

For the redesign, prepare a reference phone app with three pages, 40 screens, about 5,000
layers, components, variables and one pending review. Record its revision, modest reference
machine, build mode, browser, display scale and cache state with each trace. These targets
remain to be verified on that fixture.

### Response, by kind of interaction

| Kind | Requirement | From |
|---|---|---|
| Direct manipulation: pan, zoom, drag, scrub, type | 60 frames a second on the reference file. No panel re-renders while it happens | Atlassian's whiteboard target; Figma's own practice |
| A discrete action: click, shortcut, menu, toggle, selection | acknowledged within 50 ms and its result on screen within 100 ms | Tognazzini's first principles; Superhuman's rule; the 0.1 s limit for "instant" (NN/g) |
| Anything in the app shell | the slowest interactions, measured at the 75th percentile, stay under 200 ms | the "good" threshold for interaction delay (web.dev) |
| Opening a file | usable in about 2 s; the canvas first, panels after | |
| A change that needs the server | show immediate feedback, target a reply within 500 ms of dispatch, preserve work and explain refusal | Vercel's interface guidelines |
| Typing in any input | no visible delay; input never waits on the document | |
| Any list | lists over about 100 items are virtualized: layers, variables, files, activity, palette results, screens, design check findings, assets | |

### Showing that something is loading

| How long it takes | What shows |
|---|---|
| under about a second | nothing: no spinner, no placeholder |
| a few seconds | a placeholder in the shape of the content for a whole view; a spinner for one small part |
| over about 10 s, or any real process (export, capture, research) | progress with a count or a step name, and Cancel |

An indicator waits a moment before it appears and, once shown, stays for a minimum time, so a fast
response doesn't flash.

### AI, as the person feels it

The model's speed isn't ours to set. These are:

| Moment | Requirement |
|---|---|
| **Acknowledge** every request | within 100 ms, with no model involved: the target is marked, the scope is outlined, the route is shown (A-02) |
| **Status** | within 1 s: what it is working on, in words |
| **First change on the canvas** | as early as the work allows. For a quick edit a few seconds; for a new screen the first element, not the finished screen |
| **While working** | something visible changes at least every 3 s. Progress doesn't pause before the end: the run ends with the result, not with a wait |
| **Instant fixes** (A-16) | under 100 ms: no model is called |
| **Stop** | the interface stops at once, whatever the provider is doing |

Log each available timestamp per run. Mark absent events as unknown. Never invent progress during a provider wait.

### Streaming

| Interaction | Requirement |
|---|---|
| AI streaming text | The editor outside the transcript does not re-render per token. The transcript updates at most once per frame |
| A preview growing on the canvas | Only the preview updates. Panels and other overlays don't |

## Profiling questions from the original audit

The following observations describe the earlier UI. Reproduce each hot path with a fresh
profile before changing the current build. Keep the trace even when a cause no longer applies.

### The canvas re-renders on every pan or zoom frame

- About 20 overlays subscribe to the viewport. Among them are the selection overlay, rulers, section
  labels, layout grids, comments, the spacing, grid, smart, arc and gradient handles, image crop, the
  vector and text editors, the suggestion overlay, the pixel grid, and find.
- ScreenHeader is mounted **once per screen** and subscribes to the whole document.

**Requirement:**
- Overlays position themselves from the viewport without re-rendering React per frame (for example,
  a CSS transform on one overlay layer).
- Screen headers subscribe only to their own screen.

### Whole-document walks on every edit

On every transaction, even edits elsewhere, these run:
- the missing-fonts check;
- selection colours;
- section labels and layout grids;
- the layers tree's flatten and filter (the filter is quadratic);
- the vector SVG export (run inside a store selector);
- the mode-picker scan;
- local variable counts;
- the assets folder build;
- the design check's name map.

**Requirement:** each of these is recomputed only when the data it reads changes (keyed by structure,
not by document version), or computed on demand.

### The right panel re-renders while dragging

- The Design tab subscribes to the whole preview-override map, so it re-renders on every frame of a
  drag or scrub.
- Its sections aren't memoized, and the node lists are rebuilt on every render.

**Requirement:**
- Sections are memoized and subscribe to their own fields.
- During a drag, only the fields being changed update.

### AI streaming re-renders a large part of the editor per token

- The server sends one event per text token.
- The engine copies the whole event list per token, which is quadratic over a run.
- Every subscriber to the runs re-renders per token. That includes the canvas viewport, the
  suggestion overlay, the review bar, the top-bar AI status indicator, every message in the session,
  the session list, and the comments.

**Requirement:**
- Text deltas are appended without copying and batched once per frame.
- Status consumers subscribe to the status only, not to the events.
- Messages are memoized per run.
- Auto-scroll follows streamed text.
- The live region announces outcomes, not tokens.

### The app shell

- Pages read the app store without selectors, so any store change re-renders the page.
- Every file card mounts its own menus.
- Two status endpoints are polled every 15 s on every page, and everything refetches on window focus.
- The Recent screens strip makes the server parse up to 8 documents.
- The Screens page downloads and parses a whole document just to list its screens.

**Requirement:**
- Store reads use selectors.
- One shared menu instance serves all cards.
- Status updates come over the socket instead of polling **[server]**.
- Recent screens and the Screens page get a lightweight screen-list endpoint **[server]**.

### Smaller ones

- Find recomputes its matches on every keystroke and every edit, without a debounce.
- The colour picker walks the whole page for its swatches each time it opens.
- The variables table rebuilds every row on each render.
- The palette has no limit per group.

## How it is checked

Use the [native benchmarks](../../crates/vangogh-bench/README.md), [browser suite](../../apps/web/e2e/perf.mjs)
and [thread measurements](../../scripts/measure-design-threads.mjs). Keep comparable before
and after traces with the release verification artifacts.

### Review timing and recovery

Measure three intervals independently. Start at decision activation, record the first painted
result, then the actual time held for Undo, then dispatch to server acknowledgement.
The [current commit window](../../apps/web/src/editor/review/decisions.ts) is 3,000 ms.
A following edit can commit sooner. Undo during the window cancels the unsent decision.
A lost reply requires reconciliation before any retry. Report full elapsed time as well.

Repeat the [large-draft regression](../notes/2026-12-12-accept-all-fails-and-flickers.md)
on a disposable copy. The recorded incident had 326 staged changes and 314 grouped rows.

1. Create an instance in one batch and change a child fill and variable binding in a later batch.
   Capture the preview, layer IDs, current selection and a fixed canvas region.
2. Force a conflicting edit. Verify a visible refusal, preservation of the manual edit and
   recoverable proposal data. Reload, resolve the conflict and retry once.
3. Check pixels during the Undo window, immediately after acknowledgement and 1.3 seconds
   later. Track intervening frames for flashes, focus loss, scroll jumps and stale review rows.
4. Reload and verify one committed result, both bindings and no returning draft. In a separate
   pass verify that one editor Undo reverses acceptance. The historical fixture went from
   3,846 to 6,227 layers. Its stable 600 × 400 sample covered only part of the canvas.

### Regression checks

- **One quick check guards against large regressions.** It runs the reference file through pan,
  zoom, drag, typing and a streamed run, and fails only when a number gets clearly worse (a wide
  margin, so it doesn't fail on noise). It must stay short: a check that takes long gets skipped.
- Subtle regressions are found on the reference machine, by hand, before a release. They don't
  belong in the quick check.
- Each run produces a readable report and a profile, so a failure can be understood without
  running it again.
- A change that makes the editor benchmark clearly slower doesn't merge.

## Small things, on a schedule

The lag is not only the large causes above. It is also many small ones: a hover that doesn't fade
out, a list that shifts by a line when it loads, a field that loses focus. These are never worth a
ticket each, and never get fixed by a plan. The practice the best teams use is a standing, small,
regular slot for them (Linear's is one such fix per person each week). Whatever the cadence, it is
part of the work, not what is left over.
