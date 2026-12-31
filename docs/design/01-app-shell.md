# 01 — App shell

Everything outside the editor. The layout is the sidebar (S-02) plus a page. The command palette
(S-11) and the create dialogs (S-10) open from anywhere.

These screens describe the redesign. The [server startup](../../crates/vangogh-server/src/main.rs)
already supports two runtimes. The welcome composition, notification center and full runtime
diagnostics are design targets. Use the S-10d import and S-13 AI frames in the [local design file](README.md#editable-designs).
The Payment review belongs to A-07. Keep project policy in S-06 and global preferences in S-13.

**Layout:**
- The sidebar and the page.
- The app must work in small windows, with the sidebar collapsed to icons **[new]**. Today the
  layout has a hard minimum width and the sidebar can't collapse.

---

## S-00 Server gate and connection banner

**Opened:** wraps the whole app. Today it checks `/health` every 3 s while it errors.

**States:**
1. **Connecting** (first load) — "Connecting to vanGogh…". After a few seconds add "Taking longer than usual".
2. **Can't reach the server** (never connected) — a card:
   - title "Start vanGogh's server";
   - one sentence;
   - one command, `pnpm dev:server`, with **Copy** and “Copied” feedback or manual selection;
   - explain the terminal prompt. Choose Claude Code or Codex as the default to enable both, or
     choose AI off. Availability still depends on each runtime’s setup.
   - **Retry now**;
   - a footnote with the last check time.
3. **Lost connection** (was connected) — a banner that doesn't cover the page:
   - "Reconnecting to the server… (down 0:42)" plus **Retry now**;
   - “Local server disconnected. Editing paused.” If a reply is outstanding, keep the visible draft
     and show “Checking whether your last change was saved…” as in [Foundations](00-foundations.md).
4. **Recovered** — “Reconnected”. Only show a count of synced edits if confirmed by the server.

---

## S-01 Welcome (first run, empty workspace) **[new]**

**Opened:** Home with no projects and no files.

**Contents:**
- Title "Design with your AI, review every change", plus one sentence on how vanGogh works (you
  point, the AI suggests, you accept).
- **Ways to start:**
  1. **Blank canvas** — a new project + file, then into the editor.
  2. **Describe or show what you want** **[new]** — a prompt box that also takes a screenshot, a
     sketch or a web address as a reference. It creates the project and file, and the first run
     starts in the editor, where the result is reviewed like any other.
  3. **Import code** — opens S-10d, "Point vanGogh at your app and get editable screens".
  4. **Open a folder** — S-10c.
  5. **Try a sample** **[new]** — a real file with a suggestion already waiting, so the
     review can be tried before anything is connected.
- Use the shared **runtime and model control** beside Send. Preserve the prompt and attachments
  across switches. With AI off, lead with **Blank canvas**, explain local editing and keep sample,
  import and folder actions visible. Link to Settings › AI for setup.
- For an existing empty project, offer **New file** directly in that project.
- A small "Import a .vangogh file" link.

**Make it:**
- **No tour, no sign-up steps, no questions about preferences.** Each way to start lands in a
  usable file. What is new (reviewing a suggestion, scope) is taught the first time it happens, in
  place, in one line that can be dismissed and doesn't come back.
- With no AI connected, every way to start still works except the prompt, which says what to
  connect.
- **Measured:** the time from first opening vanGogh to the first accepted change (see the README).

**States:**
- AI connected
- AI not connected
- Demo AI

---

## S-02 Sidebar

**Contents, top to bottom:**

1. **Workspace block** — the mark, the workspace name, the root path in mono (truncated, full on
   hover). Click opens a menu **[new]**: Reveal folder, Copy path, Settings, About vanGogh.
2. **Search** — "Search or run…" with ⌘K. It opens S-11.
3. **Nav** — Home, All files **[new]**, Starred, Activity, **Notifications** **[new]** (with an
   unread count; S-14). The active item is marked.
4. **Projects** — a label, `+` with a visible tooltip "New project", and a sort ▾ (Recent /
   A–Z) **[new]**. Each project row shows:
   - a folder icon, with a link glyph for projects linked to a folder elsewhere;
   - the name;
   - on the right: an AI dot (running or waiting for review) and a review count **[new]**;
   - ⋯ on hover and focus, opening Open, Rename (F2), Reveal in folder, then a separator and
     Delete project (or Remove from workspace for a linked one).
5. **Footer** — Trash with count, Settings and the shared runtime control. Give **Collapse sidebar**
   a separate button and Tab stop. Show full labels on keyboard focus in collapsed mode.

Mark the active route with `aria-current` and a visible indicator. Select the matching project on
every project tab. Check Back, Forward and direct links to Starred, Activity, Trash, Notifications
and Project Settings. Home is current only at the root.

**States:**
- loading (3 skeleton rows);
- no projects ("Create your first project");
- the project list failed (inline "Couldn't load projects · Retry"; today it is silently blank);
- 40 projects (the list scrolls; the footer stays pinned);
- collapsed to icons only (⌘. toggles it) **[new]**.

**Make it:**
- Project actions get a visible ⋯ instead of a hidden context menu.
- F2 renames.
- Projects show what the AI is doing in them.
- A collapse toggle, so the page has room on small screens.

---

## S-03 Home

**Route:** `/`

**Header:** the title "Home". On the right one split button, **New design file ▾**: New project,
Import file…, Open folder…, Open a codebase…. Today four buttons of near-equal weight compete.

**Body:**

1. **Needs you** **[new]** — replaces the separate "Active sessions" strip.
   - A horizontal row of cards, reviews first, then running sessions. Each card shows:
     - a status dot;
     - the session name;
     - "3 changes to review" or "Working · step 4";
     - the file and project;
     - for a review, matching **Current** and **Suggested** previews side by side at the same
       scale and crop, with clear labels and a link to the exact review. Running cards show progress.
   - Clicking a card opens the file with the session and its review.
   - It must not make the page jump when it loads.
   - Without pending reviews, show running cards only. With neither, show “Nothing waiting on you”
     without a reserved preview area. With AI off, lead with **Recent files** and keep saved reviews reachable.
2. **Recent screens** — up to 8 cards:
   - the screen's thumbnail at its real aspect ratio;
   - the screen name;
   - "Device · file name".
   - Click opens the editor at that screen. Skeleton cards hold its place while it loads.
3. **Files** toolbar:
   - filter (All / Starred / With screens / Has suggestions **[new]**);
   - sort (Last viewed / Last edited / Name);
   - view (grid / list).
   - These settings are **per page**: Home's choice no longer changes the Project pages.
4. **File grid or list** — the file card (below).
   - The list is capped at the 50 most recent, plus a footer link "See all 132 files →" to S-04.
     Today the cap is silent.

**File card (grid):**
- **Thumbnail:**
  - The server render, or the placeholder.
  - Badges: "AI working", "3 to review", and the open comment count.
  - The star (always shown when starred; on hover otherwise).
- **Name:**
  - A link.
  - F2 renames it inline.
- **Meta** follows the sort:
  - "Viewed 2 h ago" when sorted by viewed.
  - "Edited yesterday" otherwise.
  - Both are followed by "· Project · 6 screens".
- **⋯ menu** (visible on hover and focus) — the same as the right-click menu:
  - Open
  - Open in new tab
  - Screens
  - Reveal in folder
  - —
  - Rename (F2)
  - Duplicate
  - Star / Unstar
  - Move to project… **[new: works]**
  - —
  - Move to trash
- **Multi-select** **[new]**: use a separate labelled checkbox and Shift for a range. Enter on the
  link opens the file, ⌘/Ctrl-click opens another tab and Space on the checkbox selects. A bulk-action bar
  appears with "3 selected · Star · Move to… · Trash · Clear".
- **Drag** a card onto a sidebar project to move it, or onto Trash **[new]**. Trashing offers
  **Restore**, and "Move to project…" does the same without dragging.

**File row (list):**
- Thumbnail, name (a link), the star, badges, project, screens, Last viewed, Edited, ⋯.
- Enter opens it.

**States:**
- default with all three sections;
- loading;
- no files (this is S-01);
- filter matches nothing ("No starred files · Show all files");
- list view;
- multi-select with the bulk bar;
- a card being dragged onto a sidebar project.

**Make it:**
- one primary action;
- a reset on a filter that matches nothing;
- the meta follows the sort;
- multi-select;
- Move to project works;
- no layout jumps;
- the 50-file cap is shown, with a way to all files.

---

## S-04 All files **[new][server]**

**Route:** `/files`. Every file in the workspace, paged (the server needs a paged list).

**Contents:**
- the same toolbar as Home, plus a search field and a project filter;
- a virtualized grid or list, with group-by project as an option;
- the count, "132 files".

**States:**
- default
- grouped by project
- search with no results

---

## S-05 Starred

**Route:** `/starred`

**Contents:**
- the header "Starred", with a **New design file** button (today it has no actions);
- the toolbar without the filter;
- the same cards as Home.

**States:**
- default
- empty: "Star files to keep them here", with how to star one

---

## S-06 Project

**Route:** `/projects/:id/:tab` — the tab goes in the URL **[new]**, so Back and links keep it.

**Header** (the shared PageHeader, no more custom markup):
- **Name** — use the Edit icon button or press F2 to rename. Double-click still works, but isn't the only way.
- **Description** — shown in full, clamped to 2 lines with "more". the same Edit icon edits it; clicking the text
  no longer starts editing.
- **Folder** — the path, with a link glyph for a linked project; click reveals it.
- **Meta** **[new]** — "12 files · edited 2 h ago".
- **Actions** — Import, Open a codebase **[new here]**, **New file** (primary), and ⋯ (Rename,
  Reveal, Delete / Remove).

Verify the Checkout heading with the editor font. Use the shared icon asset with accessible
names “Rename project” and “Edit description” to avoid missing glyphs.

**Tabs:**

| Tab | Contents |
|---|---|
| **Files** (count) | the Home file toolbar and grid, scoped to the project. Empty: "No files yet" plus New file and Import. **Assets** opens the project’s [assets](08-project-harness.md) with versioned source, attribution, license and preview. Distinguish active layer matches from saved references and disclose skipped files. Reveal only on request. |
| **Sessions** (count) | see S-06a |
| **Components** **[server]** | the components this project's files publish. A grid of component thumbnails with the file each comes from and the number of instances; click opens the main component in the editor. Empty: "Components you create in this project's files show up here" (today a "Phase 5" placeholder) |
| **Skills** | the project's AI skills: the same manager as A-10 (today it points to the editor) |
| **Activity** | S-07 scoped to the project |
| **Settings** | see S-06b |

**S-06a Sessions tab:**
- search, a state filter (All / Running / To review / Applied / Failed), sort (Recent / Name), and
  an "Archived (N)" toggle;
- **New session** **[new]**: pick a file, then open the AI panel on a new session;
- each row:
  - a status dot;
  - the name, with a fork glyph;
  - the last prompt;
  - “3 to review · 12 runs” and the last run’s recorded runtime and model;
  - the files it touched, as chips;
  - its time;
  - ⋯ (Open, Rename, Fork, Archive, Export transcript) **[new here; today only in the editor]**.
- Fix today's empty-state bug: "No archived sessions" no longer shows when you're in the normal view.

**S-06b Settings tab** — sections:

1. **AI policy** (exists). Its rows:
   - Apply mode (Allowed / Suggest only);
   - What AI may change (anything in a file / only layers it's given);
   - Design context vanGogh supplies (whole file / the pages it works on / only layers it's given);
   - Web search (Allowed / Off) for design, code and research. Explain separately that the selected
     service receives the request and permitted context. Native files, commands and integrations use
     their own permissions and may still access the network. Avoid a blanket “Project only” label.
   - Confirm deletes from N layers (default 10, range 1–10,000). Removing any screen or at least
     N layers requires explicit review. Show names or count before acceptance on every input path.

   Saving shows an inline "Saved" tick by the row, not a toast for every change.
2. **Brief** — what the AI is told about this project before every run:
   - what the product is and who it is for;
   - its voice;
   - **references**: screens, files or images that show the intended feel, each with a note on what
     to take from it;
   - rules ("We never use pure black").

   The current editor saves `brief.md` in the project. Structured references, import, export
   and attributed revision history are redesign targets.
3. **Memory** — what the AI has learned in this project.
   - Save explicit “remember this” requests directly. For inferred preferences, propose the wording and scope before making them project guidance. Working notes stay with their thread.
   - Show source when recorded, date, scope and reason. Support Edit, Replace and Forget.
     Only show usage counts when measured.
   - A run card shows which entries it used (A-06).
   - Entries unused for a long time are offered for removal.
   - Memory can be paused for a session and cleared for a project.
4. **Design system** **[new]** — which libraries the AI should design from, in order, and the
   guidelines published with them. Show source, pinned version, active modes and missing
   dependencies with a repair action. Reorder by keyboard too. Start A-02 with the same order.
5. **Automatic apply** **[new][server]** — the kinds of small change that apply without review in
   this project. Empty by default. vanGogh **offers** a kind only after a record of accepted runs
   of that kind ("You accepted the last 20 spacing fixes unchanged. Apply these automatically?"),
   and each entry shows that record and can be turned off. Deletions and large changes can never
   be listed.
6. **Design sense** **[new UI; the server exists: `GET/PUT /projects/:id/design-sense`]** — the rules
   the AI checks its own work against, each one a switch. Below them, "Kept rule breaks": findings a
   person chose to keep, each with its reason and Remove.
7. **Lint rules** **[new]** — the same toggles as the Design check rules popover (E-15).
8. **Outside agents** **[new]** — whether agents outside vanGogh may work in this project, what
   they may read, and their limits (A-12).
9. **Devices** **[new; move here from Settings]** — the project's device presets in an editable
   table. Its columns are type, name, W × H and alternatives; a row can be added, edited or removed.
10. **Folder** — the `vangogh.project.json` location, with Reveal.

**States:**
- one per tab;
- header loading;
- project not found ("This project was deleted or moved" plus Back to Home and Open Trash; today
  it is a dead end).

---

## S-07 Activity

**Route:** `/activity`. It is also embedded as Project › Activity.

**Toolbar:**
- search (prompt, summary, file) **[new]**;
- Show (Everything / AI runs / Comments);
- Project **[new]**;
- Status (Applied / To review / Failed / Stopped…) **[new]**;
- Date range **[new]**;
- **Export ▾** (JSON / CSV of the filtered items; the label says so).

**List:**
- grouped by day (Today / Yesterday / weekday / date), virtualized;
- **Load more** at the end while another page is available.

**Run row:**
- **Lead:** a status icon.
- **Line 1:** `/skill` tag, the prompt, a status badge.
- **Line 2:** the summary, or the stop note or error in its tone.
- **Meta:** file · project · time · duration · reported tokens · **recorded runtime and model** · the agent's name for external runs.
- **Click** opens the **run detail drawer** **[new]** instead of expanding inline. The drawer holds:
  - the header (prompt, status, recorded runtime and model, who asked, when). Keep unknown historical values unknown after a switch;
  - the outcome: summary, verification line, stop reason;
  - the **changes**: layers added, removed or changed, each with a thumbnail and Show in file;
  - the **steps**: the step rows from A-06 in full;
  - the **receipt**: what it used (components, variables, rules, memory, references, skill) and
    what it touched, against what it was allowed to touch (A-06);
  - reported usage, cache reads, requests and duration when known;
  - "What the AI saw" (collapsed, mono);
  - how it ended for the person: accepted whole, accepted in part, rejected, undone, reworked by
    hand afterwards;
  - actions **Open in file**, **Show version**, **Undo run** where supported, subject to the current document checks in Foundations.

  It reserves the space for its buttons, so nothing jumps while they load.

**Comment row:**
- the author's avatar, "Ana commented on Checkout" (quoted, 2 lines), open or resolved, replies, time;
- click opens the file at the thread **[new]**.

**States:**
- default (mixed);
- runs only, with the drawer open;
- filtered empty;
- loading;
- error.

---

## S-08 Trash

**Route:** `/trash`

**Header:**
- "Trash", plus the subtitle "Items stay here until you delete them";
- **Empty trash** (a destructive confirmation, typed when there are more
  than 10 items).

**List:**
- Projects come first. A project's trashed files are grouped under it **[new]**.
- Each row shows:
  - a thumbnail **[new]**;
  - the name;
  - "Project · 4 files" or "Project name · 6 screens";
  - "Deleted 3 days ago";
  - **Restore**;
  - ⋯ (Delete forever).
- **Multi-select** with "Restore all" and "Delete forever" **[new]**.

**States:**
- default
- empty ("Trash is empty")
- multi-select
- the delete-forever confirmation

**Make it:** focus **Keep file**, **Keep project** or **Keep items** in permanent deletion dialogs.

---

## S-09 Screens of a file

**Route:** `/files/:id/screens`

**Opened from:** the file ⋯ menu, the editor's File menu, the palette ("Screens of Checkout").

**Header:**
- a breadcrumb, Project › File;
- "Screens";
- search **[new]**;
- Group by (Page / Device / Section; remembered);
- **Open file**.

**Grid** (virtualized):
- each card shows the screen's thumbnail at its aspect ratio, the name, "Page · Device · width × height",
  a comments badge, and a "3 to review" badge **[new]**;
- selection: click; Shift or ⌘ to add; ⌘A for all **[new]**; arrows move **[new]**; Enter opens.

**Selection bar:**
- "3 screens selected", **Export**, **Add to AI session**, **Open in editor**, Clear;
- it stays aligned to the page whether the sidebar is open or collapsed.

**States:**
- default (grouped by page)
- grouped by device
- 3 selected
- search with no results
- loading
- no screens ("Make one with F in the editor")

**Make it:**
- duplicate "Not in a section" headings merge;
- the server sends the screen list directly instead of the whole document **[server]**.

---

## S-10 Create and open dialogs

### S-10a New project
- **Fields:** Name (required, inline error) and Description.
- **Footer:** "Open existing folder…" (left); Cancel and **Create project** (right).
- A server error shows inline, not only as a toast.

### S-10b New design file
- **Fields:**
  - Name;
  - Project (select; "New project…" as the last option **[new]**);
  - **Start with** **[new]**: Blank / Phone screen / Desktop screen / From a template (a list of the
    device presets).
- While projects load, the select shows a skeleton and Create says why it is disabled.
- With no projects: "Files live in projects", plus a Project name field inline, so one dialog
  creates both.

### S-10c Open folder
- A path field with ↵ to browse.
- **Shortcuts** **[new]**: Home, Workspace, Recent locations.
- **Folder browser:**
  - keyboard navigation (↑↓, → enters, ← goes up);
  - a "Show hidden" toggle;
  - project folders tagged "vanGogh project".
- A summary line of what will happen.
- A detected codebase gets the note "This looks like an app’s code" with the buttons **Open as
  codebase** and "Use as a vanGogh folder".

### S-10d Open a codebase
- **Step 1, choose:**
  - Folder or URL tabs.
  - Detect an existing build and show its path with **Use existing build**. Probing runs no scripts.
- **Step 2, consent:**
  - For script execution, show the working folder, exact commands and detected lifecycle scripts
    before **Run**. Offer Back or Use a URL instead. If commands or folder change, require fresh consent.
- **Step 3, capture** **[new]**: the dialog stays open and shows progress (starting the app, finding
  pages, capturing 4/9 screens). **Cancel** stops capture. Continue to the summary before opening.
- **Step 4, summary** **[new]**: what was captured and why.
  - one frame per distinct screen, with the pages that were treated as the same screen listed under it;
  - which parts became components, variables and styles, and which stayed as plain layers;
  - what could not be captured (a page behind a sign-in, a screen that failed to load), each with Retry.
  - **Open file**.
- **Later, from the file:** when the app's code changes, the file says so and offers to capture
  again, showing what would change before anything does **[server]**.
- **Errors:** the app didn't start (its log tail, Retry); an unavailable local folder (choose another folder or URL).

### S-10e Import
- A real **drop target** (drag a `.vangogh` or `.json` file, or click to pick), showing the file's name and size.
- A Project select.
- With no projects: create one inline, as in S-10b.

**States:**
- each dialog in its default state, with an error, and loading;
- S-10d at all four steps.

---

## S-11 Command palette

**Opened:** ⌘K anywhere, **the editor included** (today the hotkey fires there but no palette mounts).

**Layout:**
- The input reads "Search files, projects, commands…".
- Results are grouped in a **fixed group order**, at most 5 per group, with "Show all N" per group:
  1. **Actions** — New design file, New project, Open folder, Open a codebase, Import.
  2. **In this file** (editor only) — every editor command with its shortcut: tools, Object and
     Arrange items, View toggles, "Ask AI…", "New AI session", "Run skill ▸", "Design check",
     "Export…", "Find…", go to page, go to screen, go to layer.
  3. **Files** — all files (server search), each with a thumbnail, the name, and the project.
  4. **Projects** — each with its file count.
  5. **Go to** — Home, All files, Starred, **Activity** (missing today), Trash, each Settings section,
     Keyboard shortcuts.
- Every item shows its shortcut on the right, so the palette teaches the shortcuts.
- **It is complete.** Every command in the app is here, including every menu item, every setting
  and every AI skill. A command that can't run now is still listed, with its reason; only commands
  that can never apply here are left out.
- **It is forgiving.** Matching ignores case and small typos, matches on other names for the same
  thing ("dark mode" finds Appearance, "bg" finds Fill), and ranks what fits the current selection
  and what was used recently first.
- **Ask AI…** copies the query into a draft. Choose a file first if none is open. Show the runtime,
  model, scope and attachments in the composer. Only **Send** transmits a request. Searching never
  sends local names or text to an AI service.
- Closing it returns focus to where it was.
- A prefix narrows the search:
  - `>` commands only
  - `@` layers
  - `#` files
  - `/` AI skills

**States:**
- empty query (recent items and suggested actions);
- a query across groups;
- the `>` command mode in the editor;
- no results ("Nothing matches 'xyz' · Search all files");
- loading files.

---

## S-12 Confirm dialog

Use for irreversible deletion. Name the item, path or count and the effect. Focus **Keep file**,
**Keep project**, **Keep thread** or **Keep items**. Pair it with **Delete forever** or **Empty trash**.
Escape keeps the item. Apply identical checks for shortcuts. Moving to Trash offers **Restore**
without permanent deletion confirmation. AI review approval is a distinct decision (A-07).

- **More than 10 items:** you type the count or the word to confirm.

---

## S-13 Settings

**Route:** `/settings/:section`. An unknown section redirects to Appearance, and the URL is corrected.

**Layout:**
- a section list, plus **Search settings** **[new]**, which filters rows across every section;
- the section's content.
- Rows have the label and description on the left and the control on the right.
- **Saving:** changes save at once, with an inline ✓ "Saved" by the row; a failed save shows
  inline with Retry.
- **Changed from the default** **[new]**: a row that differs from its default is marked and has
  Reset. A filter shows only the changed rows.
- **Where a setting applies:** a setting that the project overrides says so and links to the
  project's setting; a setting fixed by a policy is shown locked, with who fixed it.
- Every row has its own address, so a message elsewhere in the app can link straight to it.

**Sections:**

1. **Profile** — Name (input) and "Local profile" (badge). Avatar **[new]**: initials, with a colour picker.
2. **Appearance:**
   - Density (Default / Compact);
   - Theme (Dark / Dark high contrast / Light);
   - Canvas background colour **[new]**;
   - Keep tool selected after use (Switch);
   - Highlight layers on hover (Switch);
   - Check long labels at both densities.
3. **AI** — show Codex and Claude Code separately, with diagnostics, detected versions, sign-in
   and billing requirements, supported models and reported usage. Distinguish Claude Code’s
   interactive login from the in-app bridge’s API or cloud billing requirement. Use the shared
   control for the future default. Preserve existing session choices, queued requests and history.
   Link to project policy for canvas scope and review rules. See A-13.
4. **Toolbar:**
   - the toolbar sets: name, description, a live preview of the toolbar, Default and Custom marks;
   - **Visual editor** **[new]** instead of hand-written JSON: drag tools from a library into
     groups, set a group as single, dropdown or overflow, and pick its default tool;
   - "Edit as JSON" stays as an advanced option;
   - the editor opens in place and scrolls into view.
5. **Keyboard:**
   - nudge amounts;
   - the shortcut list: search, groups, each row's key recorder with its conflict note, reset per
     row, Reset all;
   - add the missing groups: **Text editing** (⌘B/I/U, lists, alignment, ⌘K link), **Layers** (F2,
     Enter, ⌥-click) and **AI and review** (A-07);
   - search by pressing the keys as well as by name ("what does ⌘⇧K do?");
   - "Show changed" lists only the shortcuts that differ from the default;
   - **Single-key shortcuts** (Switch): turns off the one-letter tool keys.
6. **Fonts:**
   - the installed font count and a search over the families, each previewed in its own face;
   - the project fonts in use, with missing fonts flagged.
   - **[cut]**: the disabled "Allow access" button. Show it only once local font access is built.
7. **Storage:**
   - the workspace folder (Copy, Reveal, Change workspace, Link project folder), plus storage usage and cache cleanup. Show the active and next-launch paths separately. Changing the preference moves no files. Follow the [workspace rules](08-project-harness.md);
   - Autosave, with last confirmed save and a link to unresolved changes;
   - Trash (its count, and Open Trash);
   - Version history ("Versions are kept per file").
8. **Notifications** **[new]** — which events notify, and where: in the app, and through the
   operating system when vanGogh is in the background (S-14).
9. **About** **[new]** — the vanGogh version, the server version, the AI provider's version, links to
   the docs, and Copy diagnostics.

**States:** one per section, plus a settings search with results across sections.

---

## S-14 Notifications **[new]**

A person starts a run and goes to do something else. This is how they find out it needs them.

**Route:** `/notifications`. The same list opens from the bell in the editor's left rail.

**What notifies:**
- a run finished and waits for review;
- a run failed, or stopped at a limit;
- the AI asked a question and is waiting for the answer (A-17);
- an outside agent started working in a file, or finished;
- a library this file uses has updates;
- AI replied in a local thread;
- usage is near its limit, or the limit has reset.

**Each row:** what happened, in which file and project, when, and one action ("Review", "Answer",
"Retry"). Use the recorded runtime and model. Review opens the exact file and run. If resolved in
another tab, show the recorded outcome. Retry opens the request for confirmation.

**Grouping:** by file; several events from one run are one row.

**Read and unread:** opening the place marks it read. "Mark all read".

**Outside the app:** when vanGogh is in the background, the events a person chose in Settings also
arrive as an operating-system notification, and the browser tab's title shows the count. Asking
for permission follows an explicit opt-in. If denied or unavailable, in-app rows, counts and
review links continue to work.

**Make it:**
- Nothing in vanGogh notifies about something the person just did themselves.
- A notification is never the only place a thing appears: every item is also on Home's Needs-you
  strip or in the file.

**States:**
- default, grouped by file
- all read ("You're all caught up")
- the permission request
