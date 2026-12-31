# 01 — System overview: how vanGogh is built and how it works

*As of `c278e85`, 2026-11-19.*

## What it is

An AI-native design tool: an infinite canvas with screens, components and auto layout, where Claude works
alongside you and stages changes as suggestions you accept or reject. Every change is attributed and undoable.
A local Rust server holds the documents; the browser is a sync client with a Skia canvas compiled to WebAssembly.

## Shape of the repository

~1,591 tracked files, ~250k lines of Rust, TypeScript and Python, written in about six weeks (900 of 912 commits
in October 2026, by parallel AI-agent "lanes"; 101 merge commits). Crates were renamed from `baby-*` to
`vangogh-*`. 411 commits in the public history are empty (docs-only commits whose docs were filtered out).

| Area | Lines (code) | Role |
|---|---:|---|
| `apps/web` | 71.9k (≈40k prod, 10k unit tests, 11.4k e2e) | React app: shell, editor, panels, canvas overlays, e2e scripts |
| `crates/vangogh-server` | 30.8k | Local server: project folders, live sync (WebSocket), AI runs, Lens, versions, hosted mode |
| `crates/vangogh-commands` | 24.1k | The command registry (134 commands), markup, variants, tests |
| `crates/vangogh-ai` | 13.1k | Agent loop, providers, tools, context, research, evals, code agent |
| `crates/vangogh-codegen` | 12.9k | Design → HTML/Tailwind/React/SwiftUI/Compose |
| `crates/vangogh-doc` | 10.6k | Document, ops, transactions, undo, drafts, instances, selectors, layout pass |
| `crates/vangogh-lint` | 10.0k | Design lint rules |
| `crates/vangogh-schema` | 8.6k | Node and property types (exported to TS with ts-rs) |
| `crates/vangogh-capture` | 8.1k | Lens capture: page snapshot → design layers |
| `crates/vangogh-tokens` | 7.2k | Design tokens (W3C DTCG) import/export |
| `crates/vangogh-layout` | 6.3k | Auto layout (flex + grid), constraints |
| `packages/engine` | 5.7k (mostly generated) | TS client: generated types, DocMirror, SyncClient, wasm wrapper |
| `crates/vangogh-render` | 5.2k | Skia renderer, text measurement, export |
| `tools/claude-adapter` | 4.2k | Vendored Python adapter: Messages-API facade over `claude -p` |
| `crates/vangogh-store` | 4.2k | Storage traits; filesystem and Postgres implementations |
| `crates/vangogh-mcp` | 3.6k | MCP server so external agents design inside tracked runs |
| `crates/vangogh-sync` | 3.2k | Hosted multiplayer protocol |
| `crates/vangogh-auth` | 3.1k | OAuth, magic links, password hashing, encryption (hosted) |
| `crates/vangogh-loadtest` | 2.9k | Load tests for hosted mode |
| `crates/vangogh-versions` | 2.6k | Git-backed version history (gix) |
| `packages/ui` | 1.7k | UI kit (Radix) |
| `crates/vangogh-cli` | 1.7k | `vangogh` command-line tool |
| `crates/vangogh-wasm` | 1.4k | The browser engine (Skia, Emscripten) |
| `tools/vangogh-lens` | 1.4k | `lens.mjs`, the Playwright capture driver |
| `crates/vangogh-bench` | 1.4k | Performance budgets |
| `crates/vangogh-geometry` | 1.0k | Affine transforms, bounds, paths |
| `crates/vangogh-io` | 0.4k | File format read/write |
| `crates/vangogh-layout-web` | 0.2k | Second wasm module (wasm-bindgen) for layout previews |

Rust: ≈117k lines in production files, ≈41k in test files (plus 138 inline test modules). TypeScript: ≈50k
production, ≈11k unit tests, ≈11k e2e.

## Runtime picture

```
React app (apps/web)  ── 31 zustand stores, react-query for server lists
   │ exec(command, json) over WebSocket          ▲ "applied" transactions, AI events
   ▼                                              │
vangogh-server (axum, tokio) ── per-document tokio::Mutex<DocState>
   │  Registry (134 string-named commands) → Doc::apply → derive (variables → instances → text/layout)
   │  persistence: op log (fsync per commit) + snapshot after 2 s quiet + git versions (gix)
   │  AI: agent loop (vangogh-ai) → claude-adapter (Python, uv) → `claude -p` → edits on a copy-on-write Draft
   │  Lens: lens.mjs (Playwright CDP) → vangogh-capture → screens; Live: proxied dev server + bridge script
   ▼
Browser canvas: Skia engine in wasm (document copy #1) + preview doc (#2) + JS DocMirror (#3)
                + layered clones (#4) + vangogh-layout-web docs per call (#5) + usePreview overrides (#6)
```

