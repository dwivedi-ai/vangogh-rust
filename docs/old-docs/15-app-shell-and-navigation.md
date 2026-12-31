# 15 — App Shell & Navigation (the full product, not just the canvas)

vanGogh is a complete application, not just a canvas. It follows Figma's information architecture
and interface closely. The differences are a **Sessions-first left panel** (AI sessions,
components, libraries, skills), a **quick-edit toolbar** (Select elements, Visual edits), and
**screen headers with a device toggle**. Everything here is React + TypeScript (`@vangogh/shell`,
`@vangogh/ui`), styled with the theme in [18](18-ui-theme.md).

## Information architecture

```
Workspace (a folder you choose; holds projects)
└─ Project                      ← ONE FOLDER. Everything about the project lives inside it.
   ├─ Files (.vangogh)              ← design files
   │  └─ Pages                   ← canvases inside a file
   │     └─ Screens              ← top-level frames, each with a device type (Desktop / Tablet / Phone)
   │        └─ Layers
   ├─ Sessions                   ← AI work sessions (each = one Claude session, forkable)
   ├─ Components & Libraries     ← local components + linked libraries
   ├─ Skills                     ← reusable AI skills for this project
   ├─ Comments · Runs · Versions
   └─ Config                     ← project settings, AI settings, toolbar sets, device presets
```

### A project is a folder

```
My App/                                  # the project folder: copy, zip, git-commit or sync it, and nothing is lost
├─ vangogh.project.json                     # project config: name, description, default device presets, AI defaults, linked libraries
├─ Checkout.vangogh                         # design files
├─ Onboarding.vangogh
└─ .vangogh/
   ├─ config/                            # toolbar sets, keymap overrides, lint rules, AI policy (scopes, budgets, mode)
   ├─ sessions/<session-id>.json         # session metadata + Claude session chain + message log
   ├─ runs/<file>.jsonl                  # every AI run (append-only, human-readable)
   ├─ comments/<file>.json               # comment threads
   ├─ skills/<skill-name>/SKILL.md       # project skills (+ assets, examples, evals)
   ├─ libraries/                         # cached published versions of linked libraries
   ├─ oplog/<file>.log                   # transactions since last snapshot
   ├─ history/<file>.jsonl               # per-layer change history (who changed what)
   ├─ drafts/<file>/<run>.json           # AI suggestions awaiting review
   ├─ ids/<file>.json                    # session counter: ids are never reissued, even after a restart
   ├─ versions/<file>/                   # named versions / checkpoints
   ├─ blobs/<sha256>                     # images, fonts
   └─ thumbs/<file>.png                  # file thumbnails (rendered on request, until the file changes)
```

- The **workspace** only keeps a rebuildable **index cache** (recents, stars, search index). If it
  is deleted, it is rebuilt by scanning project folders. No project data lives outside the
  project folder.
- **Global (user-level)** items live in `~/.vangogh/`: user skills, user toolbar sets, AI provider
  settings, and preferences. Project config overrides user config.

## Routes

| Route | Screen |
|-------|--------|
| `/` | Home (Recents) |
| `/projects` | All projects |
| `/projects/:projectId` | Project page (files, sessions, activity) |
| `/files/:fileId` | Editor |
| `/files/:fileId/screens` | Screens overview |
| `/proto/:fileId?flow=…` | Prototype player |
| `/activity` | Activity & AI runs across projects |
| `/settings/*` | Account, appearance, AI provider, fonts, shortcuts, storage |
| `/trash` | Deleted files and projects |

## 1. Home

