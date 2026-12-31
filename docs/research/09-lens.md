# 09 — Lens, defined

*2026-11-20. Lens as built (read-only code analysis of `vangogh-capture`, `tools/vangogh-lens/lens.mjs`,
`vangogh-server` `lens.rs`/`live.rs`/`live_bridge.js`/`code_runs.rs`, `vangogh-ai/src/code.rs`, the web UI), the old
docs' intent (`old-docs/research/lens-open-anything.md`, `codebase-to-design.md`, `lens-engine/*`), and industry
research ([`13-industry-research.md`](13-industry-research.md)).*

## The owner's vision

Like Google AI Studio, whatever is built runs instantly. Any repository has a method to run it, as Vercel and
similar providers detect and deploy. If every page can be shown, it can be captured into design. If something is
already an app, you work on it normally: comment on what you don't like, or ask AI to fix it; the AI does it in
real time **on a copy**; then you **apply** the changes to the codebase, on the files the change affects.

## Lens as built

**Summary.** It only goes one way: code becomes a frozen design. It runs JS projects only, finds routes with
regexes and a crawl, and turns CDP snapshots into layers with verified auto layout. The converter is excellent;
the code around it is fragile and dev-checkout-bound. Nothing flows back: captured layers keep no DOM selector and
no file:line. Separately, the piece closest to the vision exists — Interact (the live app in a proxied iframe),
comments on it, and the "Run AI on all comments" code agent — but it edits the user's working tree **in place**
**(verified, `code.rs:1-2`)**, with no copy, no diff review, no verification, and source found by grep.

### Detecting how to run a project

- `probe.rs:791-960` `plan()` is a pure function of a file listing. It needs `package.json`; knows 15 JS frameworks
  by dependency name (`probe.rs:206-264`); runs the `dev`/`start`/`serve` script (`:924`); scores candidate apps in a
  monorepo (`:696-735`); installs with the lockfile's tool (`:167-184`).
- Ladder: Url → Static → Built → Dev → Build → Ask (`:137-144, 935-955`); builds only Vite, Astro, Qwik, Eleventy
  (`:298-306`). No package.json → static folder, existing build, or "ask for a URL" (`:843-855`). Django, Rails,
  Python, Go, Docker and Procfile projects are never run.

### Starting the server

- `run.rs` runs each command in its own process group, passes `PORT` and framework port flags, takes the URL from
  stdout or `/proc` sockets; "ready" = `/` answers HTML with status < 500 and no dev-overlay marker
  (`run.rs:1-12, 619-720`).
- Failures are classified by grepping the last log lines (`run.rs:346-406`); a Postgres/MongoDB app stops with
  "It needs a MongoDB database that isn't running" (`:351-356`). Missing env vars get one retry with
  `.env.example` values plus `SKIP_ENV_VALIDATION` (`live.rs:438-443`).
- Everything runs in the user's own folder, including `node_modules` installs; rewritten tracked files are only
  reported (`lens.rs:1042-1056`).

### Finding routes (`lens.mjs:269-511`)

Regex file routes from `src/pages|pages|app|src/app` only (`:284-324`); sitemaps at two fixed paths (`:353`); a
crawl with 4 tabs, 80 ms wait, 400-page cap (`:370-407`); "server-rendered" = ≥2 `<a href>` on `/` (`:456-461`); a
404 = text exactly equals a probe page's (`:488`). Non-deterministic (concurrent, timed, capped); auth-guarded
routes redirect to `/login` and get rejected. The old docs measured 1 of 22 routes on shadcn-admin and 3 of 12 on
rupeeflow.

### Capturing and converting

- One CDP snapshot per route × 1440/768/390, plus image blobs, rasterised SVGs, downloaded fonts. Only
  `documents[0]` is used (`lens.mjs:576, 1138`): iframes become pixels.
- `build.rs` makes a box tree; text becomes one rich layer only when Skia wraps where Chrome did, else one layer
  per line (`build.rs:5-8`).
- `autolayout.rs` infers flex/grid/block layout and verifies it with vanGogh's layout engine within 0.5 px;
  mismatches are pinned or fall back to absolute (`:1-6, 600, 738`). The spike kept 98.6% of containers, but 37%
  needed pinned children.
- Layer names are tag, aria-label or id (`build.rs:1369-1380`): screens read "div, div, div". No components, no
  tokens.
