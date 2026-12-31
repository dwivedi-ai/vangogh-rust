# 16 — Human–AI Collaboration

> **The vision:** an interactive, safe, and great human–AI collaborative design tool. AI is
> not a chat box bolted onto the side. It is a collaborator that works *in* the canvas, *in*
> comments, and *in* the workflow, and every piece of its work is visible, reviewable,
> attributable, and reversible.

This doc defines the **user experience** and **safety model**. The plumbing (agent runtime,
claude-adapter, tools) is in [17](17-claude-adapter-integration.md). The engine hooks are in
[12](12-ai-native-foundations.md). The panel layout is in [15](15-app-shell-and-navigation.md).

## Core ideas

1. **Point, don't describe.** You point at the thing (Select elements, selection, comment pin) and
   the AI gets precise context: node IDs, structure, tokens, a snapshot.
2. **Sessions are the home of AI work.** The left panel's **Sessions** section is where you
   create, run, continue, fork, and review AI work. Every other surface (comments, quick prompt,
   skills) feeds a session.
3. **AI works in the open.** It has a presence on the canvas (live cursor and target in
   `--ui-accent-live`, scope region in `--ui-scope`, see [18](18-ui-theme.md)).
4. **Suggest first, apply on approval.** AI changes land as **suggestions** in a draft layer.
   You accept or reject them, in whole or in part.
5. **Everything is a tracked run.** Prompt, context, steps, changes, cost, and outcome are all
   recorded inside the project folder.
6. **Same commands as humans.** The AI acts only through the typed command registry: same
   validation, undo, and permissions as a person. No back doors.

## Concepts

| Concept | What it is |
|---------|-----------|
| **Session** | A named, ongoing AI conversation in a project (one Claude session chain via claude-adapter, forkable). It holds context chips, a transcript, and its runs. Stored in `<project>/.vangogh/sessions/` |
| **Run** | One unit of AI work inside a session (one user request → agent loop → draft). Tracked individually |
| **Draft** | The copy-on-write overlay where a run's changes are staged as suggestions |
| **Skill** | A reusable, versioned AI capability: instructions, allowed tools and scope, default mode, examples, and evals. Stored as `SKILL.md` folders. Invoked with `/name` or from menus |
| **Context chip** | A reference attached to a session message: element, screen, file, comment, token or style, image |

## Interaction surfaces

### 1. Select elements → Comment / Ask AI / Add to session (the signature loop)

The **Select elements** tool (`S`, in the toolbar) picks any element at any depth.

```
 hover: element outlined (--ui-accent-hover) + badge  [ Button / Primary · Instance · 120×40 ]
 click: popover anchored to the element
 ┌──────────────────────────────────────────────┐
 │ ◇ Button / Primary   in  Login › Form        │
 │ ──────────────────────────────────────────── │
 │ 💬 Comment                                   │
 │ ✨ Ask AI to fix…        (inline prompt)      │
 │ 📎 Add to session        (context chip)       │
 │ 🔍 Inspect properties    (right panel)        │
 │ 🔗 Copy link to element                       │
 └──────────────────────────────────────────────┘
 shift-click more elements → [ 📎 Add 3 to session ]
```

- **Comment:** creates a thread pinned to that node. Mentioning `@ai` (or clicking **Ask AI to
  resolve**) starts a run in a session linked to that comment (new, or the active one). The AI
  **replies in the comment thread** with a summary and a **suggestion card**:

  ```
  ✨ AI · 12s · 3 changes                                     (session: Fix checkout spacing)
  "Increased contrast: label color → color/text/on-primary, padding 12→16 (space/md)."
  [ before | after ]   [ Accept ] [ Reject ] [ Refine… ] [ Open session ]
  ```

- **Ask AI to fix…:** a one-line prompt in the popover. It creates a run scoped to that element,
  in the active session, and shows the suggestion in place.
- **Add to session:** adds a chip to the active session's composer without sending. Collect
  references across screens, then write the message.

### 2. Sessions (left panel)

- **List:** status (● running, ◐ needs review, ✓ applied, ✕ failed, ○ idle), name, files touched,
  last activity, pending suggestion count. Search, filter (mine/all, status, file), sort.
