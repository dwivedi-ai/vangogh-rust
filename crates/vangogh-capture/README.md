# vangogh-capture — vanGogh Lens

A running web app's screens as an editable vanGogh design ([docs/research/codebase-to-design.md](../../docs/old-docs/research/codebase-to-design.md),
spikes 1–3). Two parts:

- **Capture driver** `tools/vangogh-lens/lens.mjs` (Node + the repo's playwright-core + Playwright's cached Chromium):
  finds the routes, opens each in headless Chrome, and per route × breakpoint writes one CDP
  `DOMSnapshot.captureSnapshot`, plus what a snapshot lacks: image bytes (anything Skia can't decode becomes a PNG),
  inline SVGs rasterized, the fonts Chrome drew each text node with (`CSS.getPlatformFontsForNode`), authored sizes
  from the Typed OM (`auto`, `%`, `max-content`, `fr`), and optionally a screenshot (scrolled viewport tiles).
- **This crate** (Rust, binary `vangogh-lens`): snapshot → box tree (frames, shapes, images, rich text) → verified auto
  layout → a `.vangogh` file that carries its images, plus a `<out>.lens.json` report.

```sh
cargo build --release -p vangogh-capture
B=$CARGO_TARGET_DIR/release/vangogh-lens
$B capture http://localhost:5173 --out app.vangogh --auto-layout          # a running app (dev server or preview)
$B capture ~/code/site --out site.vangogh --auto-layout --diff            # a project folder with a built dist/ (or plain HTML)
$B build app.capture --out app.vangogh --auto-layout --diff --diff-images diffs/   # rebuild from a kept capture
$B reflow app.capture --route /pricing --from 1440 --to 1100           # resize in vanGogh vs Chrome's own layout
$B roundtrip --cases 10000 --dir ~/.cache/vangogh-lens/rt                  # spike 2's oracle (below)
node tools/vangogh-lens/lens.mjs routes --url http://localhost:5173 --project ~/code/app   # route discovery only
```

## In the app vs. the CLI (2026-10-16, S4.10 Slice A)

**In the app** ("Open a codebase", `vangogh-server`'s `/api/lens/*`, docs/api § Lens): a folder, an `.html` file or a URL
opens into a new project in vanGogh's workspace with every screen streamed in as it is captured. The pieces:

- `probe.rs` (L1): the open plan from a file listing, < 10 ms on the spike apps — input kind, built output and its
  freshness, package manager, the app in a monorepo, framework (only for port/out-dir flags and the line), the exact
  commands. Rungs: url → static → fresh built output (runs nothing) → dev → build (out of the codebase) → older build →
  ask. The scan is bounded (20 000 entries, 300 ms, breadth first). The consent covers the commands, what their scripts
  say and the lifecycle scripts they trigger (`alsoRuns`: install hooks, `pre`/`post` of a run script), as one
  `consent_id`. Installs never write a lockfile into the codebase; Yarn 2+ without `yarn.lock` isn't installed at all
  (the plan's `note`), and its scripts aren't run.
- `run.rs` (L2): the project's own commands in their own process groups (`BROWSER=none NO_COLOR=1 FORCE_COLOR=0`, no
  `CI`, `PORT`; the person's environment minus exactly vanGogh's variables, non-UTF-8 ones kept), the URL it prints (else
  its listening socket), readiness (checked on its own thread: Cancel and the timeout hold while a server holds the
  request), one retry on a taken port, the failure classifier (not installed, env, database, Node version, timeout,
  other), `kill_all` when the server stops.
- `convert.rs`: one captured route × width → one screen's layers (verified auto layout), images and fonts; the server
  adds it with the `screen.addCaptured` command (`Actor::System` only: the registry refuses it for anyone else,
  `Lens: <route> · <Device>`).
- `fonts.rs` `admit`: a web font is registered for the text engine only when no installed family has its name, and
  the first codebase (`origin`) to register a family name owns it; the server keeps new files in `~/.vangogh/fonts/lens/`.
- `lens.mjs capture --stream`: one JSON line per captured screen (`/` at the first width is captured while the routes
  are being found), web fonts fetched with the screen that needs them. Capture requires Chrome’s sandbox by default. Operators of isolated capture hosts can enable
  the fallback with `LENS_ALLOW_NO_SANDBOX=1`. The browser event records the actual sandbox status. A page that navigates by itself
  after load (a client redirect) is settled again as the page it lands on.

**CLI only (for now):** `vangogh-lens capture/build` (a whole `.vangogh` file + report), `--diff` fidelity, `reflow`,
`roundtrip`. A `.vangogh` from the CLI imports with `POST /api/projects/:id/files/import?name=…`.

## How it works

- **Routes:** file routes (Astro/Next `pages`/`app`, plain `.html`), router configs (`path:` / `<Route path>`),
  `sitemap(-index).xml`, then a crawl of same-origin links — over HTTP when the server renders the HTML, in the browser
  for SPAs. A path that renders like `/__vangogh_lens_not_found__/` is dropped (nested relative router paths); dynamic
  patterns without a concrete URL are reported as unresolved.
- **Pages:** fixed and sticky boxes found in the snapshot are pinned where they are at the top (a static design can't
  scroll) and the snapshot is taken again; Google Fonts are served to Chrome as the TrueType files vanGogh registers.
- **Text:** an element holding only text and plain inline elements becomes **one rich-text layer** (runs for bold,
  links, code…) when Skia breaks its lines exactly where Chrome did (checked line by line); otherwise one single-line
  layer per line fragment at Chrome's position, so the design always shows the browser's line breaks. The baseline is
  put on Chrome's (rounded ascent, whole-pixel baseline). Fonts: the web font's CSS family when Chrome drew a web font
  (fallback faces per node, e.g. Devanagari), else the system family Chrome picked.
- **Auto layout (verified):** flex, grid and block flow map to vanGogh auto layout from computed styles + authored sizes +
  Chrome's boxes (uneven margins → spacing wrapper frames, `margin: auto` with max-width → a centring wrapper, implicit
  `auto` grid tracks → `1fr`). vanGogh's layout engine then lays the screen out; a container whose children land more than
  0.5 px from Chrome's boxes first gets the children that came out at the wrong size pinned to Chrome's size, and falls
  back to absolute placement if that isn't enough. Kept = reproduced.
- **Fidelity:** each screen drawn by vangogh-render vs Chrome's screenshot, ΔE*ab (CIE76) < 3 per pixel; reported overall
  and outside text boxes (vangogh-render draws with Chrome's text contrast/gamma since s4/render-fix).

## Measured (2026-10-15/16, this machine: 8 cores, shared with other sessions at load average 15–24)

Three reference apps (all kept under `~/.cache/vangogh-lens/`): the user's site (Astro 5 + Tailwind v4 + React islands,
22 routes, read-only copy), a Vite + React Router 7 + Tailwind SPA (12 routes incl. nested + dynamic), a plain
HTML/CSS multi-page site (9 pages + 404). Widths 1440/768/390.

| | user's site (66 screens) | SPA (36) | plain site (30) |
|---|---|---|---|
| Pixels ΔE<3, stock vangogh-render (pooled; screens ≥ 98 %) | 96.0 % (5/66) | 99.3 % (32/36) | 99.0 % (25/30) |
| … outside text boxes | 99.85 % | 99.97 % | 99.69 % |
| … with Chrome's text contrast/gamma | **98.0 % (30/66)** | **99.6 % (36/36)** | **99.4 % (30/30)** |
| Text blocks kept as one rich-text layer | 64.7 % (multi-line 35 %) | 96.5 % | 94.5 % |
| Flex/grid containers kept as verified auto layout | **615/626 (98.2 %)** | **529/537 (98.5 %)** | **240/240** |
| … of those with no child pinned | 316 | 430 | 131 |
| Block-flow containers kept | 2 729/3 113 | 841/860 | 402/427 |
| Routes found vs ground truth | 22/22 | 12/12 | 9/9 (+404) |

- Round trip (random auto-layout trees → `vangogh_layout::css::to_html` → Chrome → import): **9 999/10 000 identical**
  (10 000 cases in 82 s); the one failure is a wrapping row whose item overflows its container.
- Reflow (capture at 1440, resize the screen to 1100 in vanGogh, compare with Chrome's layout at 1100, boxes within 2 px):
  plain site 4/4 screens 100 %; SPA `/` 96 %, `/settings` 94 %, `/pricing` 91 %, `/users` 65 %, `/users/ada` 58 %; user's
  `/projects/` 100 %. Flat import: 0–80 %. The user's `/` and posts change layout below 1200 px (media query), so they
  don't compare.
- Speed: conversion ≈ 45 ms per screen (+ ~3 s once to register 36 web-font files through vangogh-render); auto-layout
  inference + verification 0.1–0.6 s per screen. Capture (no screenshots) 1.9–3.4 s per route per width under load.
  User's site, 22 routes × 3 widths cold, 5 tabs: 38–62 s driver time (first screen captured at 3.4–12 s), 44–92 s
  with build, depending on machine load. Discovery: 0.5–0.8 s (HTTP crawl), 2–5 s (SPA, browser crawl).

After s4/render-fix (Chrome text gamma, exact set line heights in Blink's line model, exact auto widths, native
WebP, one font manager; 2026-10-16): user's site 98.1 % flat / 97.8 % auto layout (33 and 23 of 66 screens ≥ 98 %),
multi-line paragraphs kept as one layer 582/647 (was 225), fragments 1 655 (was 3 742); SPA 99.5 %, plain site 99.3 %.
The text layer's first baseline is placed on Chrome's fractional baseline (the device rounds each line, as Chrome's
raster does). The table above is the spike's.
