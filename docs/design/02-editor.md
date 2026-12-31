# 02 — Editor

**Route:** `/files/:id`

**Parts:**
- the top bar (E-01);
- the left rail and left panel (E-03 to E-06; the AI panel A-03 is one of its sections);
- the canvas (E-10), with the toolbar (E-02) and the status line (E-22);
- the right panel (E-07).

Review (A-07) uses the canvas and the right panel. The recovery labels and safeguards below
are redesign requirements. Current [sync](../../packages/engine/src/sync.ts) distinguishes lost
replies from disconnected requests. Current [thread deletion](../../apps/web/src/editor/comments/threads.ts)
has no Undo and needs the confirmation described in E-14.

Requirements here assume a realistic file: a phone app with 3 pages, about 40 screens, components,
and a run waiting for review.

**Whole-window states:**

| # | State | What's open |
|---|---|---|
| 1 | Default | Layers open, one screen selected, the Design tab |
| 2 | AI session open | a run streaming |
| 3 | Review | a suggestion on the canvas, the review bar, the Review panel |
| 4 | Text editing | the Typography section |
| 5 | Nothing selected | page settings, local styles and variables |
| 6 | Minimize UI (⌘\) | the canvas, with the toolbar and the AI status still reachable |
| 7 | Read-only demo file | |
| 8 | Narrow window | the left panel collapsed |
| 9 | Several runs at once | two runs working on different screens, each marked on the canvas |
| 10 | Comparing directions | two suggestions beside the original (A-18) |
| 11 | Lost reply | draft still visible, editing paused, last save being checked |
| 12 | Concurrent local tabs | same file, distinct selections, conflicting property marked |
| 13 | Recovered proposal | original scope, service and unresolved rows after restart |

**Rules for the whole editor:**
- **The AI never takes the view or the focus.** It doesn't move the canvas, change the selection,
  open a panel or switch a tab while a person is working. "Follow the AI" is a switch the person
  turns on, per run.
- **The person never waits for the AI.** Everything in the editor keeps working while runs work,
  including on the layers a run is changing (A-19).
- **Panels stay where they are.** The left and right panels are fixed to the window's edges and
  resizable; nothing floats over the design except what belongs to the selection.

---

## E-01 Top bar

**Left to right:**

1. **Main menu ☰.** Its groups:
   - File, Edit, View, Object, Text, Arrange, Vector, Preferences, Help;
   - plus **Components** **[new group]**: Create component, Create multiple components, Combine as
     variants, Go to main, Detach instance, Reset overrides;
   - add Rename layer (⌘R), Select parent / Select children, and Zoom to selection where they're
     missing.

   Every item shows its shortcut, and is disabled with its reason.
2. **Toggle left panel.**
3. **Breadcrumb** — Project › **File name**:
   - the project is a link;
   - the file name shows a ✎ on hover, and click renames it (no more double-click only).
4. **Page switcher** — "Page 1 ▾" opens the pages with their screen counts and "+ Add page".
5. **Connection and save** — separate local connection from Saving, Saved and last confirmed time.
   Follow [Foundations](00-foundations.md) when a reply is missing.
6. *(spacer)*
7. **AI status** (A-01) — show runtime availability independently of “Working · 2” and
   “3 to review”. Existing reviews remain reachable with in-app AI off.
8. **Comments** — a 💬 toggle with the open count.
9. **Zoom** — "100% ▾": Zoom in, out, to 100 %, to fit, to selection, with their shortcuts.

10. **Size warning** **[new]** — appears only when the file is near a limit (its size, or the
    memory the editor is using). It opens what is using the most (pages, images, hidden layers)
    with a way to reduce each. At the limit the file still opens, in a mode that loads one page.

Offer **Copy local link** to reopen on this machine. Omit Share and Present in this release.

**Recovery states:**
- “Local server disconnected. Editing paused.” Keep visible drafts and the last confirmed view.
  For a sent change or decision awaiting a reply, show “Checking whether your last change was saved…”.
  On reconnect reconcile the fresh document and run status before offering retry. Avoid duplicate
  sends. Confirm a save only when known.
