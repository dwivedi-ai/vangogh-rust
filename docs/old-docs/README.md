# vanGogh — Human–AI Collaborative Design Tool

> Working name: **vanGogh** (placeholder). A Figma-class design tool, built so that **humans and AI
> design together, interactively and safely, with every piece of work tracked.**

This folder is the plan. It describes **what** we build, **how** it is architected, and **in what
order**. The product follows Figma's ideas and interface closely (home, projects, files, editor,
toolbar, panels). On top of that, AI is built **into the workflow**: inspect an element → comment
→ ask AI to fix it on the spot, add elements as references to a chat, and review AI changes as
suggestions. It is not just a chat sidebar.

## The architecture in one paragraph

A **Rust engine** (document model, ops/undo, layout, text, geometry, hit-testing, tools, and a
Skia renderer) compiles to **WASM** for the browser and to **native** code for the server. A
**local Rust server** (`vangogh-server`) hosts the workspace (projects → files → pages → screens)
and serves each project folder's sessions, comments, runs, and skills. It runs the **AI agent runtime**, which talks to
Claude through **claude-adapter** (your Claude Code subscription, local) or the Anthropic API
(cloud). The **React + TypeScript** shell (home, file browser, editor chrome, comments, AI
panels) talks to both. Humans, AI, and plugins all change designs through **one typed command
API**, with the same validation, undo, and attribution.

## How to read this

| # | Doc | What it answers |
|---|-----|-----------------|
| 01 | [Vision & principles](01-vision-and-principles.md) | Why, for whom, goals, non-goals, guiding principles |
| 02 | [System architecture](02-architecture.md) | Rust/WASM engine, local server, TS shell, crates, data flow, decisions |
| 03 | [Document model](03-document-model.md) | Scene graph, node types, properties, operations, file format |
| 04 | [Rendering engine](04-rendering-engine.md) | How pixels get on screen, fast, at any zoom |
| 05 | [Editor interaction](05-editor-interaction.md) | Tools, selection, transforms, snapping, panels, shortcuts |
| 06 | [Feature catalog](06-feature-catalog.md) | The full feature checklist with priorities and phases |
| 07 | [Layout engine](07-layout-engine.md) | Constraints, auto layout (flex + grid), layout grids |
| 08 | [Components, styles & variables](08-components-styles-variables.md) | The design-system layer |
| 09 | [Text & typography](09-text-and-typography.md) | Fonts, shaping, rich text, text editing |
| 10 | [Collaboration & persistence](10-collaboration-and-persistence.md) | Local server storage, multiplayer, comments, versions |
| 12 | [AI-native foundations](12-ai-native-foundations.md) | Engine-level hooks that make AI editing possible |
| 14 | [Quality, performance & testing](14-quality-performance-testing.md) | Budgets, test strategy, tooling |
| 15 | [App shell & navigation](15-app-shell-and-navigation.md) | Home, projects, files, screens, editor chrome, toolbar sets |
| 16 | [Human–AI collaboration](16-ai-collaboration.md) | Sessions, select → comment → AI fix, skills, suggestions, runs, safety |
| 17 | [claude-adapter integration](17-claude-adapter-integration.md) | AI runtime, tools, provider abstraction, adapter changes |
| 18 | [UI theme](18-ui-theme.md) | App colors (dark neutrals + Adobe-style accents), contrast, overlay colors, type |
| 19 | [v2 interaction model](19-v2-interaction-model.md) | Research direction after v1: design autocomplete, design spellcheck, contact sheets, trust UX; what v1 must not preclude |

**Start with** 01 → 15 → 16 → 02 for the product picture. The rest are deep dives.

**Visual reference:** [`mockups/editor.html`](mockups/editor.html), a static mockup of the editor
(Sessions panel, screen headers with device toggle, Select elements popover, AI suggestion,
Quick Edit toolbar, Design panel) in the [18](18-ui-theme.md) theme. Open it in a browser.

## Decisions made so far

1. **Rust engine** (WASM in the browser, native on the server), confirmed. React/TS for UI.
2. **Copy Figma's ideas and interface** for the base product (home → projects → files → editor,
   UI3-style chrome, floating toolbar, shortcuts).
3. **AI is a core workflow, not a later add-on.** It arrives in Phase 2, right after the canvas
   core, and grows with every feature.
4. **claude-adapter** is the primary AI provider in local mode. The Anthropic API is used in cloud
   mode (same wire format).
5. **Local-first with a local server** hosting documents from Phase 1. Cloud multiplayer comes later
   on the same architecture.
6. **Every project is a self-contained folder:** files, config, sessions, runs, comments, skills,
   libraries, versions.
7. **Left panel = Sessions-first** (Sessions · Layers · Components · Libraries · Skills). **Right
   panel = Figma's.** **Quick Edit toolbar** (Move, Select elements, Visual edits…). **Screen
   headers** with a Desktop/Tablet/Phone toggle.
8. **UI theme:** dark neutrals (`#1E1E1E` / `#262626` / `#2D2D2D` / `#3E3E3E`, text `#E1E1E1` /
   `#909090`) + Adobe-style accents ([18](18-ui-theme.md)).
9. **Scope:** the Figma *Design* editor + prototyping + dev handoff + AI collaboration. FigJam,
   Slides, Sites, and widgets are out.

## Open questions

- **Toolbar:** confirm the Quick Edit set and the exact behavior of *Visual edits*
  ([15](15-app-shell-and-navigation.md#3d-floating-toolbar-quick-edits)).
- Component color on canvas: keep Figma's purple, or use the periwinkle accent? ([18](18-ui-theme.md#canvas-overlay-colors))
- Hosting later: self-hostable server, hosted cloud, or both? (Cloud requires the Anthropic API,
  not the adapter.)
- Licensing: open-source core or closed?
- Is `.fig` / Sketch / Penpot import needed early?
- Final product name and crate/package prefix (`vangogh-*` / `@vangogh/*` are placeholders).

## Glossary

- **Engine** — the Rust core (WASM in the browser, native in the server).
- **Shell** — the React/TS application UI.
- **Node** — any object in the document tree (frame, text, vector, instance…). A top-level frame
  is a **screen**.
- **Op** — the smallest serializable change (create / delete / set / move).
- **Transaction** — an atomic group of ops. It is the unit of undo, sync, and attribution.
- **Command** — a named, typed, high-level action that produces a transaction. It is the API
  shared by UI, plugins, and AI tools.
- **Draft** — a copy-on-write overlay of a document where AI suggestions are staged until accepted.
- **Session** — a named AI conversation in a project (one Claude session chain via claude-adapter, forkable). It contains runs.
- **Skill** — a reusable AI capability (`SKILL.md`: instructions, tools, scope, evals).
- **Screen** — a top-level frame, with a device type (Desktop / Tablet / Phone / Custom).
- **Run** — one tracked unit of AI work: prompt, context, steps, draft, outcome, usage.
- **Derived scene** — computed view of the document (layout solved, instances expanded, variables
  resolved) that the renderer draws.
- **Variable** — a typed design token (color, number, string, boolean) with values per *mode*.
