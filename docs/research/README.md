# vanGogh architecture review — November 2026

*Written 2026-11-19 and 2026-11-20, against commit `c278e85` (main). Method: five parallel read-only audits of the
code (canvas pipeline, React app, Rust document core, server, AI/codegen/lint/capture), a review of every design
decision in [`../old-docs/`](../old-docs/README.md), a study of xo-space's Storm engine, and web research. The
most consequential claims were re-checked by hand in the code; those are marked **(verified)**. File:line
references are to `c278e85` and will drift.*

## The short version

1. **The core is good; the system around it sprawled.** The document model (copy-on-write node map, four op
   kinds, fractional indexing, property tests that every command undoes exactly), the crash-safe op log and the
   git-backed versions are solid. Dead code is minimal. The weight is in *scope* (a hosted team stack nobody can
   reach, ~15.7k LOC), *duplication* (TypeScript re-implementations of Rust logic, a second wasm module, six
   copies of the document in the browser, two agent loops) and *process residue* (864 references to docs that
   weren't in the repo, 411 empty commits).
2. **The lag has concrete, fixable causes**, ranked in [`14-refactor-plan.md`](14-refactor-plan.md): the daily
   server is a debug build; every edit fsyncs while holding the document lock; panning re-renders ~20 overlays
   per wheel event and writes localStorage; AI streaming re-renders the canvas per token; drag frames ship JSON
   into wasm and rebuild a document per call for auto-layout previews.
3. **The misbehaviour has concrete causes too**: AI runs are unlimited with no timeout and failures discard the
   staged work; browser layout previews don't measure text (layers jump on commit); stale AI suggestions drop
   ops silently; a panic mid-apply leaves a half-changed document; there are no schema migrations.
4. **The root cause is one unrecorded decision**: the planned `vangogh-scene`, `vangogh-editor` and
   `vangogh-text` crates were never built, so derived state leaked into transactions and interaction logic
   leaked into TypeScript. See [`08-decision-review.md`](08-decision-review.md).
5. **Lens is built backwards** — a one-way import that freezes an app into a picture, plus a code agent that edits
   your working tree in place. It should be *design on your running app*: run any repo, every page live, AI
   changes a copy in real time, you apply a reviewed diff. See [`09-lens.md`](09-lens.md).
6. **Codegen produces standalone files nobody can use in a real codebase**; its IR is valuable as a structured
   spec for an agent that edits real code. See [`10-codegen.md`](10-codegen.md).
7. **A swarm of agents on one canvas is an extension of what exists** (per-session drafts, 8 external runs per
   file). Port Storm's ideas into the Rust server; attach CLI agents through `vangogh-mcp`. See
   [`12-swarm-and-providers.md`](12-swarm-and-providers.md).

## Reading order

| # | Document | Question it answers |
|---|---|---|
| 01 | [System overview](01-system-overview.md) | How is vanGogh built and how does it work? |
| 02 | [Audit: canvas and frame pipeline](02-audit-canvas-pipeline.md) | Why does the canvas lag? |
| 03 | [Audit: React app](03-audit-react-app.md) | What's in the frontend, what's duplicated, what's reachable? |
| 04 | [Audit: Rust document core](04-audit-rust-core.md) | Is the core sound? Where are its costs? |
| 05 | [Audit: server, sync, storage](05-audit-server.md) | Why do edits wait? What's unreachable? |
| 06 | [Audit: AI, codegen, lint, capture](06-audit-ai-codegen-capture.md) | Which features are real, and how reliable are runs? |
| 07 | [Engineering practices](07-engineering-practices.md) | What do Chromium, VS Code, Figma and Rust do that we should copy? |
| 08 | [Decision review](08-decision-review.md) | Which of D1–D46 were right, and which weren't? |
| 09 | [Lens, defined](09-lens.md) | What Lens is today, and what it must become |
| 10 | [Codegen](10-codegen.md) | What codegen is, why it isn't usable, what to do with it |
| 11 | [Backend and frontend](11-backend-frontend.md) | What lives where; team-ready seams |
| 12 | [Swarm and providers](12-swarm-and-providers.md) | Multiple agents on one canvas, multiple providers, Storm |
| 13 | [Industry research](13-industry-research.md) | How others run any repo, sandbox edits, write visual edits back to code |
| 14 | [Refactor plan](14-refactor-plan.md) | The phased, safe plan |
| 15 | [Repo workflow](15-repo-workflow.md) | One repo, branches, docs and decision records |

## Direction the owner set (2026-11-20)

- No team-collaboration features yet, but the architecture must be modular enough to scale to them.
- Lens must be properly defined first: any app runs instantly; every page shown; work on the live app, comment or
  ask AI; the AI changes a copy in real time; apply the changes to the files they affect.
- One repository (this one), with a `development` branch and occasional PRs into `main`.
- A clear backend/frontend split.
- Multiple providers and multiple agent threads on the same canvas, visible as a swarm (inspired by xo-space's
  Storm engine).

## Open decisions

1. Lens v1 scope: JS web apps first (React/Next/Vite, Tailwind fast path), other stacks through the agent fallback?
2. The copy: local git worktree (recommended), cloud sandboxes later for untrusted repos?
3. Apply: 3-way merge into the working tree, or always a branch and PR?
4. Next provider: an OpenAI-compatible API (OpenAI, OpenRouter, Gemini, local) first, CLI agents (Codex, Antigravity) second?
5. Storm: port its ideas into Rust (recommended) or run xo-space as a sidecar?
6. Codegen emitters: delete or feature-gate SwiftUI/Compose?
7. Durability: group commit (lose ≤ ~50 ms of edits on power loss) or fsync per edit outside the lock?
8. Which docs move from `old-docs/` into living, maintained docs (ARCHITECTURE.md, ADRs)?