- Two tabs on one file keep independent selection, viewport, caret and editing history. Show changes
  from the other tab without moving focus. If a decision already landed, show its outcome. If a
  property changed under a proposal, show current and suggested values. **Keep mine** rejects that
  piece. Bulk acceptance excludes conflicts. Surface a changed file on disk separately.
- After restart, label restored proposals **Recovered draft** with original runtime, model, scope
  and remaining rows. Preserve earlier partial decisions. Recheck dependencies before acceptance.
  If recovery is incomplete, identify the issue and retain the evidence for inspection. Never
  replay a native command or silently start another request.

**Other states:**
- the missing-fonts warning (a ⚠ next to the save state that opens E-19)
- the demo file (a "Demo · read-only" badge)

---

## E-02 Toolbar

**The default set ("Design"):**
- **Move ▾** — Move V, Hand H, Scale K
- **Frame ▾** — Frame F, Section ⇧S, Slice
- **Shapes ▾** — Rectangle R, Line L, Arrow ⇧L, Ellipse O, Polygon, Star, Image ⌘⇧K
- **Pen ▾** — Pen P, Pencil ⇧P
- **Text** T
- **Comment** C
- divider
- **Ask AI** ⌘↵ (stands out from the drawing tools)
- **AI tools ▾** — Select elements S, Visual edits E, Interact U

This moves the AI picking tools out of the drawing row. Today the default set crams 14 buttons in.

**Make it:**
- Every button has a tooltip with its name and key; a split button's ▾ shows every variant with its key.
- **Measure:** either build it (click two layers to see the distances, the same as Alt-hover
  redlines) or **[cut]** it. Today its toast is stale and after the first use it silently does nothing.
- Shortcuts for Polygon, Star and Slice **[new]**.
- Keyboard: F6 focuses the toolbar and the arrows move along it (exists).

**States:**
- the default set;
- a dropdown open;
- the Review set (Select elements, Interact, Comment, Hand | Ask AI);
- a custom set.

---

## E-03 Layers panel (with pages)

**Left rail, top to bottom:**
- **Layers**, **Assets**, **AI** (A-03), **Libraries**;
- **Variables** (opens E-06);
- at the foot, the **Notifications** bell.

Skills move into the AI section as a tab. Today Sessions and Skills sit between the design sections.

**Pages** (top of the panel):
- A collapsible header, "Pages (3)", with +.
- The list is **capped at 5 rows and then scrolls**, with a resize handle between pages and layers.
  Today many pages push the layer tree off screen.
- **Each row:**
  - the name, its screen count, and the current page marked;
  - double-click or F2 renames it;
  - drag reorders it;
  - ⋯ and right-click give Rename, Duplicate, Move up and down, and Delete page. Deleting a page
    and its contents is one editor Undo step. Disable deletion of the last page with a reason.

**Layers:**

- **Header:** "Layers", then:
  - Search (name or text);
  - **Filter ▾** **[new]**: All / Screens / Components / Text / Images / Hidden / Locked;
  - Collapse all (⌥L).
- **Tree row** (virtualized):
  - **Leading:** the twisty, the kind icon (shows auto layout direction; components and
    instances are distinguishable), then the name.
  - **Trailing:**
    - a **mode tag** when a variable mode is applied;
    - **lock** and **eye**, shown on hover, and always when set;
    - an inherited lock is shown as inherited.
  - **Mouse:**
    - Hover highlights the layer on the canvas.
    - Click selects; ⇧ selects a range; ⌘ toggles.
    - Drag reorders or reparents, with drop indicators for before, after and inside.
  - **Keyboard:**
    - ↑↓ move; →← expand and collapse; Enter or F2 renames; Tab moves on to rename the next row.
  - **Lock and eye sweep:** press one and drag across rows to set them all, as one undo step.
  - **Inside a component:** marked as inside a component.
  - **Hidden or locked:** marked as such.
  - **A run waiting for review:** a dot on the layers it changes **[new]**, matching the canvas
    ghost: added, changed and removed are distinguishable.
  - **A run working:** the layers a run may change are marked as in its scope, and the layer it
    is changing now is marked as live. A person can still select and edit them.
  - **Without dragging:** "Move to…" (pick a parent), Move up / Move down, and Bring to front /
    Send to back do everything a drag does.