- Streaming: the server runs `node lens.mjs capture --stream` (`lens.rs:1300-1343`) and adds each screen with
  `screen.addCaptured`. No re-capture: every open creates a new file (`lens.rs:523-529`).

### Where it breaks

- Driver path baked in at compile time (`vangogh-capture/src/lib.rs:26-30`); `playwright-core` from apps/web's
  devDependencies (`lens.mjs:29-30`); Chromium looked up only under `~/.cache/ms-playwright/*/chrome-linux64`
  (`lens.mjs:173-181`, so macOS fails); `node` must be on PATH; apps needing a database or env fail.

### Live app, Interact and the code agent

- `live.rs` re-runs the Lens plan; the dev server runs in the user's folder (`live.rs:421-450`) behind a loopback
  proxy that strips CSP/X-Frame-Options and injects `live_bridge.js` (`live.rs:1-18`). The bridge reports navigation
  and errors, isolates storage per frame, and handles picking: a selector (test-id → id → nth-of-type), label, text
  and ≤600 chars of outerHTML (`live_bridge.js:146-200`).
- The code agent (`vangogh-ai/src/code.rs`) edits the codebase in place. Tools: list, search, read, edit, create,
  reply, finish (`code.rs:92-186`). It can't run commands (no typecheck/lint/build), can't take screenshots, can't
  see the design. HMR shows each change. Undo restores per-comment before/after file snapshots
  (`code.rs:495-520`; `code_runs.rs:1-13`). The UI shows only "N files changed in the code · Live · Undo"
  (`CommentLayer.tsx:45-77`). No diff view, no apply step, no branch or worktree — nothing in the crates uses git
  worktrees **(verified)**.
- No DOM → source mapping: the prompt tells the agent to grep for text and class names (`code.rs:84`). A comment on
  a captured screen arrives as "Left on the captured screen 'Home · Desktop' (a picture of the app, not live)"
  (`comments.rs:433-436`).
- Visual edits (`VisualEditsInspector.tsx`) run design commands on layers; they never touch code. The live app and
  the captured screens are two disconnected worlds.

## What the old docs intended vs what exists

- `codebase-to-design.md`: run the app; verified auto layout; file:line source tags plus the React fiber tree;
  components and tokens; live re-capture; design → code as targeted deltas ("`Card.tsx:42` gap 16→24") from the
  codegen IR. **Built:** capture and verified auto layout only.
- `lens-open-anything.md` L0–L10: **built** L1 (probe), L2 (runner, JS only), L8 (in the app). **Not built:** L0
  corpus, L3 routes v2 (the regexes it lists as bugs are still there), L4 iframes/shadow DOM/bundled Chromium, L5
  source links (no `source` field on nodes), L6–L10 components, tokens, live re-capture, Storybook, non-JS backends.
- `lens-engine/DIRECTION` + `DECISIONS`: entirely about capture speed (time to first editable screen, package store,
  seeded databases, sandboxing), ~59 worker-weeks. Design → code isn't mentioned. "A copy of the project to run in"
  was **rejected** (installs go in the project folder).

### Where the design itself was flawed

1. Lens was framed as an **import**, making the design a dead copy that drifts at once. The running app should be
   the main surface; capture is secondary.
2. Design → code was missing and made to depend on source links that were never built.
3. Working on a copy was rejected — the opposite of what's wanted.
4. "Run any repo" became JS heuristics plus log-grepping instead of buildpack-style detection with a data story.
5. Pixel-fidelity work (ΔE, Skia gamma) matters little when the thing being edited is code.

## The definition

> **Lens: open any repo and see every page running live on the canvas. Change it by commenting, pointing,
> dragging or asking AI. The AI changes a copy in real time; you review the diff and apply it to exactly the files
> it touched.** Capturing pages into design layers is a second mode for free exploration; those layers stay linked
> to source, so design edits flow back as code changes.

### Parts

