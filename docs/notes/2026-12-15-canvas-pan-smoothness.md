# Canvas flickers and lags while moving it

Status: root cause found and measured 2026-12-15; fix planned (below), not started.
Reported by the creator on 2026-12-15 during the frontend redesign.

## What the creator sees
- Moving the canvas around (panning) sometimes **flickers**.
- The movement is **not smooth**; there is noticeable lag between the input and the view.

## Measurement (2026-12-15)
Copy of the Atelier file on a scratch server, page "App shell · S-00 to S-14" (13,339 layers: 5,628 frames,
3,130 texts, 2,949 rectangles, 1,236 vectors), Chrome on the real GPU (Intel Iris Xe, ANGLE GL), 1440×900,
dpr 1. Trackpad-like wheel stream, one event per animation frame, ~1,400 px/s; every composited frame recorded
(CDP screencast) and the main thread traced.

| | 9 % | 25 % | 50 % | 100 % |
|---|---|---|---|---|
| Frame interval while moving (median) | 16.7 ms | 16.6 ms | 16.8 ms | — |
| Main-thread work per moving frame (median) | 0.3 ms | 0.3 ms | 0.4 ms | 0.3 ms |
| Full redraw when the motion pauses (main thread, before GPU) | 54–65 ms | 80 ms | 39 ms | 89 ms |

- Recorded frames show screens **missing while moving**: their DOM labels pass over empty canvas, and on the
  way back a screen comes back drawn only up to the old snapshot's edge (S-03 Home: bottom third only).
- DOM overlays are not the cause (0.3 ms a frame); frame pacing is not the cause (vsync-steady).
- One 797 ms stall was seen once with the screen recorder on; not reproduced in traced runs. Unexplained.

## Root cause
The engine draws immediate-mode: every full frame walks the whole visible page from the document and issues
every draw again. On a real page that is 40–90 ms, 3–5× a 60 fps frame. To hide that, a page whose last full
frame took over 8 ms is marked "heavy" (`crates/vangogh-wasm/src/main.rs`, `HEAVY_MS`, `MARGIN`, `motion`), and
while the view moves the engine draws nothing new: it slides and scales **one** snapshot of the view plus a 25 %
margin, until the view has been still for 150 ms (`apps/web/src/editor/canvas/SkiaCanvas.tsx`, `SETTLE_MS`).
Every symptom follows from that:
- **Flicker / empty canvas**: past the 25 % margin (≈200 px, gone in ~0.15 s of panning) there is nothing to
  show, so content vanishes, then pops in when movement stops.
- **Blur / shrink while zooming**: the snapshot is stretched or shrunk inside an empty border, then snaps sharp.
- **Lag / hitches**: each pause > 150 ms in a gesture runs the 40–90 ms full redraw on the main thread, which
  blocks input; then snapshot mode resumes. Motion alternates between "smooth but stale" and "a hitch".

## Plan: retained, tiled rendering (how Figma's canvas works)
Replace "one snapshot, redraw when still" with a cache of rendered tiles that is always correct, filled a
little every frame. One path for every page: no "heavy" mode, no motion flag, no settle timer.

1. **Rig first.** A synthetic App-shell-sized page (no user files) in `apps/web/e2e/perf.mjs` with three new
   budgets: blank share of the canvas while panning at 1,500 px/s ≤ 1 % of frames; no main-thread task over
   12 ms during a pan or pinch; zoom shows the right detail within 250 ms of stopping. Record today's numbers.
2. **Record each screen once.** Each top-level layer is recorded into an `SkPicture` with an R-tree
   (bounding-box hierarchy), kept until that layer changes. Drawing any area replays the pictures, and Skia
   skips operations outside it. The document walk, text paint and path building happen once per change, not
   once per frame.
3. **Tiles.** The page is cut into fixed device-pixel tiles (e.g. 512 px) at zoom levels a factor of 2 apart.
   Rendered tiles live in a GPU texture cache with a memory budget (LRU). A frame composites the visible tiles,
   then renders missing ones within a time budget (≈6 ms), nearest to the centre and in the direction of motion
   first, plus a ring ahead of the motion. Until a tile is ready, the nearest level's tile stands in (scaled),
   so nothing is ever blank; a zoom shows the coarser level, then sharpens tile by tile.
4. **Exact invalidation.** An applied op dirties only tiles under the changed layer's old and new bounds (and
   its screen's picture). Drags and AI previews draw the moving layers live over the tiles, with their area
   dirtied. An arriving image or font dirties only tiles that use it. Today any change discards everything
   (`changed()`).
5. **Remove the old path.** Delete the snapshot, `HEAVY_MS`, `MARGIN`, `set_motion`, `SETTLE_MS` and the
   motion plumbing in `SkiaCanvas.tsx`. Pixel preview and outline mode render through the same tiles (their own
   cache key).
6. **Verify.** Unit tests in `crates/vangogh-wasm/src/tests.rs`: a tile under an edit is redrawn and others
   kept; stand-ins cover missing tiles; the budget is honoured; seams match a full render pixel for pixel. The
   rig's before/after numbers go in this note; then the creator checks it on :7410.

Risks to watch: tile seams with antialiasing (render tiles on integer device-pixel grids, with overlap where
effects spill); texture memory on integrated GPUs (budget by `engineMemory`); dpr changes (drop the cache).
If the main thread still hitches after step 3, move the engine to a worker with `OffscreenCanvas` (later).