- **Search results:** matches are highlighted, parents shown as context, and a "12 matches · Select all ↵"
  bar on top.

**States:**
- default
- search with results
- dragging a layer (the drop indicator)
- renaming
- 300 layers with deep nesting
- a review overlay on the rows
- an empty page ("This page is empty · Press F for a frame")

---

## E-04 Assets panel

**Header:** Assets, Libraries (with a dot when there are updates), and grid / list.

**Search.**

**Groups** (collapsible):
- **Components** — this file's, in folders by page › frame:
  - each tile is a render of the component with its name;
  - the instance count shows on hover **[new]**.
- **Styles** **[new here]** — Colour, Text, Effect and Grid styles, shown as swatches or samples.
  Click applies the style to the selection; ⋯ gives Edit, Rename, Duplicate, Delete.
- **Variables** **[new here]** — the collections, with their variable counts; click opens E-06.
- **Libraries** — each enabled library as a folder. A library that can't be reached shows its local
  copies with a note.
- **From other files** — components pasted in from other files.
- **Hidden** — components hidden from publishing.

**Tile interactions:**
- Drag onto the canvas inserts it (exists).
- Click opens the detail popover: a preview, the description, variant pickers, **Insert**.
- Keyboard: Enter inserts it at the centre of the view.

**States:**
- default
- search
- the detail popover
- dragging onto the canvas
- empty ("No components yet · Create one with ⌘⌥K · Browse libraries")

---

## E-05 Libraries dialog

**Opened with:** ⌥3, the rail, Assets, or the bell.

**Tabs:**

1. **Libraries:**
   - "This file", with **Publish…** and its last publish date;
   - "In use", each with Remove and Swap…;
   - "Available in workspace", each with Add.
2. **Updates (N):**
   - each library with its changed items, which have thumbnails;
   - per item, **Review** (a before/after comparison) and **Update**;
   - Update all;
   - removed items listed separately;
   - a "Show updates for all pages" switch.
3. **Research notes** — from A-11. Notes are grouped by question, each with its sources and status
   (current or superseded).

**Sub-views:**
- **Publish** — a checklist of the changes, with dependency notes ("Button needs Icon").
- **Swap library** — matched by name; an option to also swap styles.

**States:**
- each tab
- publish
- review an update
- swap

---

## E-06 Variables

**Opened from:** the rail, or the Design tab with nothing selected › Open variables.

It is a full-window view, or minimized to a floating window (exists).

**Header:**
- a sidebar toggle, the title, search (⌘F), a type filter;
- **Import / Export ▾** (DTCG tokens, mapped per mode);
- minimize, close.

**Sidebar:** the collections (each renamable, with a count), then the groups as a tree.

**Table** (**virtualized** **[new]**):
- **Columns:** the name, then one column per mode. The left-most mode is the default; drag a column
  header to reorder modes; + adds a mode.
- **Rows:** a drag grip, the type icon, the name, then a value per mode.
- **Values:** a colour swatch with its hex, a number, a text, a boolean switch, or an alias chip.
- **Interactions:**
  - double-click renames;
  - ⇧↵ duplicates; ⌫ deletes;
  - multi-select, and drag to another group.
- **Edit panel:** name, description, code syntax for Web / Android / iOS, hidden
  from publishing, scopes.

**States:**
- colour variables with 2 modes
- a numbers collection
- an alias picker open
- the edit panel
- import mapping
- empty collection
- minimized floating window

---

## E-07 Right panel: Design tab

**Panel:**
- Tabs: **Design / Inspect**.
- Resizable **[new]**.
- Every section is **collapsible, and remembers it** **[new]**.
- Section headers carry their actions (+, the styles button, ⋯).

**Where a value comes from** **[new]** — every field shows, in place and without hovering, which
of these it is:
- typed by hand;
- bound to a variable (its name; click goes to the variable);
- from a style (its name);
- set on the main component;
- overridden on this instance (with Reset on the field);
- mixed across the selection;
- **suggested by a run waiting for review** (the staged value, with the current value beside it
  and ✓ / ✕ on the field; A-07).