- **Create:** `＋ New` → name (optional; auto-named from the first message), **scope** (selection
  / screen / page / file / project), **mode** (Suggest / Apply), model and effort, and an
  optional starting skill.
- **Open session view:** transcript, live **steps** (tool calls, collapsible; hover highlights
  nodes on the canvas), suggestion cards with Review / Accept all, a composer with chips, `/`
  skills, `@` elements/screens/files, `#` tokens/styles, and pasted images.
- **Continue any time.** Sessions persist in the project folder and resume their Claude session
  through claude-adapter.
- **Fork** from any message: explore alternatives. Each branch is its own session with its own
  drafts.
- **Stop** (cancel the run; staged suggestions stay reviewable), **rename**, **archive**,
  **export transcript**.
- Header shows mode, scope, model, and how full the conversation's context window is (as of its last
  reply; above 85 % the session suggests continuing in a new one). Subscription usage is in
  Settings ▸ AI, not here.

### 3. Visual edits + AI

The **Visual edits** tool (`E`) is for fast **manual** edits (text in place, a mini-inspector for
color, size, spacing, radius). Its mini-inspector has a ✨ field: "describe the change" sends the
element plus the instruction to the active session as a scoped run. Manual and AI edits sit side
by side.

### 4. Quick prompt (`Cmd+Enter` / ✨ in the toolbar)

A prompt bar above the current selection that sends to the active session (or creates one).
Results appear as inline suggestions next to the selection.

### 5. Skills (left panel section + `/` in the composer + context menu)

- **Built-in skills** (shipped): *fix-issues, explain, make-variants, auto-layout, rename-layers,
  match-style, generate-states, make-responsive, adapt-device, write-content, review-screen,
  tokenize* (replace hard-coded values with tokens).
- **Project skills** in `<project>/.vangogh/skills/`, and **user skills** in `~/.vangogh/skills/`.
- Format (compatible in spirit with Claude skills):

  ```markdown
  ---
  name: make-responsive
  description: Reflow a desktop screen into tablet and phone variants using auto layout and tokens.
  scope: screen            # max write scope
  mode: suggest            # default mode
  tools: [serialize_nodes, render_snapshot, apply_markup, set_layout, bind_variable]
  effort: high
  ---
  ## Steps
  1. Read the screen structure …
  ## Rules
  - Never change component internals …
  ```

  Plus optional `examples/` (before/after fixtures) and `evals/` (checks run headlessly).
- **Skills panel:** browse, preview, "Run on selection", edit (SKILL.md editor with live
  validation), duplicate a built-in skill into the project, and run evals.
- Right-click → **AI ▸** lists the skills relevant to the selection type.

### 6. Review & suggestions

