# 01 — Vision & Principles

## Vision

Build an **interactive, safe, and great human–AI collaborative design tool**: a
professional, browser-based design editor with Figma-level fidelity, performance, and interface,
where AI works *inside* the design workflow rather than beside it.

- You **point** at something (inspect, select, comment) and the AI gets precise context.
- You **comment** and ask the AI to fix it on the spot. It replies in the thread with a
  reviewable suggestion.
- You **reference** elements, screens, tokens, and comments in a chat to direct bigger work.
- **Every piece of work is tracked:** who or what changed what, why, at what cost, and how to
  undo it.

The base must stand alone as a great design tool (we copy Figma's proven ideas and UI). The AI
layer is safe because the core gives humans, plugins, and AI agents **one typed command API with
the same validation, undo, and attribution**.

## Who it is for (initial)

| Persona | Needs from the foundation |
|---------|---------------------------|
| Product / UI designer | Fast canvas, precise vectors and type, auto layout, components, variables, prototyping |
| Design-system maintainer | Components with variants and properties, styles, variables with modes, libraries |
| Developer | Inspect, specs, token-aware code export, asset export |
| Designer working with AI | Inspect → comment → AI fix. Selection references in chat. Suggestions to accept or reject. Clear tracking |
| AI agent (as a collaborator) | Typed command API, readable document representation, headless rendering, scoped and staged changes |

## Goals

1. **Fidelity.** Vector rendering, typography, effects, and blending that match what designers
   expect from Figma and Sketch. Exports are pixel-accurate.
2. **Performance.** 60 fps pan and zoom on documents with 100k+ nodes. Instant feedback during
   drags. Files open in about 2 s.
3. **Design-system native.** Components, variants, component properties, styles, and variables
   (tokens with modes) are core concepts, not add-ons.
4. **Layout that maps to code.** Auto layout behaves like a predictable subset of CSS flexbox and
   grid, so handoff and code generation are faithful.
5. **Everything is an operation.** Every change, from UI, keyboard, plugin, or agent, goes through
   one typed, serializable, undoable command and op layer.
6. **Multiplayer-ready model.** Stable IDs, fractional ordering, and property-level ops so
   real-time collaboration plugs in without redesigning the model.
7. **One engine, every runtime.** The Rust engine runs in the browser (WASM) and natively (server,
   CLI, desktop, agents) with identical behavior.
8. **AI in the workflow.** Inspect, comment, chat references, quick prompts, and review are all
   AI-capable from Phase 2 ([16](16-ai-collaboration.md)).
9. **Safe and tracked AI.** Suggest-by-default, scoped tools, budgets, per-run undo, and a
   complete run log.
10. **A full product.** Home, projects, files, screens, editor, settings, and activity, with a
    Figma-familiar interface ([15](15-app-shell-and-navigation.md)).

## Non-goals (for the foundation)

- Whiteboarding (FigJam), slides, website publishing, widgets.
- Raster painting or photo editing beyond basic image adjustments.
- Native mobile editing apps (a viewer or prototype player on mobile is fine).
- Autonomous AI that edits without visibility. The AI always works through reviewable,
  attributable runs.
- Image generation models and raster AI tools (for the foundation).
- Full `.fig` binary compatibility.

## Design principles

1. **The document is the source of truth; everything else is derived.** Layout results, absolute
   transforms, resolved instances, and resolved variables are computed caches, never stored state
   that can drift.
2. **One way to change things.** UI, shortcuts, the plugin API, and future AI all call the same
   command registry. No hidden mutation paths.
3. **Model first, UI second.** The shell is a thin client over a headless engine. If a feature
   cannot be driven programmatically, it is not finished.
4. **Design semantics over raw geometry.** Prefer "this is an auto layout stack with 16 gap bound
   to `space/md`" over "these rectangles are at x=16, x=48". Semantics are what make AI editing
   and code export good.
5. **Predictable over clever.** Layout, snapping, and override rules should be explainable in one
   sentence each. Surprises erode trust for humans and models alike.
6. **Performance is a feature.** Budgets are defined up front ([14](14-quality-performance-testing.md))
   and enforced in CI.
7. **Familiar by default.** Match Figma's mental model, terminology, and shortcuts where sensible,
   to lower switching cost. Innovate where it matters: AI, semantics, and code fidelity.
8. **Reversible everything.** Every transaction is undoable, attributable (who or what made it),
   and inspectable.

## Success criteria for the foundation

- A designer can rebuild a real product screen set (e.g. 20 screens and a component library with
  variants and light/dark modes) without hitting a missing core feature.
- Exported SVG/PNG matches canvas rendering in golden tests.
- A script using only the public command API can build the same screen set headlessly through
  the native CLI.
- A designer can inspect an element, comment "@ai fix the contrast", and accept a correct,
  on-token suggestion in under 30 seconds, with the run fully visible in Activity.
- Performance budgets pass on a 100k-node benchmark document.