**Previews** **[new]:** hovering or arrowing through a list of choices that change the design
(fonts, variables, styles, blend modes, variants, a suggested fix) shows that choice on the canvas
without applying it. Moving away restores it.

**Editing many at once:**
- A field edited on a multi-selection changes every selected layer, across screens and groups.
- Several text layers can be edited together.
- A change to a layer in one variant can be applied to the matching layers in the other variants.
- Pasting onto several selected frames puts a copy in each.

**Panel-wide states** **[new]** — today none of these are shown:
- **Locked layer** — a banner, "Locked · Unlock to edit", with the fields read-only.
- **Read-only file or version preview** — a banner, with every field disabled.
- **Inside an instance** — the fields an instance can't change are disabled, with the tooltip
  "Set on the main component · Go to main".
- **Mixed selection kinds** — "Typography is shown for text layers only · Select only text" instead
  of the section quietly disappearing.

### Nothing selected (the page)

- **Page** — mode menu, background (swatch), "Export page…".
- **Local variables** — counts per collection, and Open variables.
- **Local styles** — Colour, Text, Effect and Grid styles:
  - each group is collapsible;
  - + creates a style;
  - a row's ⋯ gives Edit, Rename, Duplicate, Delete;
  - drag reorders.

### Selection sections, in order

Each shows only when it applies. Name each frame after the selection it shows.

1. **Title**
   - The kind (Frame / Text / "3 layers") and **Create component**.
   - A screen also gets Device and Preset selects.
2. **Component:**
   - **Instance:**
     - the main's name opens the swap list;
     - Go to main;
     - ⋯: Reset a property, Reset all, Push changes to main, Detach;
     - its **properties**: variant dropdowns, toggles, text, instance swap, slots.
     - **Several instances of the same component** now share one property editor **[new]**. Today the
       section disappears.
   - **Main component or set:** the description, the property list (+ adds one; edit, delete,
     reorder), Add variant, and Expose nested instances.
   - **Layer inside a main:** link visibility, text or swap to a property.
3. **Position:**
   - **Align:** 6 buttons. ⋯ gives Distribute (needs 3 or more; the menu is disabled with that
     reason below 3) and Tidy up.
   - **Placement:** X and Y, and rotation; a line gets Length; "Ignore auto layout" as a toggle.
   - **Constraints:** the pin widget plus H / V selects, for layers in frames without auto layout.
4. **Layout:**
   - **No auto layout:** an "Add auto layout ⇧A" button.
   - **Auto layout:**
     - Direction: vertical, horizontal, wrap, or grid.
     - Alignment: a 3×3 alignment grid.
     - Gap: a field, with Auto for space-between.
     - Padding: H / V, or per side, each bindable.
   - **Grid:**
     - columns and rows, with their gaps;
     - track sizes ("120", "1fr", "Hug");
     - a child gets its cell placement.
   - **Size:**
     - W and H, each Fixed / Hug / Fill, with min and max;
     - an **aspect-ratio lock** between them **[new]**.
   - Clip content (Switch).
   - **⚙** opens the advanced settings: strokes included in layout, canvas stacking, and the wrap
     row settings.
5. **Appearance:**
   - Header: the mode and blend menus. Hovering a blend mode previews it.
   - Opacity.
   - **Corner radius:** one value, or **per corner** through a ⊞ toggle **[new]**.
   - Corner smoothing, findable next to radius (today it hides in a popover).
6. **Typography** (all selected layers are text):
   - the style slot;
   - the font family picker (virtualized, previewed in each face, Google Fonts, offline state);
   - weight and style; size; line height; letter spacing;
   - alignment H / V; resizing (auto width, auto height, fixed, truncate);
   - **Type settings**, organised as:
     - Basics: decoration, case, lists, paragraph spacing and indent;
     - Details: truncation and max lines, vertical trim;
     - OpenType;
     - Variable axes.
   - While editing text, these apply to the text selection, and the section header says
     "Editing selected text".