```
┌──────────────────┬───────────────────────────────────────────────────────────────┐
│ ◉ Workspace ▾    │  Recents                        [＋ New project] [＋ New file] │
│ 🔍 Search   ⌘K   │  ┌ All files ▾ ┐ ┌ Last viewed ▾ ┐               ▦ grid  ☰ list │
│                  │  ┌──────────┐ ┌──────────┐ ┌──────────┐ ┌──────────┐          │
│ 🕘 Recents       │  │ thumbnail│ │ thumbnail│ │ thumbnail│ │ thumbnail│          │
│ ⭐ Starred       │  ├──────────┤ ├──────────┤ ├──────────┤ ├──────────┤          │
│ ⚡ Activity      │  │ Checkout │ │ Website  │ │ DS v2    │ │ Mobile   │          │
│ ───────────────  │  │ My App   │ │ Brand    │ │ ● 2 runs │ │ ◐ review │          │
│ PROJECTS     ＋  │  └──────────┘ └──────────┘ └──────────┘ └──────────┘          │
│  📁 My App       │  Active sessions                                              │
│  📁 Website      │  [✨ Fix checkout spacing · running] [✨ Dark mode pass · 3 to review]│
│  📁 Design system│  Recent screens                                               │
│ ───────────────  │  [ ▢ Login · Phone ] [ ▢ Cart · Desktop ] [ ▢ Profile · Tablet ] │
│ 🗑 Trash  ⚙      │                                                               │
└──────────────────┴───────────────────────────────────────────────────────────────┘
```

- Create a project (new folder or "open existing folder"), a file, or import.
- File cards show a thumbnail, project, last edited, and badges (unresolved comments, running
  runs, pending suggestions). Actions: open, rename, duplicate, move, star, reveal in folder,
  delete.
- **Active sessions** strip: jump straight back into an AI session.
- **Recent screens** with device type.

## 2. Project page

Tabs: **Files** · **Sessions** · **Components** · **Skills** · **Activity** · **Settings** (edits
`vangogh.project.json` and `.vangogh/config/`).

## 3. Editor layout

Static visual reference: [`mockups/editor.html`](mockups/editor.html).

```
┌─────────────────────────────────────────────────────────────────────────────────────────────┐
│ ☰ My App / Checkout ▾   Page 1 ▾                        ● AI idle   💬   ▶   Share   100% ▾  │
├──┬──────────────────────┬─────────────────────────────────────────────────┬─────────────────┤
│✨│ SESSIONS        ＋   │   Login  [Phone ▾]           Cart  [Desktop ▾]  │ Design Prototype│
│▤ │ 🔍 Search sessions   │  ┌──────────────┐           ┌────────────────┐  │ Inspect         │
│◇ │ ● Fix spacing  2m    │  │              │           │                │  │ ─────────────── │
│📚│ ◐ Dark mode  3 rev.  │  │              │           │                │  │ Frame  [Phone▾] │
│⚡│ ○ Onboarding  1d     │  │              │           │                │  │ X 0     Y 0     │
│  │ ──────────────────── │  │              │           │                │  │ W 390   H 844   │
│  │ (open session →      │  └──────────────┘           └────────────────┘  │ Auto layout …   │
│  │  transcript, steps,  │                                                 │ Fill …          │
│  │  chips, composer)    │          ┌─────────────────────────────────┐    │ Stroke …        │
│  │                      │          │ ▸  ⌖  ✎  ▢  ◯  ✒  T  💬  ✨  ⋯  │    │ Effects …       │
│  │                      │          └────────── toolbar ──────────────┘    │ Export …        │
└──┴──────────────────────┴─────────────────────────────────────────────────┴─────────────────┘
 rail: ✨ Sessions · ▤ Layers · ◇ Components · 📚 Libraries · ⚡ Skills
```

### 3a. Left panel: a robust, multi-section workspace panel

