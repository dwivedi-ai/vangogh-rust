# Camera performance on editable checkout screens

These measurements supplement the [implementation record](2026-12-12-integration-verification.md) and [original thread comparisons](2026-12-12-thread-pairs.csv). All numbers below are observations on one Linux laptop. The separate GPU, native and bundle gates retain their original fixtures and thresholds.

## Workload

The [fixture](../../scripts/measure-thread-fixture.mjs) creates a reusable button component with three nested levels, one instance on each order screen, editable text, dividers and repeated line items. The server is stopped before repetitive rows are expanded in the disposable file. The 10,000-node file has 100 instances and is 4,706,914 bytes. The 100,000-node file has 1,000 instances and is 47,367,460 bytes. Both use local editor commands. The server starts with AI disabled. Its standalone run API stages known edits without sending data to a provider.

Four runs propose alternating changes to scattered dividers and a deeply nested component child. The server restarts with four proposals. Two are accepted, leaving two overlapping alternatives under review. The standard run also measures cold opens with one, ten and one hundred idle conversations. The focused camera comparison uses the same server and synthetic project for each web bundle, skips idle conversations, and launches a fresh browser for each observation.

The browser is Chrome 158 on Intel Iris Xe through ANGLE/Mesa, with a 1,600 × 900 CSS-pixel viewport and device scale factor 1. The [shared probes](../../apps/web/e2e/perf-probes.mjs) wait for the canvas and a drawn layer, switch to 100% zoom and measure time between animation frames while applying 120 wheel pans and 120 zooms. Motion reverses every 30 frames. Times include browser scheduling. Heap samples follow forced JavaScript garbage collection. The engine figure is allocated WebAssembly memory. Both exclude memory owned by the graphics driver.

## Original comparison

The starting tree included the work already present when this investigation began. The second build used the server from the 18:36 UTC profiling run, SHA-256 `0135655e62f2798ec7f99e60640bc1a95bdbe64421a6754e8998e5f8211f6ee0`. The 100,000-node workload exposed large frame times despite the 100,000-rectangle GPU gate passing. Each motion cell gives median / p99 in milliseconds.

| Nodes | Build | Interactive ms | Pan ms | Zoom ms | Open review ms |
|---:|---|---:|---:|---:|---:|
| 10,000 | Starting tree | 2,096.1 | 16.7 / 19.2 | 16.7 / 20.7 | 229.53 |
| 10,000 | 18:36 build | 2,887.9 | 16.7 / 19.5 | 16.7 / 32.3 | 106.60 |
| 100,000 | Starting tree | 13,812.8 | 48.1 / 82.7 | 52.6 / 73.4 | 369.40 |
| 100,000 | 18:36 build | 10,287.4 | 60.7 / 128.5 | 81.4 / 300.9 | 273.97 |

For the 10,000-node navigation regression, four more browser processes each loaded the file twice. Cold and warm refer to the first and second navigation within each browser. The server and operating system file cache persist.

| Build | First navigation ms | Median ms | Second navigation ms | Median ms |
|---|---|---:|---|---:|
| Starting tree | 1,748.7, 2,207.1, 2,084.9, 2,136.8 | 2,110.85 | 1,298.8, 1,291.5, 1,606.6, 1,290.8 | 1,295.15 |
| 18:36 build | 1,844.3, 1,830.9, 1,676.5, 1,778.7 | 1,804.80 | 1,275.2, 1,146.3, 1,233.3, 1,231.9 | 1,232.60 |

Independent 60-frame diagnostic passes at 100,000 nodes measured pan / zoom medians of 32.0 / 50.8 ms on the starting tree and 25.1 / 32.2 ms on the 18:36 build without proposals. With two pending proposals, the corresponding medians were 54.5 / 79.1 and 41.3 / 45.7 ms. Swap pressure and CPU contention varied between runs, so these samples leave the magnitude and direction of the cross-build difference uncertain.

## Cause and focused correction

DevTools sampling showed repeated React updates to all top-level labels and repeated coordinate calculations for every outline in a suggestion. In the 100,000-node fresh document alone, 60 zoom frames took 710 ms of style recalculation and layout. React rendering and commits accounted for about 879 ms. The sampled WebAssembly draw stack accounted for about 320 ms.