7. **Shape-specific:** line end caps; polygon and star (count, ratio); boolean (operation); mask (type, remove).
8. **Fill** — "Text colour" for text. Paint rows, top-most first:
   - a grip to drag (with keyboard reorder: ⌥↑↓);
   - the swatch, which opens the paint picker;
   - the hex field; the opacity; the eye; −;
   - a blend mode per paint **[new]**.

   Mixed fills show "Mixed · Add a fill to replace all". The header has the styles button and +.
9. **Stroke:**
   - the paint rows as Fill;
   - weight, position (inside / centre / outside), sides (All / one side / custom per side);
   - ⚙ for dash, join and cap. **Mixed values say "Mixed"** (today they show "miter" or "none").
10. **Selection colours** — for several layers. Each row is a hex with its use count; changing it
    recolours them all. Shows 6, then "See all N".
11. **Effects:**
    - rows of type, ⚙, eye, −;
    - **reorderable** **[new]**;
    - + adds a drop shadow;
    - the styles button.
12. **Layout guide** (frames) — rows of grid, columns or rows, each with ⚙ (count, alignment, width,
    margin, gutter, colour), eye and −.
13. **Export:**
    - rows of scale, suffix, format and −;
    - + adds a row;
    - **Export "Name"**, with a preview thumbnail of what will be exported **[new]**.

**Scale (K tool):** shown inline at the top while the tool is active (exists).

**The frame tool** now shows its presets **without replacing the right panel**. Today picking F replaces the properties of the current selection.

### Paint and colour picker (popover)

- **Type tabs:** Solid / Linear / Radial / Angular / Diamond / Image.
- **Colour:**
  - the saturation/brightness square, hue, alpha;
  - the format select (Hex / RGB / HSL / HSB / CSS) with its fields;
  - the eyedropper;
  - swatches: the document's colours and the **colour variables and styles** of this file, as a
    tab **[new]**.
- **Gradient:**
  - a stop bar (drag a stop, click to add one, Delete removes it);
  - flip, rotate 90°, and the stop's position;
  - on-canvas handles while the picker is open.
- **Image:**
  - preview, Replace;
  - Fill / Fit / Crop / Tile, with the tile size and a rotate;
  - adjustments: exposure, contrast, saturation, temperature, tint, highlights, shadows.

**States:**
- a rectangle
- text
- auto layout frame
- grid frame
- instance
- main component
- a set of 3 instances
- mixed selection
- a locked layer
- nothing selected
- the colour picker in each mode
- type settings

---

## E-08 Inspect tab

- **Code:**
  - targets React / HTML+CSS / Tailwind / SwiftUI / Compose / UI IR;
  - file tabs, syntax highlighting, Copy, Download;
  - "Updating…" after edits.
- **CSS** for up to 5 layers, with Copy per block.
- **SVG** for vectors (computed on demand, not on every change).
- **Layer history:** the journal of changes to this layer — who or what changed it, when, and
  the run — with an "Include layers inside" switch.
- **Made by** **[new]:** a layer the AI made or last changed says so here and in Layers, with the
  run. The mark goes when a person edits it, and the history keeps both. The mark is information,
  not a warning.
- **Specs** **[new]**: size, position, spacing to the parent, colours and fonts, each value
  click-to-copy, **with its token name when it is bound**.
- **Handoff** **[new][server]**:
  - **Ready to build**: a mark a person puts on a screen or section. It shows on the canvas and in
    Screens (S-09).
  - **Changed since it was marked**: a comparison of the screen now against when it was marked.
  - **Copy for a coding agent**: the link and the instruction that lets an outside agent read this
    exact screen through vanGogh, with its components mapped to the code's components where the
    file came from a codebase.
  - Generated code is a starting point, and the tab says so.

**States:**
- a component in React
- a text layer in CSS
- a vector
- the history of a layer an AI changed

---

## E-09 Prototype — deferred

Hide the placeholder tab and related entry points for this release. Revisit interactions, flow starts,
connections and transitions when the document can save and play them.

---

## E-10 Canvas

**Content:**
- the rendered design;
- screen headers (E-12);
- section labels;
- layout grids, pixel grid, rulers and guides;
- **comment pins, always visible** with a View › "Show comments" toggle **[new]**. Today pins show
  only in comment mode.