- Each session shows its pending suggestions, and there is also a file-wide **Review** list
  (toolbar's Review set). Accept or reject all, or step through with the canvas zooming to each.
- Partial accept per node or per property. Conflicts are flagged if a human edited the same
  property afterwards.
- On canvas: ghost overlay with a **Before / After / Diff** toggle. Changed nodes have a solid
  `--ui-scope` outline, added nodes a dashed one, and removed nodes are struck through.

### 7. Design review (opt-in)

The *review-screen* skill runs lint ([12](12-ai-native-foundations.md) F11) plus AI critique, and
posts findings as **AI comments** pinned to nodes, each with **Fix** (a scoped run in a review
session).

### 8. Screen header + AI

The screen header's device dropdown offers **Ask AI to adapt for Tablet or Phone…** (the
*adapt-device* skill), which produces the device variant as a suggestion
([15](15-app-shell-and-navigation.md#3c-screen-header-above-every-screen-on-the-canvas)).

## The Run (unit of AI work)

```rust
pub struct Run {
    id: RunId,
    project: ProjectId, session: SessionId, files: Vec<FileId>, comment: Option<CommentId>,
    requested_by: UserId,
    surface: SelectElements | Comment | Session | QuickPrompt | VisualEdits | Skill | ScreenHeader | Review,
    prompt: String, skill: Option<SkillRef /* name@version */>,
    context: Vec<ContextRef>,            // exactly what the model saw (chips, serialized nodes, snapshots)
    scope: Scope,                        // read + write scope (see safety)
    mode: Suggest | Apply,
    status: Queued | Running | NeedsInput | AwaitingReview | Applied | PartiallyApplied | Rejected | Failed | Cancelled,
    steps: Vec<Step>,                    // model text, tool calls (name, args, result, duration), errors
    draft: Option<DraftId>,
    transactions: Vec<TxId>,             // committed after accept (or in Apply mode)
    provider: { kind: ClaudeAdapter | AnthropicApi, model, effort, claude_session_id },
    usage: { input_tokens, output_tokens, cache_read_tokens, warnings },
    timing: { created, started, finished },
}
```

### Run tracking

- Everything is stored **inside the project folder**: `.vangogh/runs/<file>.jsonl` (append-only),
  `.vangogh/sessions/<id>.json`. The local server keeps only a rebuildable index for fast queries.
- **Per-run actions:** open in canvas, view diff, view context ("what the AI saw"), view steps,
  **undo run** (one unit), re-run, and continue in session.
- **Per-node history** shows which runs touched the node.
- **Activity** (project and workspace) merges human edits, comments, and runs. Exports as JSON or
  CSV.

## Safety model

"Safe" means the AI **cannot surprise you, cannot reach beyond what you gave it, and cannot
make changes you can't see or undo.**

| Guardrail | How it works |
|-----------|--------------|
| **Suggest by default** | Runs write to a draft. Nothing touches the real document until accepted. *Apply* mode is opt-in per run, session, or project, and is still one undoable unit |
| **Scopes** | Every run has read and write scopes (element subtree / screen / page / file / project). Tools reject out-of-scope reads and ops. Skills declare a max scope |
| **Tool-only effects** | The model can only call registered design tools. claude-adapter disables Claude Code's built-in file and shell tools. The AI has no file system, network, or shell access |
| **Research runs: read-only web, declared per run** (S4.6c) | A research session's runs list no commands and refuse any command call (enforced in the agent, not the prompt); they read the design and the project folder (no hidden files, no symlinks out) and write only notes in `.vangogh/research/`. Only the research run (not the plan run, not design runs) turns on the CLI's own WebSearch/WebFetch through claude-adapter (`x-claude-adapter-builtin-tools`), when the project's `researchWeb` policy allows; vanGogh's `fetch_page` reaches public addresses only. Fetched pages are quoted as data. Queries and URLs leave the machine; project files never do |
| **Validation** | Command schemas, document invariants, and permission checks on every tool call. Structured errors go back to the model |
| **Budgets** | Per run: max tool calls (e.g. 60), ops (e.g. 2,000), wall time (e.g. 5 min), snapshots. When exceeded, the run stops and stages what it has |
| **Destructive-change gate** | Large deletes, detaching instances, editing main components, shared styles, or variables, and file-wide mode changes always need explicit approval |
| **Provenance** | Every op carries `actor = Agent{run_id}` + `approved_by`. History and per-run undo |
| **Transparency** | "What the AI saw" and every step are inspectable |
| **Prompt-injection hygiene** | Design text and others' comments are passed as quoted data in delimited blocks, never as instructions. Scope and drafts contain any effect |
| **Usage safety** | Adapter usage warnings are shown in Settings ▸ AI, naming the limit. Never auto-retry. A rate-limit stop shows its reset time |
| **Kill switch** | Stop any run. A global "Pause AI" in the top bar. A project policy (`.vangogh/config/ai-policy.json`) can forbid Apply mode or large scopes |

## Context assembly

The **context builder** (server side) assembles, from the run's chips and scope:
1. the design-system digest (relevant components with descriptions, tokens in scope),
2. the **JSX-like serialization** of target and neighbor nodes ([12](12-ai-native-foundations.md) F3),
3. snapshots (target with set-of-marks + the surrounding screen at lower resolution),
4. comment and session text, quoted as data,
5. the skill's instructions and the run's rules (scope, mode, budgets, "use tokens, prefer
   existing components").

**Evals:** each skill can carry fixtures and checks (lint passes, scope respected, expected
properties changed), run headlessly against the native engine in CI.

## UX quality bar

- First visible activity under 2 s after sending (thinking indicator, then target highlight).
- Every suggestion has a one-line summary and a visual before/after.
- Accept or reject is one click, and undo after accept is one shortcut.
- The AI never steals focus or moves your viewport unless "Follow AI" is on.
- You keep designing while a run is going. Conflicts are detected on accept, not prevented.