| Part | What it does | Built from |
|---|---|---|
| **Run recipe** — `.vangogh/run.json`, committed to the repo | Per app: root, package manager, install command, dev command with `$PORT`, readiness probe, required env var names (seeded from `.env.example`), services (compose/database), seed routes, auth bootstrap (log in once → saved browser session) | Deterministic detection first (Railpack/Vercel-style rules: `packageManager` field → lockfile → workspaces → framework → scripts; import `devcontainer.json`, Procfile, `docker-compose.yml`, `.replit` when present). Fallback: an agent runs the app, reads errors, asks the user for missing secrets, writes the recipe, verifies it with a health probe and a screenshot. Reuse `run.rs`; widen `probe.rs` beyond JS; bundle the browser driver (or move to a Rust CDP client). |
| **Copy** | A git worktree on a `vangogh/<session>` branch; dependencies shared (pnpm store, hardlinks/reflinks); its own port; database isolation as an option | New — no worktrees exist today. |
| **Every page live** | Route map from the framework's router (Next app/pages, Remix, SvelteKit, Astro, React Router config via AST), then sitemap, crawl, agent, manual add. Each route × device is a live frame on the canvas. | Reuse the `live.rs` proxy and `live_bridge.js`; rewrite route discovery. |
| **Source map** | A dev-only build plugin injected into the copy only (Vite/webpack/Next/Babel/SWC) adds `data-vg-src="file:line:col"` plus the owner-component chain; runtime fallbacks: React 19 component stacks + source maps (`_debugSource` was removed), Svelte `__svelte_meta`, Vue file info | New. On edit, ask "this instance (props at the call site) or every use (the component definition)?" |
| **Change** | Comment or ask AI → the code agent works on the copy with read/search/edit **plus** run commands (typecheck, lint, test — allowlisted) **plus** screenshot/visual verification. Direct visual edits: Tailwind classes, text and literal props rewritten through the AST with instant preview; anything else goes to the agent with file:line, component, computed styles and before/after screenshots. | Reuse `code.rs` safety rails (path resolution, secrets, lockfiles, per-edit snapshots); merge it into the one agent loop. |
| **Apply** | The copy's changes grouped by design change, shown per file/hunk; apply = 3-way merge of the touched files into the user's checkout (or a branch + PR), with a warning if the real files changed meanwhile; undo = revert | New. |
| **Capture (second mode)** | Stable screens keyed by route × breakpoint; re-capture as diffs; every layer carries its `codeLink` (file:line, component); a design edit becomes a structured delta (layer tree, tokens, component mappings — the codegen IR diff) that the agent applies to just those files | Reuse the `vangogh-capture` converter; infer auto layout from flexbox, freeze grid/absolute subtrees; script state capture (hover, open menus, empty and error states). |

### What lives where

Everything that touches processes, files, git or secrets is backend (run recipes, dev servers, worktrees, proxy,
source-map plugin injection, code agent, git apply, capture). The browser shows live frames (iframes through the
proxy), the pick overlay, comments and the diff review. See [`11-backend-frontend.md`](11-backend-frontend.md).

### Build order

1. **L1 — Run anything.** Recipe format, deterministic detection, agent fallback, packaged browser driver.
2. **L2 — Copy and every page live.** Worktree service, route map, live frames on the canvas.
3. **L3 — The fix loop (the product).** Source map, comment/ask-AI on the copy, agent with commands and visual
   verification, diff review and apply.
4. **L4 — Direct visual edits.** AST fast path for Tailwind/text/literal props.
5. **L5 — Capture with links, and design → code.** codeLink on captured layers, re-capture diffs, IR deltas to the
   agent.

Scope v1 to JS web apps (React, Next, Vite; Tailwind fast path). Other stacks go through the agent fallback.
**Park**: the lens-engine speed programme, further pixel-fidelity tuning, SwiftUI/Compose emitters.

### Reuse, rewrite, park

- **Keep**: `run.rs` (process groups, ports, readiness, failure classifier); `live.rs` proxy + `live_bridge.js`
  (injection, CSP stripping, WebSocket passthrough, picking, pins); `code.rs` workbench safety and `code_runs.rs`
  logs and comment anchors; the capture converter (`snapshot`, `build`, `autolayout`, `css`, `fonts`, `assets`,
  `convert`, with `roundtrip.rs`/`diff.rs` as test oracles); codegen `ir.rs`/`lower.rs` for describing changes.
- **Widen**: `probe.rs plan()` (pure and fixture-tested) to Python, Ruby, PHP, Go, Docker/compose, Procfile,
  devcontainer.
- **Rewrite**: `lens.mjs` route discovery; Chromium/playwright resolution and `driver_path`; `lens.rs`'s "a new file
  per capture" → stable screens with diff re-capture; add source mapping.
- **Park**: package store, Postgres seeding, CRIU, pixel tuning.

### Swarm tie-in

Code tasks in Lens get one worktree per agent thread — parallel variants of a fix, each with its own dev server.
That is exactly where Storm's worktree model fits ([`12-swarm-and-providers.md`](12-swarm-and-providers.md)).