**Selection:**
- hover outline; selection box; 8 handles and rotation; a size badge "390 × 844";
- marquee selection (Alt: enclosed layers only);
- snap guides and spacing labels;
- Alt-hover redlines that measure distances.

**Auto layout handles:**
- padding and gap bands with grips;
- grid track chips;
- smart handles for evenly spaced items (drag the gaps, or reorder by the dots).

**Design check markers** **[new]**, the "spellcheck for design":
- each lint finding is marked on its layer on the canvas, showing its severity;
- hover shows "Contrast 2.9:1 · Fix";
- click applies the fix; ⌥-click asks the AI.
- View › "Show design check" toggles them.

**Zoom controls** **[new]:**
- an on-canvas control: −, %, +, Fit;
- an optional minimap ("Show minimap" in View).

**Empty page:** "Press F for a frame, R for a rectangle, or ⌘↵ to ask the AI".

**AI layers** (A-07, A-19):
- the running scope (what the run may change);
- which layers are being changed right now;
- a **run marker** per working run, at the place it works, which opens that run's steps;
- the growing preview while a run works, element by element;
- the review preview (added, changed and removed are distinguishable);
- directions side by side, beside the original (A-18).

**Notes for the AI** **[new]:** see E-14. A person can mark several places on a screen, each with
a note, and send them as one request.

**States:**
- a screen selected
- multi-select with distances
- auto layout handles
- lint markers showing, one hovered
- comment pins
- zoomed to 800 % with the pixel grid
- rulers and a guide

---

## E-11 Canvas context menu

**With a selection:**
- The layer's name (as a label).
- Select layer ▸ — every layer under the pointer.
- Select:
  - Select matching
  - Select inverse
  - **Select parent** **[new]**
  - **Select children** **[new]**
- Clipboard:
  - Copy
  - Cut
  - Paste here
  - **Paste to replace** **[new here]**
  - Copy as ▸ (PNG / SVG / properties)
  - Paste properties
- **Rename** **[new here]**.
- **Duplicate** **[new here]**.
- **AI ▸:**
  - Ask AI about this… ⌘↵
  - Run skill ▸ — only skills you can run here; today it lists skills the server refuses
  - Add to session
- Add comment here.
- Order ▸ (4 items).
- Group:
  - Group
  - Frame selection
  - Wrap in section
  - Add / Remove auto layout
  - Ungroup
- Flip ▸ (H / V).
- Boolean ▸.
- Vector:
  - Edit vector or Flatten
  - Outline stroke
- Mask.
- Component ▸ — Create, Go to main, Detach, Reset.
- **Zoom to selection** **[new]**.
- Show / Hide, Lock / Unlock.
- Delete.

**Empty canvas:**
- Select layer ▸
- Paste here
- Add comment here
- Zoom to fit / 100 %
- Ask AI about this page…

**States:**
- on a layer
- on an instance
- on empty canvas
- with the AI submenu open

---

## E-12 Screen header (on the canvas, above each screen)

**Contents:**
- the **name** (click selects, drag moves, double-click renames);
- a **device ▾**, which opens:
  - Switch device;
  - Duplicate as another device;
  - "Adapt for Desktop with AI";
- **⋯** for Zoom to screen, Duplicate, Ask AI about this screen, Copy link, Hide screen;
- a **+** at the side adds a frame of the same size;
- a review dot when a run changes this screen **[new]**;
- an open-comments count **[new]**.

**States:**
- default
- hover
- device menu open
- a screen with a review waiting

---

## E-13 Edit modes

### Text editing
- An in-place caret and selection.
- A **text toolbar** **[new]** next to the selection: weight, size, colour, bold, italic,
  underline, link, alignment, lists. The right panel says "Editing selected text".
- Show the text shortcuts in the Shortcuts panel.

### Vector editing
- Points and handles.
- The condensed edit bar exists: Move, Pen, Bend, Paint bucket, Cut, Done.
- The Points section in the right panel.

### Image crop
- A crop box: the corners keep the aspect, Ctrl frees it.
- **Done** and **Cancel** buttons **[new]**; today only Enter and Esc work.

**States:**
- text editing with the text toolbar
- vector editing
- image crop