### The edit path

1. A gesture previews locally (`usePreview` overrides or a preview document) and, on release, sends **one**
   command. Discrete edits (nudges, colour picks, field edits) send a command each.
2. The server plans the command against `&Doc`, applies the ops, runs the derive passes and appends the derived
   ops to the **same transaction**.
3. Under the document lock it appends to the op log with `sync_data`, writes the history file synchronously,
   then broadcasts `applied` (ops only) and acks **(verified, `docs.rs:1130-1172`)**.
4. The browser applies the transaction to the JS mirror and to the wasm engine; the canvas redraws on the next
   animation frame. There is **no optimistic local apply** (a recorded deviation from decision D8).

### The AI path

`ai.run` over the socket → `start_run` → a copy-on-write `Draft` → `agent::run` posts `/v1/messages` (SSE) to the
adapter, which drives `claude -p` with vanGogh's tools over an MCP stub → each tool call plans a command, applies
it to the draft, lints before/after → the ops stream to the browser as ghost suggestions → `conclude` verifies,
gates destructive changes, and stages the draft for review. Accept replays the draft's input ops on the live
document. Runs default to **unlimited** budgets with no read timeout **(verified)**.

### The Lens path (today)

Open a codebase → `probe.rs plan()` picks how to run it (JS only) → the dev server starts in the user's folder →
`lens.mjs` discovers routes (regex + crawl), snapshots each route × three widths through CDP → `vangogh-capture`
builds layers with verified auto layout → screens stream into a **new** file. Separately, Interact shows the live
app in a proxied iframe; comments on it feed a code agent that edits the user's files **in place**. Details in
[`09-lens.md`](09-lens.md).

## Features reachable in the UI

- Home, Starred, Project (grid/list, sort/filter, rename/star/duplicate/delete), Activity, Trash, Screens overview
- Settings: account, appearance, AI, toolbar, devices, keyboard, fonts, storage
- Command palette; new project/file; open folder; open a codebase (Lens); import `.vangogh`
- Editor top bar: File/Edit/View/Object/Text menus, pages, breadcrumbs, sync status, AI pills, missing fonts, zoom
- Tools: move, select-elements, visual edits, interact (live app), hand, frame/section/slice, shapes, image,
  pen/pencil, text, comment, ask-AI prompt, scale, eyedropper
- Left: Sessions (AI chat with chips, mentions, images, handoff, fork, export), Layers, Assets, Skills
- Libraries modal (publish, updates, swap, research notes); Variables view
- Right: Design (position, auto layout/constraints, typography, paints/gradients/images, stroke, effects,
  selection colours, layout grids, export, components/variants/properties, styles/variables, modes), Inspect
  (codegen, CSS, SVG, layer history), Comments, AI Review, Design check, Version history, Frame presets
- Find & replace, export dialog, shortcuts panel
- Stubs with no behaviour: Present, Share (toasts), the Prototype tab, the Measure tool

## Where the weight is (approximate)

| Kind | Examples | Size |
|---|---|---|
| Unreachable scope | Hosted team stack: `vangogh-auth`, `vangogh-sync`, `vangogh-loadtest`, Postgres store, `hosted*.rs`, `accounts.rs`, `access.rs`, `deploy/` — compiled in by default, refused in local mode (`ws.rs:174`) | ~15.7k |
| Optional scope | Lens/capture (dev-checkout-bound), evals compiled into the production library, SwiftUI/Compose emitters | ~12k |
| Duplication | TS mirrors of Rust logic (12 `*.shared.test.ts` pairs, `richText.ts`, `vector.ts`, `layout.ts`, SVG export), second wasm module, two agent loops, three review entry points, two CSS generators in Inspect | ~6–8k |
| Process residue | 864 references to private docs in 374 files; 411 empty commits; 6 orphaned e2e scripts; test hooks in production | – |
| Dead code | About a dozen functions with no callers | small |
