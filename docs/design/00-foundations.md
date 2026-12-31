# 00 — Shared requirements

These are redesign requirements. A design variant does not establish that a feature has shipped.
Preserve the pixel mark, Geist hierarchy, warm primary action and distinct working and review states.

## Global requirements

### Themes and display
- Design for **Dark, Dark high contrast and Light** at **Default and Compact** densities. Compact
  tightens spacing throughout the shell and panels while preserving target sizes and legibility.
- For a boundary needed to identify a control or state, require at least **3:1** against adjacent
  colours. Use **#666D89** in Dark (3.85 on canvas, 3.62 on surface, 3.32 on raised) and **#898479**
  in Light (3.42, 3.72, 3.21) for the strong edge. Retain the passing Dark high contrast edge.
  Decorative dividers can stay quiet. These are [opaque token comparisons](../notes/2026-12-12-design-handoff-review.md),
  not screen-level certification.
- Prove a component in all six combinations before duplicating screens. Show a narrow Compact shell
  with long project and model names. Tab through sidebar, runtime, content and **Keep file**, including
  at 125% zoom. Check clipped focus rings and outside strokes separately. Audit recurring 12–14 px
  labels through their text styles and density bindings before replacing direct values.
- Keep side panels fixed and resizable. **Minimize UI** collapses them with tools one click away.

### Response
The numbers are in [04-build-notes.md](04-build-notes.md). The rules:
- Every action shows its result immediately, and corrects itself if the server disagrees. A
  person's own edit never shows a spinner.
- Anything that takes longer than a moment shows that it is working; anything long shows progress
  and can be cancelled.
- A loading indicator waits briefly before appearing, and once shown stays long enough to read, so
  fast responses don't flicker.
- Content that loads later must not make the layout jump.
- Animations can be interrupted, and never delay input.
- Actions done many times a minute by keyboard (moving through layers, nudging, switching tools,
  stepping through changes in a review) have no animation at all.

### State is visible without hovering
- A non-default value, an override, or an active mode is shown in place. It is never visible only
  in a tooltip or behind a click.
- Every value shows **where it comes from**: typed by hand, bound to a variable, from a style, set
  on the main component, overridden on this instance, or mixed across the selection. Each of these
  must be distinguishable at a glance, and each leads to its source.

### No hidden modes
- Anything that changes what a click, a drag or a key does (the active tool, comment mode, review,
  text editing, a locked scope, following the AI) is shown, all the time, where the person is
  looking: at the pointer or the selection, not only in a far corner.
- A key or gesture means the same thing everywhere. Where two things behave differently, they look
  different.
- A temporary state is held, not switched: holding a key shows Before, and letting go returns.
- Things that act differently look different; things that look the same act the same.

### The state inventory
Every screen and component covers each of these that can occur:

| State | Must show |
|---|---|
| Loading | a placeholder in the shape of the content |
| Error | what failed, in plain words, and **Retry** |
| Empty, first use | what this place is for, and one action that fills it |
| Empty, no results | what was searched or filtered, and a way to clear it |
| Partial | what loaded, and what is still coming or failed |
| Local server disconnected | “Local server disconnected. Editing paused.” Keep the visible draft and offer Retry connection. |
| Read-only or not allowed | why, and how to get access if there is a way |
| Too long, too many | truncation with the full value reachable; lists that scroll or page |
| Changed elsewhere | Identify the revision and source (another local tab, disk, AI or library). Preserve the caret and manual edits. Flag conflicting proposals for review. |

Keep first use, no results and errors distinct.

### Independent status labels

| Signal | Examples and behavior |
|---|---|
| Local connection | Connecting, Connected, Reconnecting, Disconnected. Internet access is separate. **Reconnected** confirms the local connection only. |
| Document or decision | Saving, Saved, Pending decision, Applying, Refused. If a reply was lost, show “Checking whether your last change was saved…” until a fresh document and run state settle it. Preserve draft text. Never resend automatically. |
| AI and review | Show availability per runtime and counts by state. “Working · 1” and “To review · 2” can coexist. A saved file can also show “Codex · Sign in”. |