---

## E-14 Comments

**Opened with:** C, the top bar 💬, or the context menu.

**A comment can mark:** a layer, several layers, or an area drawn on the canvas (a box or a
freehand mark) **[new]**. An area is for things a layer can't express ("too much empty space
here").

**Pins:**
- the author's avatar, or the AI mark;
- a count of unread replies **[new]**;
- resolved pins are hidden unless "Show resolved" is on.

**Thread popover:**
- the anchor (layer name, which highlights it on the canvas);
- messages with local profile or agent attribution, time and body, highlighting `@ai`;
- **AI replies** use the run card (A-06, small);
- actions: Resolve / Reopen, Copy local link, Open AI session and Delete thread. Thread and reply
  deletion have no canvas Undo. Require S-12 confirmation with **Keep thread** or **Keep reply**
  focused. Offer Resolve for reversible cleanup.
- the reply box ("Reply… @ai to ask the AI"), with **Ask AI** next to it.

**Draft:** click the canvas, write, and post.

**Comments panel** (the right panel in comment mode):
- filters: Open / Resolved / AI;
- threads by page, the current page first **[new]**, newest first;
- each row: avatar, first line, replies count, time, the page;
- **Send to AI** **[new for design files; today only files from a codebase]**:
  - tick the threads to send, or "all open";
  - they go as **one request**, numbered, so the AI makes the changes together and the review
    shows which change answers which comment;
  - each thread then shows its part of the result, and resolves when that part is accepted.
- Show the chosen runtime and scope before sending. Report submitted, answered or failed only
  from confirmed events. Preserve a failed request and offer Retry on the original service.

**States:**
- pins on the canvas
- an area comment
- four comments ticked and sent as one request
- an open thread with an AI reply waiting for review
- drafting
- the panel with filters
- empty ("No comments yet · Press C and click to comment")

---

## E-15 Design check

**Opened with:** ⌥⇧C, View, or the palette. It shows in the right panel.

