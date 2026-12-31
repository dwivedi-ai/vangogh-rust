# vanGogh screen specification

These documents describe the redesign of vanGogh for **one person on one machine**.
Local links reopen a file, layer or review on that machine. Keep local authorship, run attribution
and multiple tabs. Hosted accounts, sharing permissions, collaborator presence and human
mentions are outside this release.

Use three separate kinds of evidence when handing a screen to engineering.

| Question | Where to check |
|---|---|
| What should the screen do? | Screen IDs, states and journeys below. “Now” and change tags describe the starting audit and may predate fixes. |
| What has been designed? | Inspect the saved frames and the [handoff review](../notes/2026-12-12-design-handoff-review.md). Dark, Dark high contrast and Light examples exist. Check Default and Compact density, focus and narrow layouts independently. |
| What can a user run? | See the [Linux release candidate](../local-release.md) and [verification record](../notes/2026-12-12-astra-progress.md). The current editor already supports project assets, guidance, runtime selection and review recovery. A frame alone cannot establish implementation or accessibility. |

## Editable designs

The local development workspace contains the editable **test / t1** document. These links
require that workspace running on port 7410. The file stays outside source control.

| Surface | Open in the editor |
|---|---|
| Runtime and status | [Dark](http://127.0.0.1:7410/files/01M9FKCNGK8A97VZ1ET0E6VA3X?node=355%3A1) · [Light](http://127.0.0.1:7410/files/01M9FKCNGK8A97VZ1ET0E6VA3X?node=355%3A65) · [Compact high contrast](http://127.0.0.1:7410/files/01M9FKCNGK8A97VZ1ET0E6VA3X?node=356%3A1) |
| S-01 Welcome | [AI off](http://127.0.0.1:7410/files/01M9FKCNGK8A97VZ1ET0E6VA3X?node=355%3A107) · [With composer](http://127.0.0.1:7410/files/01M9FKCNGK8A97VZ1ET0E6VA3X?node=77%3A172) |
| App shell | [S-03 Home](http://127.0.0.1:7410/files/01M9FKCNGK8A97VZ1ET0E6VA3X?node=77%3A2) · [S-10d Import](http://127.0.0.1:7410/files/01M9FKCNGK8A97VZ1ET0E6VA3X?node=356%3A43) · [S-13 AI settings](http://127.0.0.1:7410/files/01M9FKCNGK8A97VZ1ET0E6VA3X?node=325%3A1) |
| A-07 Review | [Payment](http://127.0.0.1:7410/files/01M9FKCNGK8A97VZ1ET0E6VA3X?node=330%3A1) |

The theme (`@vangogh/ui/theme.css`) starts with the
[exported CSS variables](../../packages/ui/src/theme/design-system.css). Set `data-theme`
on the document root to `dark`, `light` or `dark-high-contrast`. Append a space and
`compact` for compact density. Size and spacing numbers need units, for example
`gap: calc(var(--space-stack) * 1px)`.

After saving token changes, regenerate from the repo root and review the diff.
The CSS exporter approximates automatic line height with 1.2 and omits label casing.
Apply uppercase to section labels in the component stylesheet.

```sh
cargo run -p vangogh-cli --bin vangogh -- tokens export .dev-workspace/test/t1.vangogh \
  --format css --out packages/ui/src/theme/design-system.css
```

## Files

| File | Covers |
|---|---|
| [00-foundations.md](00-foundations.md) | Requirements that hold on every screen, and the shared components with the states each needs |
| [01-app-shell.md](01-app-shell.md) | Everything outside the editor: sidebar, Home, All files, Starred, Project, Activity, Trash, Screens, Settings, the command palette, dialogs, the first-run and server-down screens |
| [02-editor.md](02-editor.md) | The design editor: top bar, toolbar, left panel (pages, layers, assets, libraries, variables), right panel (every property section), the canvas and its overlays, editor dialogs |
| [03-ai.md](03-ai.md) | Every AI surface: the AI panel, **the composer**, **the runtime and model picker**, the run transcript, review, comments to AI, quick prompt, skills, research, external agents, AI settings |
| [04-build-notes.md](04-build-notes.md) | Measured baselines, profiling questions, response targets and replay checks |
| [05-journeys.md](05-journeys.md) | The tasks a person does from start to finish, across screens, and what each must feel like |
| [06-system.md](06-system.md) | What the AI system itself must do for these screens to be honest, and what it does today |
| [07-evidence.md](07-evidence.md) | Where the requirements come from: the products, guidelines and research behind them, and what wasn't verified |
| [08-project-harness.md](08-project-harness.md) | Project layout, assets, research, memory, native runtime capabilities and verification |

## How to use this

- Every screen has an ID (S- for the app shell, E- for the editor, A- for AI). Designs and the build
  refer to screens by ID.
- **States** lists every state a screen must cover. A design is complete when each state is covered.
- **Make it** lists the requirements that change today's behaviour.
- Use realistic content, including the long cases (very long names, hundreds of layers, a 40-step
  run), since those are where layouts break.
- Tags:

  | Tag | Meaning |
  |---|---|
  | **[new]** | doesn't exist yet |
  | **[server]** | needs backend work as well as UI |
  | **[cut]** | exists today but should be removed (dead, fake, or misleading) |

- [00-foundations.md](00-foundations.md) lists the shared components; the same component must
  behave the same on every screen.
- **A screen is designed when** every state in its States list is covered, each state in the
  inventory (00) that can occur there is covered, it works by keyboard alone, and the journeys
  that pass through it (05) work end to end.
- **A screen is built when**, as well as matching its design: its commands are in the palette, its
  actions can be undone or are in the confirm list (00), it meets the response targets (04), and
  it records the events its measures need (below).

## Principles (apply to every screen)

1. **Nothing fake.**
   - A control either works or isn't there.
   - Offer Copy local link where a destination exists. Hide unfinished actions. Offer a theme only when the running app can apply it across the shell and editor.
   - For something that is coming, show it at most as a one-line note, never as a disabled control.
2. **Every state is designed.**
   - The inventory is in 00: loading, error, empty (first use and no results), partial, offline, read-only, too long, changed elsewhere.
   - A disabled control always says why: as a tooltip on desktop, and as inline text when it blocks a task.
3. **Actions are visible where the thing is.**
   - Every row and card has a visible ⋯ on hover, on focus, and always on touch.
   - Right-click is a shortcut to that menu, never the only way in.
   - Rename is offered in the menu and on F2, not only on double-click.
4. **One component per idea.**
   - A run looks the same in the transcript, a comment thread, the review panel and the canvas bar. Only its size changes.
   - A file looks the same on Home, Starred, Project and All files.
5. **Say what the AI will do, and what it did.**
   - Before a run: what it may change (scope), where the request will go (route), which model runs it, what it will design from, and whether its changes will wait for review or apply at once.
   - After a run: what changed, on which layers, what it used, what was checked, and how to undo it.
6. **Calm chrome, loud content.**
   - The interface recedes and the design being edited stands out.
   - Colour signals state only (see 00).
   - Calm never means hidden: the current state of a thing is visible without hovering.
7. **Fast feels designed.**
   - Show the result of an action immediately, and reconcile with the server after.
   - Content that loads later must not make the layout jump.
   - An expert tool is judged on speed before looks. When the two conflict, speed wins.
8. **Name the recovery action.** Distinguish cancelling a pending decision, Undo in the editor, Undo run and restoring a file from Trash. Confirm permanent deletion and destructive acceptance by keyboard or pointer. Native file and network effects have separate recovery rules.
9. **The person is in control the whole time.** They never wait for the AI, and can stop it, redirect it, correct a part of what it did, or take over, at any moment. The AI never takes the view or the focus.
10. **Show, don't ask.** Where a choice is about how something looks, show the options in place (a preview on hover, directions side by side) instead of describing them or asking a question.
11. **Don't use a model for what a rule can do.** A fix that is known, a change that repeats, a value that matches a variable: these are instant, free and exact.
12. **Checked, not claimed.** vanGogh reports what it measured in the document. It doesn't repeat a model's account of its own work, and it doesn't treat a model approving a picture of its work as a check.
13. **Keyboard complete.** Every command has a key or a palette entry, and the interface teaches the keys where the commands are used.

## Where vanGogh stands

Good specifications disagree with each other, so this one says which side it takes.

| Question | vanGogh's answer |
|---|---|
| Does the AI write straight into the file, or stage its work? | **Stage.** Other tools write directly and offer an undo. Review is what vanGogh is for |
| Chat beside the canvas, or prompts on the canvas? | **Both, one component.** On the canvas for a quick edit at the selection; the panel for a long piece of work |
| One answer, or several? | **One for an exact request, three on request for a matter of taste.** Never more by default |
| Does the AI ask questions? | **Rarely, briefly, and it can always be skipped.** It guesses on small things and asks on large ones |
| Does the AI check its own work by looking at it? | **No.** Measured checks (the design check, layout, structure) decide; a second look is shown to the person as notes |
| Does the AI fix what a second look finds? | **Not on its own.** It lists; the person decides |
| When may the AI apply without review? | **Only under a rule a person set**, offered after a record of accepted work, never for deletions |
| Whose edit wins when both changed the same thing? | **The person's** |
| Are requirements decided by data or by judgement? | **Craft by judgement, speed and task success by measurement** |
| Onboarding? | **None.** A usable file at once, and things explained when they first happen |
| Words or hands? | **Both, and each for what it is good at.** A one-off change to one thing never needs a prompt. A change to many things, a repeated change, or one easier to say than to do can always be asked for. What the AI makes is always an ordinary layer that can be edited by hand and pointed at in the next request |
| Review change by change, or as a whole? | **As a whole first.** The unit of review is the run, titled by what was asked, and the quickest path is to accept it and fix by hand, or to edit the suggestion before accepting. Per-layer and per-property choices are there for when a run is mostly right |
| Rough or finished? | **Rough for exploring, finished for accepting.** Directions for a layout can be asked for as sketches. Nothing half-done is offered as done |
| Design branching and merging? | **Not built.** Versions, compare, and bringing back parts cover the need without merge conflicts |

## Priorities

Everything here is wanted. This is the order.

| Order | What | Why first |
|---|---|---|
| **1. The loop** | A-02 Composer, A-06 Run card, A-07 Review, A-08 Quick prompt, A-05 Transcript, A-19 While a run works, E-10 Canvas | This is the product: ask, watch, review, undo. Everything else is judged by whether this is excellent |
| **2. Trust** | the contract in 03, the receipt and checks on A-06, history (E-20), scoped recovery (00), S-14 Notifications | The promises have to be true and visibly kept before more is built on them |
| **3. No model needed** | A-16 Instant fixes, E-15 Design check, the previews and provenance in E-07 | The cheapest large gain: instant, free, exact |
| **4. Taste** | A-18 Directions, references and the library picker (A-02), Brief and Memory (S-06b), A-17 Questions and plans | Most requests are taste; this is what makes results feel like this project and not like every other |
| **5. The editor's craft** | E-07 Design tab, E-03 Layers, E-01, E-02, the response targets (04), keyboard (00) | Daily use lives here |
| **6. The shell** | S-01 to S-13 | Needed, well understood, and least particular to vanGogh |
| **Later** | A-15 Design autocomplete, A-20 Goals, E-09 Prototype, handoff in E-08 | Each waits on something above, or on evidence that it is wanted |

**Not doing:** branching and merging of files; an AI that chats about the project without a
document open; several AI writers on one screen at the same time; a marketplace for skills;
anything that makes the AI's work harder to undo than a person's.

## How we know it is good

**The measure that matters most:** the time from a person deciding what they want to an accepted
result that is on their design system.

| Measure | What it tells | Event it needs |
|---|---|---|
| Time from request to accepted result | the whole loop | request sent, result decided |
| Time to the first visible change | whether waiting feels alive | request sent, first change shown |
| Share of runs accepted whole / in part / rejected / undone | what people did with results. **Not a measure of quality:** a high acceptance rate tracks how productive people feel, not whether the work was right | each decision |
| Time spent looking before a decision, against the size of the run | whether review is happening or being skipped | review opened, decided |
| Share of accepted runs edited by hand within a few minutes | whether "accepted" meant "good enough to fix myself" | an edit to a run's layers after accepting |
| Requests per accepted result | how many tries a thing takes | request, decision, same target |
| Share of results on the system | grounding | bound against typed values per run |
| Share of design-check problems a run adds / removes | quality | the check before and after |
| Share of "noticed" items acted on | whether the second look is worth showing | noticed shown, fixed |
| Share of questions answered / skipped | whether the AI asks at the right times | question shown, answered, skipped |
| Share of directions kept, and which | whether alternatives differ in ways people want | directions shown, kept |
| Stops, and how soon after starting | whether people can see where a run is going | stop, time since start |
| Times a person's edit was overwritten by the AI | must be zero | conflict resolved against the person |
| Time from first launch to first accepted change | whether starting is easy | first launch, first accept |
| Response times by kind (04) | whether it feels fast | per interaction |

These are proposed local measurements. Record the available events and flag missing data.
Keep this separate from the context sent to a selected AI service.

**Tested on experts, over time.** A design tool is used all day for years. First-use tests reward
the wrong things. The tests that count are people who know the tool, after a week or two with a
change, timed on real tasks.

**Judged by people, not numbers:** whether a result looks good. A panel of people choosing between
results, blind, is the test for taste. A model scoring designs is not used as proof.

## Decided

| Question | Decision (updated 2026-12-12) |
|---|---|
| Who owns the workspace? | One local user. Local tabs share the file and its drafts. No multiplayer or hosted accounts. |
| What travels with a project? | Native `.vangogh` files, `assets/`, the manifest and project knowledge. See [08](08-project-harness.md). |
| Which tools can agents use? | Each runtime retains all its native capabilities. vanGogh adds design tools. Claude Code and Codex can be available together, with the user choosing which one runs each request. |
| Review keys | Tab and Shift+Tab navigate. Enter or Space activates the focused decision. Esc leaves review. Every path uses the same destructive confirmation. |
| Voice, and reviewing on a phone | **Set aside.** Dictation into the composer stays in the spec as optional |

## Open questions

1. **One conversation per place, or per goal?** The research favours a thread that belongs to a
   screen, so every follow-up about Login sees the earlier Login work. This spec keeps sessions
   as they are (a conversation with a goal) and shows the place on the route line. To be worked
   out together.
2. **Offer directions after a rejection?** The spec offers "Try 3 directions" before sending, and
   after two rejections of the same request.
3. **How many directions at once?** The current comparison shows two previews. Test a third direction against review effort, provider capacity and memory before increasing the default.

## Feature → screen map

Every feature, the screen that owns it, and where else it shows up.

### Workspace and files

| Feature | Owner screen | Also reachable from |
|---|---|---|
| Local server connection and uncertain save status | S-00 Server gate | every screen (banner) |
| First run / empty workspace | S-01 Welcome **[new]** | |
| Navigation, project list | S-02 Sidebar | ⌘K palette |
| Recent files, filter, sort, grid/list | S-03 Home | |
| All files without the 50-file cap | S-04 All files **[new][server]** | palette |
| Starred files | S-05 Starred | file ⋯ menu |
| Needs-you strip (active sessions, waiting reviews) | S-03 Home | AI status indicator in the editor |
| Recent screens | S-03 Home | |
| Project files, assets, sessions, components, skills, activity and settings | S-06 Project | sidebar |
| Project AI policy, design-sense rules (the server supports them; there is no UI yet), devices, lint rules | S-06 Project › Settings | editor AI panel ⋯ |
| Activity (runs and comments), export as JSON/CSV, run detail, undo a run, show version | S-07 Activity | Project › Activity |
| Trash: restore, delete forever, empty | S-08 Trash | Settings › Storage |
| Notifications: runs finished, questions, library updates | S-14 Notifications **[new]** | editor bell, operating system |
| A file's screens: grid, group, multi-select, export, add to session | S-09 Screens | file ⋯ menu, editor File menu, palette |
| Create project / file, import, open folder, open codebase | S-10 Create and open dialogs | Home, sidebar, palette, empty states |
| Search and run anything | S-11 Command palette | ⌘K everywhere, the editor included |
| Confirmations | S-12 Confirm dialog | |
| Profile, appearance, AI, toolbar sets, devices, keyboard, fonts, storage, about | S-13 Settings | |

### Editor

| Feature | Owner screen | Also reachable from |
|---|---|---|
| File name, rename, page switch, save state, connection | E-01 Top bar | |
| Main menu (File / Edit / View / Object / Text / Arrange / Vector / Preferences / Help) | E-01 Top bar | palette |
| Tools, tool sets | E-02 Toolbar | Settings › Toolbar |
| Pages | E-03 Layers panel | top-bar page switcher |
| Layers tree: search, rename, lock, hide, reorder | E-03 Layers panel | canvas |
| Components and libraries in use | E-04 Assets panel | |
| Libraries: publish, updates, swap | E-05 Libraries dialog | Assets, notifications |
| Variables, collections, modes, import/export of tokens | E-06 Variables | Design tab with nothing selected |
| Every property of the selection | E-07 Design tab | |
| Codegen, CSS, SVG, layer history | E-08 Inspect tab | |
| Prototype links | E-09 Prototype tab **[new][server]** | |
| Page settings, local styles and variables | E-07 Design tab (nothing selected) | |
| Canvas, selection, handles, guides, rulers, grids | E-10 Canvas | |
| Context menu | E-11 Canvas context menu | layers |
| Screen headers, device switch | E-12 Screen header | |
| Text editing, vector editing, image crop | E-13 Edit modes | |
| Comments | E-14 Comments | top bar, C key |
| Design check (lint) and on-canvas markers | E-15 Design check | View menu |
| Export | E-16 Export dialog | ⌘⇧E, the Design tab's Export section |
| Find and replace | E-17 Find | ⌘F |
| Batch rename | E-18 Batch rename | ⌘R on several layers |
| Missing fonts | E-19 Missing fonts | top bar |
| Version history, compare, bring back a part | E-20 Versions | File menu, run card "Show version" |
| Where a value comes from; previews on hover; editing many at once | E-07 Design tab | |
| Ready-to-build marks, changes since, copy for a coding agent | E-08 Inspect › Handoff **[new][server]** | Screens |
| Shortcuts | E-21 Shortcuts panel | Help menu, palette |
| Status messages, undo toasts, Lens capture progress | E-22 Status line | |
| Frame presets | E-23 Frame presets | F tool |
| Trashed or demo file | E-24 Read-only and trashed file | |

### AI

| Feature | Owner screen | Also reachable from |
|---|---|---|
| AI status, running count, review count, pause | A-01 AI status indicator | top bar |
| Sessions list, search, archive, fork, continue in a new session | A-03 AI panel › Sessions | Home, Project › Sessions |
| Composer: prompt, @mentions, /skills, images, attached layers, scope, send/stop, queueing | A-02 Composer | quick prompt (compact) |
| Runtime, model and supported options per request | A-04 Runtime and model picker | Settings › AI (defaults) |
| Run transcript: thinking, tools, text, outcome | A-05 Transcript | |
| Run card in every state | A-06 Run card | transcript, comments, review panel, canvas bar |
| Review: the canvas bar, before/after, per-layer and per-property accept, gated deletes | A-07 Review | the AI status indicator's review count |
| Undo of a review decision | A-07 Review / E-22 Status line | ⌘Z, the run card |
| Verification (lint delta) and fixes | A-06 Run card | Review panel |
| Context use, handoff | A-05 Transcript | |
| Quick prompt at the selection | A-08 Quick prompt | ⌘↵, context menu, toolbar |
| Visual edits ✨ prompt, element popover, screen-header AI | A-08 Quick prompt | canvas |
| Comments to AI (`@ai`), code runs, fix all | A-09 Comments and AI | |
| Skills: list, run, edit, create | A-10 Skills | context menu, `/` in the composer |
| Research: form, plan, progress, notes | A-11 Research | `/research`, the AI panel's + menu |
| External agents (MCP, Claude Code, Codex) working in the file | A-12 External agent runs | |
| Provider, usage, defaults, budgets, pause | A-13 AI settings | the AI status indicator |
| Usage limits and rate limits in the editor | A-14 Usage and limits | composer, AI status indicator |
| Where a request goes and how big it is (route) | A-02 Composer | quick prompt |
| References, and what to design from (library picker) | A-02 Composer | Project › Settings › Brief, Design system |
| What a run used, touched and was checked for (receipt) | A-06 Run card | Activity run detail |
| Things a second look noticed | A-06 Run card | Review panel |
| Conflicts between the person's edits and the AI's | A-07 Review | Design tab |
| Instant fixes, "apply to the other screens" | A-16 Instant fixes **[new]** | Design check, after any run |
| Questions from the AI, and plans to approve | A-17 Questions and plans **[new][server]** | Notifications |
| Directions (two previews in the current build) | A-18 Directions | composer chip, any run's ⋯ |
| Editing, steering and dropping parts while a run works | A-19 While a run works **[new][server]** | canvas run marker |
| Goals across several screens | A-20 Goals **[new][server]** (later) | |
| Design autocomplete | A-15 **[new][server]** (later) | |
| Brief and explicit decisions | S-06b Project › Settings | run card receipt |
| Sending several comments to the AI as one request | E-14 Comments | A-09 |