The [sync client](../../packages/engine/src/sync.ts) refuses new requests while disconnected.
Keep inspection available where possible. No promise of queued editing or a saved result before confirmation.

### Undo before confirm

Name the operation and its lifetime. Pointer, keyboard, palette, bulk actions and automatic apply
use the same safety checks. A disabled action explains why. Keep a timed action reachable by
keyboard, pause dismissal on focus or hover and announce when the action is no longer available.

| Action | Control and lifetime |
|---|---|
| Canvas edit, including deleting a page or layer | **Undo** / **Redo** in this editing session. Group a batch or each accepted transaction into one step. A resumed connection may retain the stack. Never rely on it after closing a tab or restarting. |
| Accept or reject during the grace period | **Undo decision** cancels this tab’s pending send. Once sent, wait for confirmation. On reload use the server’s decision and remaining proposal. |
| Confirmed rejection | No canvas edit to undo. **Restore suggestion** requires retained proposal data. Hide it when unavailable. An activity record alone cannot restore a discarded draft. |
| Applied AI edits, including partial acceptance | **Undo run** uses the recorded inverse and checks for newer edits, including after restart when evidence survives. Preserve conflicts. **Bring back** undoes that reversal in the current editing session. |
| Restore version | **Undo restore** in this session. Saved versions remain available across restarts while retained. |
| Stop a run | Stop execution. Keep any saved proposal for review. **Reject** explicitly discards proposed changes. |
| Move file or project to Trash | **Restore** from Trash survives closing and restart until permanent deletion. A shortcut in the immediate message uses the same restore action. |
| Remove linked project | **Open folder** links it again. Contents stay on disk. |
| Delete thread or reply, delete forever, empty Trash, delete a folder on disk | No canvas Undo. Require S-12 confirmation naming the item, count or path, with the safe action focused. |
| Native file writes, commands and integrations | Canvas Undo cannot reverse them. Identify the external effect and only offer recovery that the native tool supports. |

AI suggestions removing **any screen** or **at least the project threshold of layers** require explicit
approval in review, even in Apply mode. Show the affected screens or count before confirmation.
Keep conflicting properties out of bulk acceptance. **Keep mine** rejects only the selected proposal
piece. The server rechecks against the current document. See [review](03-ai.md) and S-06b.

### Keyboard
- Every command can be reached by keyboard, and every command is in the command palette (S-11).
  A new feature isn't done until its commands are registered there.
- Every control shows its shortcut where it is used: in its tooltip, its menu row and the palette.
- vanGogh never takes over a shortcut the operating system or browser owns.
- Single-key shortcuts (V, R, T and the rest) can be remapped and can be turned off, and never
  fire while typing.
- Shortcuts are shown for the person's platform and keyboard layout, and don't depend on a
  character that some layouts can't type without an extra key.
- When a dialog, popover or palette closes, focus goes back to where it was.

### Every drag has another way
Anything done by dragging can also be done without it: numeric fields for position and size, arrow
keys to nudge, menu commands to reorder and to move to another parent, click-to-place for
connections. While dragging:
- places that accept the drop show it, and places that don't say so;
- lists scroll when the drag reaches their edge;
- several dragged items show their count;
- a drop that fails returns to where it started;
- what was dropped stays selected;
- a gesture that deletes or commits takes effect when it is released, and can be cancelled by
  moving back before letting go.

### Accessibility
- The app shell and all controls meet **WCAG 2.2 AA**. That includes the minimum target size, focus
  that is never hidden under a floating bar, and the shell reflowing in a narrow window.
- Every interactive element is reachable and usable by keyboard, and keyboard focus is clearly
  visible.
- Screen readers get names for every icon-only control and live announcements for outcomes (a run
  finished, a save failed), not for every streamed word.
- A label on screen and the name a screen reader hears are the same words.
- With reduced motion, animations are removed or reduced to steps.
- A disabled control can still take focus, so its reason can be read by keyboard and screen reader.
- **The canvas** is a two-dimensional drawing and can't itself be made fully accessible. The
  position vanGogh takes: everything on the canvas is also reachable through the layers tree and
  the Design tab, both fully keyboard and screen-reader usable, and the AI can be asked to make any
  change by name.