**Header:**
- the scope (Page / Selection / File);
- a **health score** and its bar;
- counts of errors, warnings, notes and hints;
- **Fix all N**;
- ⚙ for the rules (the project's lint toggles).

**Body:**
- findings grouped by category;
- each finding: the layer's name, the rule, a message ("Contrast 2.9:1, needs 4.5:1"), **Fix** with
  the fix's label ("Use the nearest passing colour"), and **Ask AI**;
- **the fix is shown before it is applied** **[new]**: hovering Fix previews it on the canvas;
- **another value** **[new]**: when there are several reasonable fixes (three variables near this
  colour), a list offers them, each previewed on hover, best match first;
- click selects and zooms; hover highlights the layers on the canvas and in Layers;
- apply to one finding, to the ticked findings, to a group, or to all;
- **Keep as is** **[new]**: marks a finding as intended, with an optional reason, for this layer
  or for every layer like it. Kept findings are hidden, counted ("3 kept"), listed in
  Project › Settings › Design sense, and not raised again, by the check or by the AI;
- **Apply to the other screens** **[new]**: after a fix, when the same finding exists on other
  screens, one line offers to repeat it there. This needs no AI and is instant (A-16);
- fixes are ordinary edits: each is one undo step, and Fix all is one step;
- after edits, results stay visible but marked "Out of date · Re-check".

**The same check runs on every AI run before it is shown** (A-06). A problem a run introduced is
shown in its review, not found later here.

**It checks only what it should:** only libraries this file uses are suggested, and layers that
are notes or annotations are skipped.

The list is virtualized. The canvas markers (E-10) mirror it.

**States:**
- a page with 12 findings
- a fix previewed on the canvas
- the other-values list
- a finding kept, with its reason
- all clear ("No problems on this page")
- out of date
- the rules popover

---

## E-16 Export dialog

**Opened with:** ⌘⇧E, File › Export, or the page's Export.

**Contents:**
- every layer with export settings, grouped by page, each a checkbox, a thumbnail **[new]** and its
  formats;
- Select all;
- the total, "12 files · about 4 MB";
- **Export** (one file downloads directly; several come as a zip).

**States:**
- default
- nothing to export ("Add export settings in the Design tab › Export")

---

## E-17 Find and replace

**Opened with:** ⌘F, over the canvas.

**Contents:**
- **Find**, with a count "3 of 12";
- prev / next (↵ / ⇧↵);
- **Search in ▾** **[new]**: Text / Layer names / Both;
- **Scope ▾** **[new]**: This page / Whole file;
- options: Match case, Whole words, Regex **[new]**;
- **Replace with**, then Replace and Replace all (text only);
- matches are highlighted on the canvas, and in Layers when searching names.

**States:**
- find in text
- find in layer names across the file
- replace
- no matches

---

## E-18 Batch rename

**Opened with:** ⌘R on several layers.

**Contents:**
- Match, and Rename to (with the tokens `$&` and `$n`, and the start number);
- a live preview table, old → new, which highlights layers whose name doesn't change.

---

## E-19 Missing fonts

A ⚠ in the top bar, "2 fonts missing", opens a dialog.

**Contents:**
- one row per missing family: its use count, and a replacement picker (fonts previewed in their own face);
- **Rescan**; **Replace**.

---

## E-20 Versions

The right panel becomes the version history.

List retained named versions, autosaves and applied AI edits together. **Show version** opens
a saved snapshot. **Undo run** reverses recorded canvas edits only when the server can verify
them against the current design. Keep newer manual changes. See [Foundations](00-foundations.md)
for the separate lifetime of the editor’s Undo stack.

**Contents:**
- the list: named versions, autosaves, and **AI runs applied** (marked with the AI glyph, their
  prompt, and who asked) **[new]**;
- filter: All / Named / AI runs / Manual edits;
- each version's ⋯: Restore, **Duplicate as a new file** **[new]**, Name this version, Copy link;
- **Save version** (⌘⌥S), with a name and a description.

**Restore** is an editor transaction with session Undo. The redesign should first save and verify
a recovery version (“Before restoring Mar 3, 14:20”). If that fails, keep the current file and
offer Retry. Keep comments separate from canvas versions.

**Compare** **[new]:** any version against now, or two versions against each other:
- side by side, or one over the other with a control to fade between them;
- a list of what differs, by page and layer, where each row zooms to it;
- from the list, bring back one layer or one screen from the older version without restoring
  the whole file.

**Preview:**
- the canvas shows the version with a banner: "Viewing Mar 3, 14:20 · Restore · Back to now";
- editing is off during the preview.

**States:**
- the list, with AI runs among the versions
- a preview
- comparing two versions
- the save dialog

---

## E-21 Shortcuts panel

Opened with ⌃⇧?.

**Contents:**
- **search** **[new]**;
- groups: Tools, AI, View, Edit, Selection, Align, Object, Components, **Text editing** **[new]**,
  **Layers** **[new]**, Vector;
- each shortcut as key caps;
- a link, "Customize in Settings › Keyboard".

---

## E-22 Status line

A message line over the canvas. It shows:
- results ("Grouped 3 layers"; "Couldn't paste · detail");
- the **pending AI decision** with Undo decision during the grace period, then sending,
  confirmed, checking or refused. Keep unresolved review rows available after refusal;
- **Lens capture** progress (a ring, the step, Details, Cancel, or an inline URL field when it needs one).

**Make it:**
- Offer the specific reversal only while available, following Foundations.
- Messages with detail expand on click, not only in a tooltip.
- **Recent messages** **[new]**: a small ⌄ opens the last 10.

---

## E-23 Frame presets (from the F tool)

**Contents:**
- a search **[new]**;
- **Recent** at the top **[new]**;
- then the categories: Phone, Tablet, Desktop, Watch, Slides, Paper, Social. The first category is
  open by default; today all start collapsed.
- each preset shows its name and W × H;
- clicking adds a frame, or resizes the selected frames.

---

## E-24 Read-only and trashed file

- **Trashed:** a full-canvas card, "This file is in the trash", with **Restore** and **Back to files**.
- **Demo / read-only:** a banner, "Demo content · read-only". Every editing control is disabled with
  that reason, the whole panel included. Today most fields stay enabled and fail when used.
- **Version preview:** see E-20.