A vertical **icon rail** switches sections. The panel is resizable and collapsible
(`Cmd+Shift+\`). Sections can be pinned side by side (e.g. Sessions above Layers) on tall
screens.

| Section | Contents |
|---------|----------|
| **✨ Sessions** (default) | The AI hub. You **create, open, run, and continue any session here**. See below |
| **▤ Layers** | Pages list + virtualized layer tree (Figma behavior: rename, reorder, hide, lock, search, filter) |
| **◇ Components** | Local components and component sets: search, grid/list, variant preview, drag to canvas, "go to main", usage count |
| **📚 Libraries** | Linked libraries (other projects' published components, styles, and variables): enable/disable, update available, browse, swap library |
| **⚡ Skills** | Project + user skills: browse, run on the selection, create/edit (SKILL.md editor), test on fixtures |
| (later) Styles & Variables | Shortcut into the variables editor, which opens as a modal like Figma's |

#### Sessions section (detail)

```
SESSIONS                     ＋ New   ⋯
🔍 Search   [All ▾] [Mine ▾]
● Fix checkout spacing        running · 2 steps · Checkout
◐ Dark mode pass              3 suggestions to review
○ Onboarding copy             idle · 1d
○ Explore: card layouts       branch of "Onboarding copy"
────────────────────────────────────────────
▸ open session:
  ← Fix checkout spacing      [Suggest ▾] [Sonnet ▾] [⋯ fork · rename · archive]
  ┌──────────────────────────────────────────┐
  │ you: make spacing consistent  📎Cart      │
  │ ✨ Reading Cart (screen)…                  │
  │   ▸ serialize_nodes  ▸ render_snapshot    │  ← steps (hover = highlight on canvas)
  │ ✨ 3 changes staged  [Review] [Accept all]│
  └──────────────────────────────────────────┘
  📎 Cart  📎 Button/Primary  #space/*        ← context chips
  [ Ask, or /skill …                     ↵ ]
```

- **New session** (`Alt+N`; Chrome reserves `Cmd+Shift+N`): optional name, scope (selection / screen / page / file /
  project), mode (Suggest / Apply), model, and starting skill.
- A session belongs to the **project** (it can touch several files) and is backed by one Claude
  session chain via claude-adapter. Continue it any time, **fork** it from any message, rename,
  archive, or export the transcript.
- Session status icons use theme states: ● running (`--ui-accent-live`), ◐ needs review
  (`--ui-warning`), ✓ applied (`--ui-success`), ✕ failed (`--ui-danger`), ○ idle.
- Everything that happens in a session is a sequence of **runs** ([16](16-ai-collaboration.md#the-run-unit-of-ai-work)).
  The session view is the conversational face of those runs.
- `/` in the composer lists skills. `@` mentions layers, screens, components, and files. `#`
  mentions tokens and styles.

### 3b. Right panel (Figma's, all features)

**Design · Prototype · Inspect** tabs with the full Figma property set: alignment, frame or
screen (with **device** dropdown), position/size/rotation, constraints and layout sizing, auto
layout, appearance (opacity, blend, radius + smoothing), typography, fill, stroke, effects,
layout grids, selection colors, component/instance controls (variants, properties, overrides),
variables and styles binding, and export. Details in [05](05-editor-interaction.md#right-sidebar-design-tab-sections-context-dependent).
When comments mode is on, the right panel shows the comments list.

### 3c. Screen header (above every screen on the canvas)

```
 Login            [ Phone ▾ ]  ⋯
┌───────────────────────────┐
│                           │
```

- Shown above every **top-level frame**. Name on the left (double-click to rename, click to
  select the screen). **Device dropdown** on the right, plus a `⋯` menu (duplicate, export,
  present from here, ask AI, copy link).
- Scales inversely with zoom so it stays readable. Hidden below a zoom threshold or in
  presentation mode.
- **Device dropdown:**

  | Type | Default preset (editable per project) | Alternatives |
  |------|---------------------------------------|--------------|
  | Desktop | 1440 × 1024 | 1280 × 832, 1920 × 1080, MacBook Air 1280 × 832 |
  | Tablet | 834 × 1194 (iPad Pro 11") | 768 × 1024, 1024 × 1366, Android 800 × 1280 |
  | Phone | 393 × 852 (iPhone 15/16) | 390 × 844, 375 × 812, 360 × 800 (Android) |
  | Custom | Current size | — |

- **Switching device** resizes the screen to the preset. Width always changes. Height changes
  only if the screen is fixed-height (hug and scroll screens keep content height). Content
  reflows via auto layout and constraints. Options in the dropdown:
  - **Switch** (resize this screen), the default.
  - **Duplicate as…** Tablet or Phone (creates a sibling screen, linked as a *device variant*).
  - **Ask AI to adapt for…** (starts a scoped run that reflows and restructures for that device
    as a suggestion).
- Stored on the frame as `screen: { device, preset_id, variant_of }` ([03](03-document-model.md)).
  Devices group screens in the Screens overview, and the prototype player uses the device frame
  for presentation.

### 3d. Floating toolbar: quick edits

Bottom center, `--ui-panel` with 12px radius. It is **data-driven** (toolbar sets in
`.vangogh/config/toolbars/*.json` or `~/.vangogh/toolbars/`). The default **Quick Edit** set:

| # | Tool | Key | What it does |
|---|------|-----|--------------|
| 1 | **Move** | `V` | Standard Figma select/move/resize (top-level-first selection) |
| 2 | **Select elements** | `S` | **Picker** for any element at any depth: hover shows outline + badge (name, type, size). Click opens the element popover: *Comment · Ask AI to fix · Add to session · Inspect · Copy link*. Shift-click picks several, then "Add N to session" |
| 3 | **Visual edits** | `E` | **Direct, no-panel editing:** click text to edit it in place. Click any element for a **floating mini-inspector** (fill, text color, font size and weight, radius, padding, gap, alignment, opacity, image swap). Drag edges to change padding, drag between children to change gap, and scrub values. Each edit is an ordinary command (undoable, tracked) |
| 4 | **Interact** | `U` | **The live app on a captured screen** (hub-style, user 2026-10-19): click a screen opened from a codebase and it runs live in place — clicks, typing and scrolling go to the app. Esc or a click on empty canvas leaves; hold Space (outside the app's text fields) or press-and-hold on empty canvas to pan. `docs/api` § Live apps |
| 5 | Hand | `H` | Pan (or hold Space) |
| 6 | Frame ▾ | `F` | Draw a frame (click = 100 × 100, then the last top-level size; drag = custom; drawn around layers, it nests them). While active, the right sidebar lists presets: device presets add screens, the rest plain frames (UF2.11) · section |
| 7 | Shapes ▾ | `R` | Rectangle, line, arrow, ellipse, polygon, star, place image |
| 8 | Pen ▾ | `P` | Pen, pencil |
| 9 | Text | `T` | Text tool |
| 10 | Comment | `C` | Comment pins and threads (`@ai` to involve AI) |
| 11 | **Ask AI** ✨ | `Cmd+Enter` | Quick prompt on the current selection, which goes to the active session (or a new one) |
| 12 | More ⋯ | — | Overflow: scale, slice, eyedropper, measure, dev mode, toolbar settings |

Other sets: **Design** (Figma-default ordering), **Review** (Select elements, Comment, Ask AI,
Suggestions, Approve), **Prototype**, **Dev**. The user switches sets from the `⋯` menu or
Settings → Toolbar.

## 4. Screens overview (per file)

A grid of all screens grouped by page, section, or **device**, with name, device, size, comment
count, pending suggestions, and dev status. Multi-select screens to export, present, or add to a
session.

## 5. Activity

Per-project and workspace-wide timeline of edits, comments, and **AI runs** (prompt, session,
scope, status, changes, usage, duration, Claude session ID, and *open / diff / undo run*). See
[16](16-ai-collaboration.md#run-tracking).

## 6. Settings

| Section | Contents |
|---------|----------|
| Account | Local profile (name, avatar) |
| Appearance | Dark theme ([18](18-ui-theme.md)), UI density, high contrast, canvas background |
| AI | claude-adapter connection (status, CLI auth, usage), models, default mode, budgets |
| Toolbar | Choose and edit toolbar sets |
| Devices | Default device presets (the project can override) |
| Keyboard | Shortcut editor |
| Fonts | Local fonts permission, project fonts |
| Storage | Workspace folder, autosave, versions, trash retention |

## Shell tech notes

- React 19, TanStack Router, TanStack Query (server data), Zustand (UI state), Radix
  primitives, `@vangogh/ui` components, and CSS-variable theme tokens ([18](18-ui-theme.md)).
- Canvas actions dispatch engine commands ([02](02-architecture.md)). Server data goes through
  the local server REST + WebSocket API ([17](17-claude-adapter-integration.md)).
- The screen header, Select elements popover, and Visual edits mini-inspector are **React
  overlays positioned from engine geometry** (a positions feed per frame). Hit-testing and
  geometry stay in Rust.