### Behaves like the web
- What you are looking at is in the address: the file, page, selected layer, open run, open
  thread, tab, filter and setting. Local links reopen it on the same machine. They grant no access elsewhere.
- Navigation uses real links, so opening in a new tab works everywhere.
- Back and Forward work, and return to the same scroll position.
- Paste is never blocked, and zoom is never disabled.

### Limits are visible
When something is close to a limit (file size, memory, AI usage, a session's context, an approved
research plan), the person sees it before the limit, sees what is using it, and has a way out. Nothing is
lost silently at a limit.

### Words
- Names are fixed and used everywhere: project, file, page, screen, layer, component, instance,
  variable, style; session, run, changes, review, accept, reject, undo, scope, direction.
- A label is a verb and what it acts on ("Accept 5 changes", "Delete forever"), in sentence case.
- A menu item or button that opens something that asks for more ends in "…".
- **An error says what failed, why if known, and what to do next.** It is shown where the problem
  is, it never blames the person, and what they typed is kept. The technical detail is available
  behind "Details", with Copy.
- Numbers, dates and times follow the person's locale. Times a person will wait for are relative
  ("in 12 min"); times they will look up are absolute.
- Layouts allow for text that is much longer than the English (translation, long names).
- vanGogh's own interface text never speaks as "I". What the model wrote is shown as the model's
  message and looks different from vanGogh's own text.
- No message says a thing happened unless it was checked (see "Checked, not claimed" in the README).

### Colour meaning
Colour carries meaning only for these states, and each must stay distinguishable from the others,
and from each other **without colour** (shape, icon or label as well):
1. selection and focus;
2. AI working now;
3. what the AI may change (scope);
4. waiting for review;
5. success or applied;
6. failure or destructive;
7. components and instances;
8. where a value comes from (variable, style, override).

## Shared components and their required states

Each component below appears on many screens and must behave the same everywhere. For each one the
design must cover:
- every state: default, hover, pressed, focused, disabled (with its reason), loading, and error,
  where they apply;
- both densities.

### Actions
- **Button** — primary, secondary, quiet and destructive kinds; with and without an icon; icon-only;
  loading without changing its size. **At most one primary action per view.**
- **Split button** — a main action plus a menu of related ones. Used for "New design file" on Home
  and for Stop while the AI works.
- **Icon button** — always has a tooltip with its name and shortcut; it has an on/off state.
- **Destructive approval** — show affected items and an explicit action, with the safe action focused.
  Enter on the safe choice leaves the design intact. Never require holding a pointer or a timed key.

### Inputs
- **Text input** — label, hint, inline error, clear, optional leading icon.
- **Search field** — a shortcut to focus it, a result count, arrow keys to the results.
- **Number field:**
  - drag-to-scrub; arrow keys step by 1, Shift by 10;
  - accepts arithmetic;
  - shows "Mixed" for mixed values;
  - can hold a bound variable, shown as a removable chip.
- **Select** — each option can have a hint; a disabled option shows its reason. Hovering or
  arrowing through options that change the design **previews** the option on the canvas.
- **Switch** — for on/off settings. Settings use switches, not raw checkboxes.
- **Checkbox** — including an indeterminate state.
- **Segmented control.**
- **Multi-line input** — grows with its content up to a limit, then scrolls.
- **Colour swatch** — shows solid, gradient, image or mixed paints, and whether the colour is bound
  to a variable.
- **Shortcut recorder** — records keys and reports conflicts.

### Containers
- **Menu / context menu** — icons, shortcuts, submenus, checkable items, separators, group labels,
  destructive items, and disabled items with reasons.
- **Popover** — a title and close, with an optional footer.
- **Dialog:**
  - a title, a body, and footer actions;
  - Escape closes it;
  - for irreversible actions the safe choice is focused, not the destructive one.
- **Side drawer** — for details such as a run's full record in Activity.
- **Tabs** — a page kind (with counts) and a compact panel kind.
- **Collapsible section:**
  - a header with its actions;
  - it remembers whether it was collapsed.
- **Floating window** — movable, resizable, can be minimized (used by Variables).

