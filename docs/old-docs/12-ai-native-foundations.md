# 12 — AI-Native Foundations

These are the **engine-level** properties that make AI editing safe, precise, and high-quality.
The user-facing AI experience built on them is in [16](16-ai-collaboration.md), and the runtime
is in [17](17-claude-adapter-integration.md). Each item is expensive to retrofit and cheap to do
now, so most land in Phases 0–2.

## The target (for context)

Later, an agent should be able to:
- read a page or selection and understand it as UI ("a settings screen with a nav bar and a
  list of toggle rows using `ListItem/Toggle`"),
- make on-system edits ("add a danger zone section", "make this responsive", "apply dark mode"),
- generate new screens from prompts, sketches, or code using the team's components and tokens,
- review designs (consistency, accessibility, token usage) and propose fixes,
- collaborate live, with its changes previewable, attributable, and reversible.

## Foundation requirements

### F1. One typed command API (already core: [02](02-architecture.md))
- Every action is a **command** with a name, JSON Schema for its arguments, a description, and
  a result schema, all defined once in `vangogh-schema` / `vangogh-commands`.
- Two levels:
  - **Low-level ops:** create / delete / set / move.
  - **Semantic commands:** `layout.addAutoLayout`, `component.insertInstance`,
    `variable.bind`, `node.align`, `text.setContent`, `style.apply`, `frame.setMode`…
- From that registry we can **generate** the TS SDK, plugin API, command palette entries, docs,
  and LLM tool / MCP definitions. Nothing is hand-maintained twice.
- **Acceptance test:** the command registry covers 100% of UI actions, verified by a CI check
  that every UI handler dispatches via `exec()`.

### F2. Headless engine
- `vangogh-cli` and `vangogh-server` run the full engine natively: open, query, mutate, layout,
  render, and export with no browser.
- This makes agents fast, scalable, and testable server-side, and enables evaluation suites
  ("did the agent produce a valid, on-system design?").

### F3. LLM-readable document representation
- A compact, lossless-enough **text serialization** of a subtree, designed for model context,
  for example a JSX-like outline:

```jsx
<Frame id="12:40" name="Settings" w={390} h={844} layout="vertical" gap="space/md" pad="space/lg" fill="color/bg/surface" mode={{theme:"dark"}}>
  <Instance id="12:41" of="NavBar" props={{title:"Settings", back:true}} />
  <Frame id="12:42" name="List" layout="vertical" gap={0} w="fill">
    <Instance id="12:43" of="ListItem/Toggle" props={{label:"Notifications", on:true}} />
    …
  </Frame>
</Frame>
```

- Token- and component-first: shows `color/bg/surface`, not `#121212`, when bound.
- Configurable detail levels (outline only → full properties) and truncation for large trees.
- **Reverse parser:** the same syntax compiles back to commands (create or patch by `id`), with
  validation and error messages a model can act on.

### F4. Query engine
- Selector syntax ([03](03-document-model.md#querying)) + reverse indexes (by component,
  variable, style, font) let an agent find exactly what to change without dumping the whole file.

### F5. Visual snapshots
- `render(node, {scale, format})` for any node, in the browser or headless.
- **Set-of-marks** mode: overlay node IDs and bounds on the snapshot so vision models can refer
  to elements precisely.
- Before/after diff images for transactions.

### F6. Staged changes (suggestion mode)
- A transaction can be applied to a **draft layer** (copy-on-write overlay of the document)
  instead of the real document.
- The renderer can show draft changes as a ghost or preview. Users accept or reject the whole
  draft or individual nodes or properties.
- Built on the same machinery as branching ([10](10-collaboration-and-persistence.md#version-history)).
- Design `vangogh-doc` now so a `DocView` can be `Base` or `Overlay(base, delta)`. All read APIs go
  through `DocView`.

### F7. Attribution & provenance
- Every transaction carries `actor` (`User | Plugin | Agent{id, run_id}`), a label, and an
  optional `intent` (the prompt or task reference).
- Enables "undo everything the agent did in this run", per-node history, audit trails, and
  training and evaluation data.

### F8. Agent as a multiplayer participant
- Agents connect through the same sync protocol with their own session, presence (cursor,
  selection, "working on…"), and rate limits.
- Permissions: an agent acts with a scoped token (e.g. edit only page X, or suggestion-only).

### F9. Semantic metadata on nodes
- `Semantics { role, label, description, intent, code_link }`:
  - `role`: button, link, input, heading(level), nav, list, listitem, image, icon, card, dialog…
  - `code_link`: repository path / component name / props mapping for the code counterpart.
- Editable in the UI (annotations panel). Inferred defaults for components (from name and
  description). Feeds accessibility checks, code generation, and AI understanding.

### F10. Design-system knowledge as data
- Components: description, property docs, usage notes, do/don't examples (as linked frames).
- Variables: description, scopes (where valid), code syntax.
- Exposed via queries such as `designSystem.list()` and `component.describe(key)`. Ready to
  be indexed for retrieval (embeddings) later.

### F11. Machine-checkable quality rules
- A lint engine (`vangogh-lint`) with rules: unbound colors, off-scale spacing, detached styles,
  contrast failures, missing semantics on interactive elements, inconsistent text styles.
- Rules return structured findings (`node_id`, rule, message, suggested command). This becomes
  the feedback loop for agents ("fix all findings") and a UX feature on its own.

### F12. Deterministic, validated, dry-runnable
- `exec(cmd, {dry_run: true})` returns the resulting op diff without applying it.
- Layout and rendering are deterministic across WASM and native (golden tests enforce this).
- Validation errors are structured and explanatory, so models can self-correct.

### F13. Event stream
- Subscribe to `ChangeSummary` events with filters (page, subtree, node types). Agents keep their
  context fresh incrementally instead of re-reading the document.

### F14. Code bridge
- The codegen IR is public. Later AI can go design → IR →
  code and code → IR → design (import React components as components).

## What stays out of the foundation

- Embeddings/vector store for large design-system retrieval (the digest + query tools come first).
- Image generation and raster AI.
- Training or fine-tuning on run data. Runs are logged in a form that makes this possible later.

## Checklist per phase

| Phase | Deliverables |
|-------|--------------|
| 0 | F1 command registry + JSON Schema export, F2 CLI, F7 attribution, F12 dry-run & validation, F6 `DocView` overlay |
| 1 | F4 basic queries, F5 snapshots, F13 change events to server/browser |
| 2 | F3 serialization (read **and** write via `apply_markup`), F5 set-of-marks, F6 drafts as AI suggestions, F8 agent as server-side collaborator |
| 3–4 | Tools for new properties. F4 selector engine + reverse indexes |
| 5 | F9 semantics, F10 design-system metadata, F11 lint engine |
| 7 | F14 codegen IR |
| 8 | Public SDK + MCP server over F1–F14 |
