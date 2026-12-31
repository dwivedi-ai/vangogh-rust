# 13 — Industry research: running any repo, sandboxed edits, visual edits to code, design to code, page capture

*Web research, 2026-11-20. "Unverified" marks claims found only in secondary sources or not found at all.*

## 1. Google AI Studio Build and Firebase Studio

- **Old Build apps (2025)** were client-only: `index.html` loaded libraries through an importmap from aistudiocdn.com
  or esm.sh, with no install or build step — hence instant. Only forum evidence; Google's docs don't describe it.
  ([forum](https://discuss.ai.google.dev/t/troubleshooting-tip-aistudiocdn-com-domain-alias-in-importmap-may-cause-app-load-failure/111491))
- **Relaunch 2026-03-18 (Antigravity agent): full-stack in a dev container.** Client React, Angular or Next.js;
  server Node.js. "When developing in Build mode, your app is in a dev container." The agent runs npm install
  itself; secrets stay server-side; Firebase (Firestore, Auth) provisioned automatically; two-way GitHub sync and
  repo import. ([blog](https://blog.google/innovation-and-ai/technology/developers-tools/full-stack-vibe-coding-google-ai-studio/),
  [full-stack docs](https://aistudio.google.com/docs/aistudio-fullstack),
  [build mode](https://aistudio.google.com/docs/aistudio-build-mode))
- **Deploy**: each app becomes one Cloud Run service; the Starter tier publishes 2 apps without a GCP project.
  ([docs](https://ai.google.dev/gemini-api/docs/aistudio-deploying))
- **Firebase Studio** workspaces were cloud VMs configured by `.idx/dev.nix`; `idx.previews` holds a command like
  `npm run dev -- --port $PORT`. It shuts down 2027-03-22.
  ([previews](https://firebase.google.com/docs/studio/preview-apps), [migration](https://firebase.google.com/docs/studio/migrating-project))
- **What "instant" means**: Google controls the template — a fixed framework menu, known entry points,
  preinstalled dependencies, a warm container. It is not a general runner for arbitrary repos. Preview isolation
  details are undocumented (unverified).

## 2. How hosting platforms detect and run arbitrary repos

- **Vercel** — `@vercel/frameworks`, ~60+ presets in `frameworks.ts`; each preset has `detectors`
  (`every`/`some`, `path`, `matchContent`, `matchPackage`) and install/build/dev settings (e.g. `next dev --port
  $PORT`, `vite --port $PORT`). Monorepos: the user sets Root Directory; the Turborepo filter is inferred.
  ([frameworks.ts](https://github.com/vercel/vercel/blob/main/packages/frameworks/src/frameworks.ts),
  [monorepos](https://vercel.com/docs/monorepos/turborepo))
- **Netlify** — `@netlify/build-info` detects in layers: package manager → workspaces → build systems →
  frameworks → build settings; `netlify dev` overrides via `[dev] command` and `targetPort`; the classic failure is
  hanging on "Waiting for framework port". ([build-info](https://github.com/netlify/build/tree/main/packages/build-info),
  [local dev](https://docs.netlify.com/cli/local-development))
- **Railway Railpack** (default since 2025-09; Nixpacks unmaintained) — package manager: `packageManager` field →
  lockfiles → `engines`; start: `start` script → `main` → `index.js/ts`; SPA output per framework; workspaces and
  Nx; overrides via `RAILPACK_*` or `railpack.json`. ([node](https://railpack.com/languages/node),
  [changelog](https://railway.com/changelog/2025-09-19-railpack-default))
- **Cloud Run source deploy** — a Dockerfile if present, else Google buildpacks; Node runs `scripts.start` or `npm
  start`; lockfile order yarn → pnpm → bun → npm. ([deploy](https://docs.cloud.google.com/run/docs/deploying-source-code),
  [buildpacks](https://docs.cloud.google.com/docs/buildpacks/nodejs))
- **Heroku / Cloud Native Buildpacks** — each buildpack's `bin/detect` in order; a Procfile wins, else the
  `start` script. ([lifecycle](https://buildpacks.io/docs/for-buildpack-authors/concepts/lifecycle-phases/),
  [heroku](https://devcenter.heroku.com/articles/nodejs-behavior-in-heroku))
- **Render** — build and start commands declared in the UI or `render.yaml`; no auto-detection verified.
  ([blueprint](https://render.com/docs/blueprint-spec))
- **Replit** — `.replit` sets `run`/`entrypoint` and `[[ports]]`; `replit.nix` lists system dependencies.
  ([ports](https://docs.replit.com/features/project-setup/ports))
- **devcontainer.json** — the richest open spec: image/build, features, `forwardPorts`, `portsAttributes`,
  lifecycle hooks (onCreate → updateContent → postCreate → postStart → postAttach), `containerEnv`/`remoteEnv`.
  ([reference](https://containers.dev/implementors/json_reference/))
- **Agents that write the run config** — Cursor (2026-05-13): the agent inspects the repo, works out tools and
  dependencies, asks questions, flags missing credentials, validates, and writes a versioned Dockerfile, falling
  back to a base image with warnings. ([blog](https://cursor.com/blog/cloud-agent-development-environments)) GitHub
  Copilot: you write `copilot-setup-steps.yml`; failed steps don't stop the agent.
  ([docs](https://docs.github.com/en/copilot/how-tos/use-copilot-agents/coding-agent/customize-the-agent-environment))
- **The gap**: most detect production build/start. A live preview needs the dev command, a port, a readiness
  signal and HMR. None infer secrets or databases; those are always declared.

## 3. Sandboxed copies for AI edits with live preview

- **WebContainers (Bolt.new)** — Node in the browser on WebAssembly + a Service Worker; only JS/WASM (no native
  addons, no Postgres; Python experimental); commercial licence required for for-profit production use. Good for
  generated greenfield apps, poor for existing repos. ([troubleshooting](https://webcontainers.io/guides/troubleshooting),
  [enterprise](https://webcontainers.io/enterprise))
- **E2B, CodeSandbox SDK** — Firecracker microVMs (E2B ~150 ms starts; CodeSandbox fork/hibernate/resume, 0.5–2 s).
  **Daytona** — Docker by default; claims <90 ms, measured ~742 ms by a third party. Pricing ~$0.05 per vCPU-hour;
  most comparisons come from competing vendors. ([guide](https://www.beam.cloud/blog/2026-sandbox-guide),
  [comparison](https://blog.logrocket.com/comparing-ai-agent-sandbox-platforms-e2b-modal-daytona-and-more/))
- **Vercel Sandbox** (GA 2026-01-30) — Firecracker, sub-second starts, snapshots (30-day default expiry), up to 15
  ports, billed on active CPU. ([blog](https://vercel.com/blog/vercel-sandbox-is-now-generally-available))
- **Local git worktree + the project's own dev server** — both direct competitors chose this. **Onlook desktop**:
  each project is a worktree on a new branch, started with its own dev command, pages shown in webviews; changes
  reach the repo "only through git, usually as a pull request"; "Your code never runs on Onlook's servers."
  ([architecture](https://docs.onlook.com/developers/architecture)) **Figma Make on local code** (beta 2026-05-28):
  edits become local commits, then a branch and PR. ([blog](https://www.figma.com/blog/figma-make-now-on-your-local-code/))
- **Trade-offs for a local, desktop-first tool** — local wins on fidelity (native deps, databases, `.env`, private
  registries, VPN, real HMR, free); local costs: no isolation (untrusted code runs with the user's privileges),
  duplicated `node_modules`, port collisions, database state shared with the real checkout. Cloud gives isolation
  and parallel variants but struggles to reach secrets, databases and VPN-only resources.

## 4. Visual editing of a running app with write-back to source

- **React 19 removed `_debugSource`** (PR #28265, confirmed by a maintainer: "the internal fiber structure is
  internal and will break between any release"); DevTools now resolves source lazily from component stacks
  (PR #28351). This broke LocatorJS and react-dev-inspector-style tools.
  ([issue](https://github.com/facebook/react/issues/29092))
- **Replacements** — build-time attributes (TanStack's `data-tsd-source="file:line:col"`; code-inspector-plugin
  for Vite/webpack/Rspack); runtime resolution (`element-source`, behind react-grab, supports React, Preact, Vue,
  Svelte, Solid — mechanism unverified); Svelte's `__svelte_meta.loc`; Vue DevTools opening files through Vite.
  ([TanStack](https://tanstack.com/devtools/latest/docs/source-inspector),
  [element-source](https://dev.to/jqueryscript/element-source-resolve-dom-element-source-locations-at-runtime-2ki9),
  [svelte inspector](https://github.com/sveltejs/vite-plugin-svelte/blob/main/docs/inspector.md))
- **Onlook v1** injected `data-oid` at build time, mapped oids to file/component through an AST pass and edited
  Tailwind classes on the AST — Next.js + Tailwind only (partly unverified). **Onlook desktop** dropped that: you
  double-click an element, get an inline chat, and the agent edits the real files; "works with all web frameworks".
  ([README](https://raw.githubusercontent.com/onlook-dev/onlook/HEAD/README.md))
- **Lovable** — a custom Vite plugin gives every JSX element a stable id; the project is held as an AST in the
  browser; `className` rewritten on the AST; a client-side Tailwind generator gives an optimistic preview; admits
  failure on nested components and dynamic expressions. ([blog](https://lovable.dev/blog/visual-edits))
- **v0 Design Mode** — credit-free direct edits for Tailwind/shadcn only; "Apply" creates a reviewable version.
  ([docs](https://v0.app/docs/design-mode)) **Cursor 2.2 visual editor** (2025-12-11) — drag elements, edit styles
  with your tokens, React props and variants; the agent "finds the relevant components and updates the code"
  (mapping undocumented). ([blog](https://cursor.com/blog/browser-visual-editor)) **Builder.io Fusion** — a git
  branch per session ending in a PR; React, Next, Svelte, Vue, Angular; indexes your components.
  ([blog](https://builder.io/blog/introducing-fusion))
- **Instance vs definition** — a compile-time id points at the JSX definition, so editing inside `<Button>` changes
  every use; Onlook checks parent/child relationships; Cursor exposes props for call-site edits; the rest is left
  to the agent.
- **Tailwind vs CSS modules** — deterministic edits are reliable only for Tailwind `className`; CSS modules and
  CSS-in-JS go to the agent.

## 5. Design → code in industry

- **Figma Code Connect benchmark** (2026-08-05): with Code Connect, task time −19.6%, tokens −29.5%, quality 2 → 3
  of 4; mapping coverage "the single biggest factor"; without mappings agents rebuild UI from primitives —
  "visually close" but "not even functional". ([blog](https://figma.com/blog/the-benefits-of-code-connect-in-mcp))
- **Thoughtworks Radar Vol 35** (2026-11-04): Code Connect at Trial; "Figma-to-code generation is only as reliable
  as the underlying design system"; per component, not per screen; layout, state and navigation need humans.
  ([radar](https://www.thoughtworks.com/radar/tools/figma-code-connect))
- **Figma MCP** default output is React + Tailwind, meant as a reference to adapt.
  ([docs](https://developers.figma.com/docs/figma-mcp-server/tools-and-prompts)) Dev Mode codegen plugins render
  snippets without connecting to the codebase. ([docs](https://developers.figma.com/docs/plugins/codegen-plugins))
- **Builder Visual Copilot** moving to automatic component indexing (~70% mapping accuracy, vendor figure).
  ([guide](https://www.builder.io/c/docs/component-mapping-migration-guide)) **Locofy** needs designs tagged and
  restructured into auto layout first. ([docs](https://www.locofy.ai/docs/classic/tagging/auto-tagging-by-layer-name))
- **Why raw exports get thrown away**: absolute positioning; no component boundaries or props; ignores tokens,
  state and logic; cleanup costs more than rewriting (vendor and blog sources; no rigorous survey found).
  ([article](https://thenewstack.io/how-a-component-first-approach-fixes-figma-to-code/))
- **Convergence**: the agent edits the real repo using the design as a spec, ending in a PR — Figma Make local,
  Builder Fusion, Onlook, Cursor, AI Studio's GitHub sync.
  ([article](https://venturebeat.com/technology/are-designers-the-new-swes-figma-makes-new-two-way-github-integration-turns-designs-into-live-production-code-with-built-in-governance))

## 6. Capturing a running page into design layers

- **Figma code-to-canvas** (`generate_figma_design`): the agent starts the local server, injects a capture script
  and opens a browser (Playwright for live sites); output is "flat layers, without a connection to your
  libraries"; matching variables bound if a library exists; states captured manually.
  ([docs](https://developers.figma.com/docs/figma-mcp-server/code-to-canvas/))
- **html.to.design**: URL import only for public pages (extension for authenticated/CAPTCHA pages); auto layout
  optional; missing fonts mapped or downloaded; hover variants become components; flow recording gives one frame
  per step; multiple viewports and light/dark. ([features](https://html.to.design/docs/free-features),
  [bot-protected](https://html.to.design/docs/bot-protected-sites))
- **Practitioner reports** (July 2026): such tools "break the page layouts, fail on complex CSS grids/JavaScript"
  and produce "messy, unorganized layer structures".
  ([forum](https://forum.figma.com/ask-the-community-7/looking-for-ootb-capability-or-reliable-way-to-extract-live-webpage-content-into-figma-tried-builder-io-html-to-design-56218))
- **Underlying problems**: CSS grid, absolute positioning and transforms don't map to auto layout; web fonts often
  aren't installed; hover, open menus, empty and error states don't appear in one snapshot; auth needs a real
  session; every capture loses component identity.

## Recommendations for Lens

1. **A two-tier run manifest committed to the repo** (`.vangogh/run.json`): per-app root, package manager, install,
   dev command with `$PORT`, readiness probe, env var names, services, seed routes, auth bootstrap. Detect
   deterministically first (Railpack/Vercel-style rules; import devcontainer, `.replit`, Procfile); else an agent
   runs the app, reads the errors, asks for secrets, writes the manifest and checks it with a health probe and a
   screenshot.
2. **Default to a local worktree plus the app's own dev server with HMR** (Onlook, Figma Make). Share dependencies
   (pnpm store, hardlinks); own port and optionally own database per copy; "Apply" is a 3-way merge of only the
   touched files, with a drift warning. Cloud microVMs as an option for untrusted repos or parallel variants.
3. **Layered source mapping without `_debugSource`**: inject `data-vg-src="file:line:col"` plus the owner-component
   chain in the copy only; fall back at runtime to React 19 component stacks + source maps, Svelte and Vue metadata;
   use the owner chain to ask "this instance or all uses?".
4. **Route edits by type**: AST fast path for Tailwind `className`, text and literal props, with optimistic preview;
   everything else to the agent with file:line, component, computed styles and before/after screenshots; always
   show the diff.
5. **Reposition codegen as spec-to-agent**: captured layers keep source and component links; a design edit becomes
   a structured delta the agent applies to the real files. Keep emitters for greenfield export only. When
   capturing, infer auto layout from flexbox only, freeze grid/absolute subtrees, script state capture.