### Feedback
- **Toast:**
  - info, success, warning and danger kinds;
  - an optional action ("Undo", "Resume AI");
  - a toast with an action stays until it is dismissed or the action can no longer apply;
  - it pauses while hovered or focused, and can be reached by keyboard;
  - a few stack at most.
- **Banner** — full width: the server is down, the file is read-only, the AI is paused.
- **Inline note** — one or two lines inside a panel, in the same kinds as toasts.
- **Empty state** — first use: what this place is for, plus at most two actions. No results: what
  was searched, plus a way to clear it. It has a compact version for panels.
- **Skeleton** — matches the real layout it stands in for.
- **Spinner** and **progress ring**, determinate and indeterminate. A button that is loading keeps
  its label.
- **Meter** — a value against a limit, with warning and critical thresholds. Used for AI usage and
  context use.
- **Status indicators** — independent connection, save or decision, and AI labels as defined above.
- **Badge** — counts, status labels, and "Demo AI".
- **Tooltip** — its name plus its shortcut. A quick delay, then instant while moving between
  neighbouring controls.
- **Key caps** — shortcuts shown for the user's platform (⌘ or Ctrl).

### Data display
- **File card** — grid, list-row and compact (palette) versions; see S-03.
- **Thumbnail:**
  - a server render that replaces a placeholder;
  - the placeholder already has the right aspect ratio, so nothing jumps.
- **List row:**
  - a leading thumbnail or icon, a title, meta, and actions at the end;
  - the actions menu shows on hover, on focus, and always on touch devices;
  - selected and dragging states.
- **Tree row** — the layer row (see E-03).
- **Chip** — for a layer, a screen, a file, a token, a skill or an image. It is removable, and shows
  when what it points to no longer exists.
- **Avatar** — a person, the vanGogh AI, or an external agent (with the agent's name).
- **Property row** — the right panel's label-and-fields row (see E-07).
- **Change row** — a property's value before → after, with conflict marking and per-row
  accept/reject. Used by Review.
- **Notification row** — what happened, where, when, and the one action it leads to (see S-14).
- **Version row** — a named version, an autosave, or an AI run, with who or what made it.

### Runtime and model control

Reuse one control on Home, in the sidebar, composer and Settings. The trigger reads **Codex · Default**
or the selected runtime and model. Its accessible name includes the full value. The popover lists
Claude Code and Codex independently, each with status, supported models and relevant setup link.
Test both ready, either ready alone, neither installed, sign-in or billing required, checking, temporarily
limited, unavailable and AI off. Hide unsupported controls. Show only reported usage, limits and reset
times. Unknown usage stays unknown. Show an approved research budget separately.

Settings changes the default for future requests. Keep the session choice and each runtime’s last
model. A switch preserves unsent text, attachments and scope. Flag unsupported inputs before Send.
Disclose what crosses services (current request, attachments, permitted design context, approved
guidance and recent outcomes). Keep private histories and resume handles separate. Pin the choice
on queued and running requests. Retry uses the recorded service unless the person explicitly starts
a different request. A service error never forwards a prompt elsewhere.

**Check** a running Codex request while composing for Claude Code. Disconnect Claude Code and
verify the draft remains, the completed result still names Codex and local editing, review and Undo
remain available. Repeat in reverse and with long model names at both densities.

### AI components
Specified in [03-ai.md](03-ai.md); they must be the same component wherever they appear:
- **Composer** (full, compact and inline)
- **Runtime and model picker** (both ready, one ready, unavailable, needs sign-in, checking, limited, AI off), **Mode picker**, **Scope picker**
- **Run card** (every status, at three sizes)
- **Step row**
- **Change row**
- **Route indicator** — where a request will go and how big a job it is (A-02)
- **Question card** — the AI asks, with options, free text and Skip (A-17)
- **Plan card** — what the AI will do, editable, before it does it (A-17)
- **Direction tile** — one alternative among several, with the original beside them (A-18)
- **Receipt** — what a run used and what it touched (A-06)
- **Queued message** — a follow-up waiting for the current run (A-02)
- **Run marker** — a run's presence on the canvas (A-19)
- **Context meter**
- **Usage meter**
- **AI status indicator**