[ScreenHeader](../../apps/web/src/editor/canvas/ScreenHeader.tsx) now selects a camera value only when its bounds could show a label. A held pointer, an open device menu, a rename field and a selected frame's add control keep their owning label. [Resize handling](../../apps/web/src/editor/canvas/useCanvasNavigation.ts) refreshes visibility when the canvas grows without changing zoom or pan. [SuggestionOverlay](../../apps/web/src/editor/canvas/SuggestionOverlay.tsx) keeps all outlines in page space and updates one SVG transform. Existing non-scaling strokes preserve their CSS-pixel weights.

The following run used the same release server for both bundles. The first web bundle predates these camera changes. The second was built at 19:01 UTC. The machine's one-minute load average was about 16 with unrelated activity. The absolute times measure a contended system. The second browser observed a warm server and file cache. The two bundles also include intervening application edits. The DOM counts and profiling results directly measure the affected work.

| Metric | Before | After |
|---|---:|---:|
| Interactive ms | 20,193.7 | 20,200.5 |
| Pan median / p99 ms | 108.9 / 251.8 | 19.3 / 50.5 |
| Zoom median / p99 ms | 135.4 / 428.8 | 24.9 / 67.9 |
| Mounted frame headers | 1,002 | 3 |
| Visible or clipped changed-layer outlines | 1,001 | 1,001 |
| DOM elements | 3,396 | 1,388 |
| JS heap bytes | 74,919,764 | 69,615,716 |
| WebAssembly bytes | 277,151,744 | 277,151,744 |
| Script time for 60 extra zooms, ms | 6,440 | 570 |
| Style recalculation for 60 extra zooms, ms | 1,840 | 60 |
| Layout for 60 extra zooms, ms | 840 | 310 |

The extra 60 zoom frames were profiled separately using Chrome's Performance and Profiler domains. The reusable script collects Performance counters without retaining a CPU trace. The 120-frame motion samples omit the additional profiler instrumentation. Interactive time remained about 20 seconds on this run and the observed long frames warrant further monitoring.

## Regression checks

- The viewport and header tests passed all seven cases. The [overlay browser suite](../../apps/web/e2e/editor-overlays.mjs) exercises nine selection patterns at six zooms and checks a static resize, a rename through panning and a menu through zooming. The menu check initially failed when the trigger vanished below 120 screen pixels. Retaining the open menu until dismissal corrected it.
- The [offline AI suite](../../apps/web/e2e/editor-ai.mjs) compares the SVG outline with the layer drawn on the canvas. The first check used Playwright's outer box, which added 3 px on every side. The SVG path's bounding rectangle differed from the canvas geometry by at most 0.000065 px in a diagnostic run. The test requires less than one pixel of drift on zoom and return.
- A subsequent high-load browser run stopped after 49 assertions when a session fixture tried to fulfill a request during reload. The fixture now intercepts only reads and waits for its in-flight handlers before reloading. All 72 checks passed on each of the next two runs. These tests use the offline demo runtime.

## Reproduction

Run from the repository root on Linux with Node 22, the web dependencies and both WebAssembly packages built. Use a private temporary directory with room for the release browser assets. Set `CHROMIUM_PATH` to a hardware-accelerated local Chrome executable when Playwright's browser is unavailable. The script checks the workspace identity before creating a synthetic project, uses loopback ports and removes its own workspace on exit.

```sh
scratch="$(mktemp -d)"
export TMPDIR="$scratch"
cargo build --locked --release -p vangogh-server
pnpm --dir apps/web exec vite build --outDir "$scratch/web"
server=target/release/vangogh-server
node scripts/measure-design-threads.mjs "$server" --nodes 10000 --web-dist "$scratch/web" --camera cold
node scripts/measure-design-threads.mjs "$server" --nodes 100000 --web-dist "$scratch/web" --camera both
```

To compare two existing builds against one document and server, pass each directory once. Repeat with the order reversed to check for cache bias. Run without `--camera` for the original idle-session, storage, interactive and review measurements. The [measurement script](../../scripts/measure-design-threads.mjs) and [browser probe](../../apps/web/e2e/thread-profile.mjs) report JSON lines to standard output.

```sh
node scripts/measure-design-threads.mjs "$server" --nodes 100000 \
  --web-dist "$before" --web-dist "$after" --camera pending
```
