# Bundle size and startup performance

**Open release blocker · 16 December 2026 · measured at `13ebd62`**

Reduce total JavaScript first. Then defer work that Home and the editor can skip. The isolated prototype
cut the initial uncompressed JS and CSS by 28% but increased total compressed JS. It remains experimental.
The application and release limits are unchanged.

## Release check

[`bundle-size.sh`](../../scripts/bundle-size.sh) follows static imports from the Vite entry. It counts
every other JS file, including workers, in one lazy group. Each group must stay within 2% of its
[baseline](../../scripts/bundle-sizes.json) under both compression formats. The rendering engine,
its JS loader and layout WASM passed.

| JS group | Gzip KiB | Gzip limit | Brotli KiB | Brotli limit |
| --- | ---: | ---: | ---: | ---: |
| Initial | 208.3 | 185.1 | 177.4 | 161.3 |
| Lazy | 285.9 | 275.1 | 236.1 | 227.4 |

The current build needs to shed at least **34.0 KiB gzip** across both groups. Each group still has to
pass independently. Moving an import from one group to the other cannot close that gap.

## What the experiment showed

The prototype grouped secondary workspace routes and file-opening dialogs behind one import, loaded
Variables and Libraries on demand, and moved `editor.css` and `design-system.css` to the editor entry.
Shared shell styles stayed available on Home.

| Production build measurement | Current KiB | Prototype KiB |
| --- | ---: | ---: |
| Home JS, gzip | 208.3 | 180.3 |
| Home CSS, gzip | 60.9 | 31.9 |
| Home JS and CSS, uncompressed | 1,070.9 | 772.2 |
| Direct editor JS, gzip | 482.8 | 451.4 |
| Direct project JS, gzip | 208.3 | 216.2 |
| All lazy JS, gzip | 285.9 | 324.2 |
| All JS, gzip | 494.2 | 504.5 |

Route rows include the entry and route's static dependencies, counting shared files once. These are
build sizes. Startup time and interaction latency still need measurement. The prototype passed the
initial JS limits but widened the lazy gzip gap to **49.1 KiB**. Splitting every secondary page separately
also increased the number of JS files. Keep the existing minifier. In a separate comparison, Terser
increased total gzip JS from 494.2 to 497.5 KiB and build time from about 1 to 10 seconds.

Chrome passed workspace sessions, navigation, editor smoke and Libraries on the combined prototype.
Variables timed out once when a tooltip intercepted the Corner radius click, then passed on rerun.
The original build and JS-only split also passed Variables. The cause remains unconfirmed.

## Recommended order of work

1. **Identify removable bytes.** Use production source maps to locate duplicate dependencies, unused
   glyphs and shared imports that pull in whole panels. Start with `CanvasViewport.tsx` importing drag
   state from `AssetsSection.tsx`. Isolate the drag contract and measure whether the panel can then
   load on demand. Record the compressed delta for each change.
2. **Split by workflow.** Keep canvas input, selection, history and the active inspector ready on file
   open. Separate route metadata from page imports in `apps/web/src/router.tsx`. Test secondary pages,
   dialogs and panels independently. Reuse the hover and focus preloading in `navigation.tsx`.
   Check direct project links and first use of each deferred feature.
3. **Separate styles safely.** Preserve the shell geometry and cascade order from `apps/web/src/main.tsx`.
   Compare direct entry, Home → editor → Home, both themes and narrow layouts. Recheck the tooltip
   failure and keyboard focus before adopting the CSS split.
4. **Measure caching on desktop.** The [local server](../../crates/vangogh-server/src/bundled.rs) serves
   embedded bytes uncompressed. Hashed assets are immutable, while the fixed engine and layout URLs use
   `no-cache`. Measure repeat loads before trying content-hashed URLs for each loader and WASM pair.
   Verify that upgrades always select a matching pair.
5. **Verify the release.** Run `pnpm build:wasm`, `pnpm build:layout`, `pnpm build:web`
   and `bash scripts/bundle-size.sh --check` from the repository root. Keep both existing size checks.
   Add cold and warm Home, direct project, editor and first-interaction measurements alongside the
   [10 MB document benchmark](../../apps/web/e2e/perf.mjs). Check visual parity, accessibility,
   memory and desktop behavior before shipping.
