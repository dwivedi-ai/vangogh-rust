# Redesign: open items after the 2026-12-15 finish

The frontend redesign (Astra's studies C-01, P-01, A-09b, I-01, I-02, M-01, Q-04, C-02, W-01) is implemented,
passed one final pixel audit and one final e2e pass, and is in the working tree (not committed).
These items remain.

## 1. Pixel-audit script bugs (`apps/web/scripts/pixel-audit.mjs`)
*The script was deleted on 18 December: it could not run from the repo (its seed came from a
scratch folder). It is in `13ebd62`; its rules are in the ledger.*

The final audit's false positives and failed scenes came from the script, not the app:
- R5 layer rows: measures the border box; each row's 4 px gap is a transparent border (C-01, 44 px pitch).
- R7: the floating-surface list does not include toasts (`.bui-toast` already uses the float edge and shadow).
- R1: treats a two-line row with a 32 px trailing action as two side-by-side controls (R9 already exempts these).
- R3 dialog close at 390: compares the invisible 44 px hit box instead of the 32 px slot.
- R9 not-found compass: Q-04 specifies a 32 px compass.
- Failed scenes: 43 palette / 56 export at 1024 click the canvas at y=600, but the canvas is 512 high at 1024×700;
  50 new project at 390 finds the hidden sidebar button (phone puts it in "More creation options");
  08 screens behaviour waits for `.canvas` on any `/files/…` URL, and Screens has none.
- Still matches `svg.lucide`, which no longer exists.
- R11 cursor-default (515) and R12 entrance-motion (80) should be dropped or rescoped: the arrow cursor is a
  deliberate app-wide choice, and menu entrance motion is specified by M-01.

**Done when** the audit reports only real defects on the current build and every scene runs.

## 2. Proposal preview crops text changes to a fragment
Home's review rows show a 40×56 preview. The server crops the preview to the changed layer, so a text change
shows a fragment (for example "py"). W-01 does not settle this. Needs a design decision from Astra: show the
whole screen, the changed layer in context, or a glyph for text-only changes.

## 3. Canvas frame label hidden behind the review bar
When the review bar is open, the name label of a frame near the top of the canvas sits behind it.

## 4. Canvas pan flicker and lag
See `2026-12-15-canvas-pan-smoothness.md`.

## 5. Bundle size over budget
The 2026-12-16 integration build passed compilation but failed the release size check. The initial JS measured
208.3 KiB gzip (+14.79% over baseline) and the lazy chunks measured 285.9 KiB (+6.01%). Both also exceeded
the 2% limit under Brotli. The engine and layout bundles passed.

The initial graph includes the shared glyph module and the settings, sessions and project pages. The editor
accounts for most of the lazy JS. Measure both groups together when testing changes. Moving code between them
alone cannot get both under budget. Recheck with `bash scripts/bundle-size.sh --check` after a fresh web build.

See the [bundle measurements and engineering options](2026-12-16-bundle-size.md) for the split prototype,
the remaining size gap and the checks required before shipping.

## 6. Remaining lower-confidence dead code
Kept on purpose: unwired e2e/screenshot scripts (`editor-interact*.mjs`, `editor-skill-contract.mjs`, `shots*.mjs`),
54 unused number-scale steps in `scale.css` (plus `--ui-leading-1-4`/`-1-5`), 28 generated `design-system.css`
variables, 17 unused glyphs, and 7 unreferenced Rust `pub` items (`CodeOutcome`, `adapter_status`, `nodes_map`,
`with_layout`, `with_value`, `literal_type`, `blob_path`); confirm the Rust ones with the compiler before deleting.

## 7. W-01 follow-ups
- Card surfaces are mixed from brand colours and land close to, not exactly on, the study's values
  (light is slightly greyer: ≈`#E6EBF8` vs `#E5EBFF`). Swap in the literals if exact values are wanted.
- The medium-width wrap (key under the text, about 600–760 px) is not designed in the frames; the old wrap remains.

## 8. Stale comments
"Lucide stand-ins" comments remain in `pages/ProjectPage.tsx:30` and `pages/SettingsPage.tsx:20`.

## 9. Fixed late, worth knowing
- Undo then ⇧1 quickly zoomed to 1 % because zoom to fit ran before the undo reached the browser.
  `fitAll`/`fitSelection` now wait on `afterActions` (`editor/doc/commandSession.ts`).
- Proposal previews returned 204 when the file was not loaded in memory; `thumbs.rs` now opens the file.

## 10. Server memory per open document (measure, not a known bug)
A server holding a 71 MB document reached about 1.5 GB (≈15–20× the document size); the user's long-running :7410
sits at 550–680 MB with Atelier. Check (a) whether memory returns after the 10-minute idle unload or stays held,
and (b) whether the in-memory document representation is much larger than it needs to be. Typical files are fine
(about 280 MB on the debug build with demo files).

## 11. AI design runs stop early, and the run is slow (60 tool calls, 5 minutes)
Reported by the creator on 2026-12-15: "Why do we block at 60 tool calls? What is causing these bottlenecks?"
Evidence: session `01M9W8TPBPANAKQKW2KMWK8YNG` in `~/vangogh-workspace/vangogh_ui` (Codex, gpt-6.3-astra, xhigh;
run log `.vangogh/runs/01M9W7Y45EN7KNHEAQY35PFYRR.jsonl`).

| Run | Ended | Time | Calls | Requests | Largest context | Cached tokens read |
|---|---|---:|---:|---:|---:|---:|
| …PJSRNR | 60 tool calls | 178 s | 60 | 61 | 71 k | 0.7 M |
| …C7AB4Z | 300 s time limit | 300 s | 35 | 35 | 144 k | 2.0 M |
| …NC1A2K | 300 s time limit | 300 s | 36 | 36 | 183 k | 2.6 M |

- **Limits.** Design runs use `Budgets::default()` (`crates/vangogh-ai/src/agent.rs`): 24 turns, 60 calls, 2,000
  changes, 5 minutes. Code runs get 200 calls and 20 minutes, research 200 calls. `--ai-unlimited` lifts all limits.
- **The message names the wrong cause.** Each model wait times out at whatever is left of the 5-minute run budget
  (`Budgets::wait`), so any run still working at 5:00 reports "the AI provider stopped responding"
  (`crates/vangogh-ai/src/driver.rs`, the `Err(_)` arm). The provider was responding; the run budget ran out.
- **Time goes into model turns, not vanGogh's tools.** Tool round trips take about 10 ms. Each run has 14–18 slow turns
  (thinking at xhigh) that account for 176, 295 and 217 s; the slowest take 45–52 s. Run 3 spent 217 s of 300 s in
  requests: about 80 s are unaccounted for (tool execution such as snapshots, `markup_apply` and lint?). Measure it.
- **Calls go into reading, one level at a time.** Run 1 used 50 of its 60 calls on `get_node` (22), `get_outline` (14)
  and `find_layers` (10) and made no change. Runs 2–3 called `get_outline` 14 and 25 times, each on another root at
  depth 1–7, and repeated identical calls (the same snapshot 2–3×, the same outline 3×). The file is imported HTML
  (Screen › html › …, outlines elide "… 1 direct children"), so the model drills down one turn at a time, and every turn
  is a full xhigh model turn re-reading up to 183 k tokens of context.
- **Fixed (root causes), 2026-12-15:**
  - Budgets guard against runaway runs, not working ones: design runs now get what code runs had (60 turns, 200 calls,
    20 minutes; `Budgets::default`); the code-run override is gone, so there is one rule.
  - At 80 % of any budget the model is told once, with its next tool results, to finish the change in progress and call
    finish with a summary of what is done and what is left (`Driver::wrap_up`). A run ends cleanly instead of being cut.
  - The time limit is checked between turns. A reply already streaming may run up to 3 minutes past it
    (`TURN_GRACE`); a provider that goes silent is caught by the stream stall limit (180 s) and reported as stalled. The
    "stopped responding" message is gone; the stop names the real cause.
  - `get_outline` depth no longer counts single-child wrappers (html › body › div), so one call reaches the content.
  - Tests: `a_run_near_its_budget_is_told_once_to_wrap_up`, `a_stalled_provider_ends_the_run`,
    `outline_depth_passes_through_single_child_wrappers`, `time_limits_read_as_people_say_them`.
- **Still open:** about 80 s of run 3 were outside model requests (tool time). Record each step's milliseconds in the run
  record to see it; repeated identical reads (the same snapshot 2–3×) could be answered from the run's cache.

**Done when** a design request like the active-sessions redesign finishes within its budget with a summary, and the run
record shows where each second went.

## 12. Review card and composer: edges and treatments disagree
Creator, 2026-12-15 ("what happened to the consistent sizing?"), on the AI panel's review card above the composer.
Measured on the 2026-12-15 preview build (1440 wide, dark): every control is 32 px high, Reject/Accept 32, steps toggle
24. The defects are edges and treatments:
- Left edges in one message: reply text 0, card title icon 2, steps chevron 6, card detail text 24; the stopped-early note
  (hourglass) adds another indent.
- One composer row mixes treatments: scope is a filled chip, mode and runtime are bare text controls, Stop is a filled
  button and Send is a bare icon.
Needs Astra: one edge for the message, one treatment for the composer's controls (learnings 3 and 4).

## 13. The canvas stays dark in the Light theme
Cause: every new page is created with a fixed `#1E1E1E` page colour (`crates/vangogh-schema/src/node.rs`, `Node::new`),
and ledger item D-01 deliberately kept the document's colour and only made canvas labels legible (`canvasTheme` turns
the canvas chrome dark on a dark page). The redesign file's only page has that default colour. The light editor boards in
Atelier show a light canvas, so the design was never implemented. Needs a decision with Astra and the creator: a page
colour that follows the theme unless the person sets one, and what happens to existing pages whose `#1E1E1E` is only
the old default.

## 14. Done after the finish (2026-12-15), not yet in Atelier
- "Working…" in the AI chat: a brighter band sweeps left to right while the AI works (`styles/ai.css`, `live-sweep`);
  still under reduced motion.
- Ask AI (Quick Prompt) takes pasted and dropped images, with the composer's attachment rows, 4-image and 5 MB limits,
  and the text-only model warning (`editor/ai/QuickPrompt.tsx`). Its input text starts 7 px left of its other rows
  (pre-existing).
- Run Stop buttons (composer and canvas banner) have a reddish accent: danger text and icon on a danger-tinted fill
  (`.ai-stop`, `styles/editor/feedback.css`).

## 15. Reopening a file starts at "fit everything" (1 % on a long page)
Creator, 2026-12-15: "when I come back to a project, I should see its last view". Cause: the editor kept no view at all;
every open ran `fitPageFirstView`, which fits the whole page (one long column of screens → 1 %). **Fixed:**
`editor/canvas/viewMemory.ts` keeps, per device, each file's last page and each page's view (centre point and zoom,
so a different window size reopens on the same spot); the editor reopens there and fits only a page never seen on this
device, or one whose saved view would show nothing. A `?node=`/`?screen=` link still wins. Tests: `viewMemory.test.ts`.

## 16. Zoomed out, frame labels pile onto the frames above
Creator, 2026-12-15 ("the text is not visible… how Figma does it"). Cause: a label sits 24–28 px above its frame and was
drawn whenever the frame was ≥ 10 px wide (UF2.38a), even when the gap to the frame above was 11 px on screen, so every
label covered its neighbour. **Fixed:** a label also needs its height of room above its frame (`labelRooms`,
`fitsLabel` in `editor/canvas/ScreenHeader.tsx`); a selected frame keeps its label. The 10 px width rule stays.

## 17. A stopped run's reply ends mid-word, and Markdown shows raw
Creator, 2026-12-15 ("why is it stopped at 'All six Ho'?"). Run `…NC1A2K` hit the old 300 s limit while streaming,
which cut the reply; once applied, the panel no longer said why. **Fixed:** items 11's time-limit rule (no mid-stream
cuts); an applied run that stopped early now says so with the stopped-early note (`stoppedAppliedNote`). Replies render
inline Markdown (bold, italic, headings; backticks dropped, no monospace in prose) instead of showing `**`
(`editor/ai/ChatText.tsx`).

## 18. Draft visibility, progress and missing fonts

See the 16 December harness handoff for the Fit
reproduction, staged layers, steering, progress display and font resolution checks.
