# 04 — Rendering Engine

Crate: `vangogh-render`. Goal: Figma-grade fidelity at 60 fps on large documents, identical output in
the browser (WASM + WebGL2) and natively (server, CLI, tests).

## Backend strategy

```rust
pub trait Renderer {
    fn begin_frame(&mut self, viewport: &Viewport);
    fn draw_scene(&mut self, scene: &DerivedScene, region: Rect);
    fn draw_overlay(&mut self, overlay: &OverlayList);
    fn end_frame(&mut self);
    fn rasterize(&mut self, node: NodeId, opts: RasterOptions) -> Image;   // export, thumbnails, AI snapshots
}
```

| Backend | Where | Status |
|---------|-------|--------|
| `SkiaGpu` (Ganesh on WebGL2) | Browser | Primary |
| `SkiaGpu` (GL / Metal / Vulkan) | Desktop (Tauri), server with GPU | Later |
| `SkiaRaster` (CPU) | Server, CLI, CI golden tests | Primary for headless |
| `Vello` (wgpu/WebGPU) | Browser/native | Research track; adopt only if it reaches effect and blur parity |

All backends consume the same **display list**, so they are interchangeable and testable.

## Pipeline

```
DerivedScene ──► Display list per node (cached SkPicture / recorded commands)
             ──► Culling against viewport (R-tree query)
             ──► Compositing: layers only where needed (opacity groups, blend modes, masks, effects)
             ──► Scene surface
                 + Overlay pass (selection, handles, guides, snapping lines, cursors, measurement)
             ──► Present
```

### Display lists and caching

- Each node records its drawing into a cached **picture**, invalidated only when its own visual
  properties change.
- Containers cache a **composite picture** of their subtree. Moving a frame re-uses all child
  pictures with a new transform.
- **Raster caches (textures)** for expensive subtrees (heavy blur, many paths) at the current
  zoom bucket, re-rasterized lazily when zoom changes by more than a threshold.

### Pan and zoom strategy

- During continuous pan or zoom, draw from a **cached snapshot texture** of the last full frame,
  transformed. Fill newly exposed areas progressively and re-render at full quality when motion
  stops (about 100 ms). This is what makes giant files feel instant.
- **Level of detail:** below a zoom threshold, render tiny text as gray bars, skip effects under
  1 px, and draw images from downsampled mip levels.
- **Tiling (optional, P1):** split the viewport into 512 px tiles cached per zoom level. Only dirty
  tiles re-render. Turn it on if profiling shows full-frame redraw cost is too high.

### Overlay layer

A separate pass, or a second canvas, so hover and selection changes **never** re-render the
scene. It draws:
- Selection bounds, resize and rotate handles, corner-radius handles, auto layout padding and gap
  handles.
- Hover outlines, snapping guides, distance measurements (Alt), smart-spacing indicators.
- Ruler guides, layout grids (or scene, depending on settings), pixel grid at ≥ 800% zoom.
- Vector edit mode: vertices, handles, segments. Gradient handles. Image crop handles.
- Multiplayer cursors, selections, and names. Comment pins.
- Text caret and selection highlights.

## Feature coverage

| Feature | Implementation notes |
|---------|----------------------|
| Fills: solid, linear/radial/angular/diamond gradients | Skia shaders. Diamond = custom SkSL runtime shader |
| Image fills: fill/fit/crop/tile + filters | Image shader with matrix. Filters as SkSL color filters. Mipmapped, decoded in worker |
| Multiple fills/strokes per node, per-paint blend modes | Draw in order with blend modes |
| Stroke align inside/center/outside | Clip to fill path (inside) or difference (outside), with doubled stroke width |
| Per-side stroke weights (frames/rects) | Generated as filled geometry |
| Dashes, caps, joins, arrowheads | Skia path effects + custom endpoint geometry |
| Corner radius + **corner smoothing** (squircles) | Custom path generator in `vangogh-geometry` |
| Boolean ops | Skia PathOps, cached |
| Layer blend modes (all 16 + pass-through for groups) | SaveLayer with blend only when not pass-through |
| Opacity groups | SaveLayer with alpha only when needed (overlapping children) |
| Masks: alpha, vector (clip), luminance | Alpha/luminance: layer + DstIn with color filter. Vector: clip path |
| Drop shadow (spread, show-behind toggle), inner shadow | Skia image filters / custom blurred shape for speed |
| Layer blur, background blur | Image filters. Background blur reads backdrop (SaveLayer with backdrop filter) |
| Progressive blur, noise, texture, glass (modern effects) | P2: SkSL runtime effects |
| Clip content | Clip rect/rrect (respecting smoothing) |
| Text | SkParagraph output drawn as glyph runs (see [09](09-text-and-typography.md)) |
| Color management | Working space sRGB (default) or Display P3 per document. Skia color spaces end to end |
| Pixel preview / pixel grid | Snap-to-pixel preview mode at high zoom |

## Hit testing (in `vangogh-editor`, uses render geometry)

1. R-tree query for candidates under the pointer (with tolerance scaled by zoom).
2. Walk candidates in **reverse paint order**, respecting visibility, locks, clipping ancestors,
   and masks.
3. Precise test: fill path contains point (per fill rule), stroke-hit with tolerance, text
   bounds, or line distance.
4. Selection-level rules: by default select the top-level child of the current context (group or
   frame). Cmd/Ctrl = deep select. Double-click enters a group or frame. Locked nodes are skipped.

Target: < 1 ms per hit test on 100k-node pages.

## Export rasterization

- PNG/JPG/WebP at 0.5×–4× (or fixed width/height), with optional "contents only" and
  transparent background. PDF via Skia's PDF backend (native) or SVG→PDF. SVG via `vangogh-io`
  writer from the derived scene.
- The same code path renders **thumbnails** and **AI snapshots** (with an optional
  "set-of-marks" overlay of node IDs; see [12](12-ai-native-foundations.md)).

## Performance budgets (renderer-specific)

| Scenario | Budget |
|----------|--------|
| Pan/zoom, 100k nodes, mid-range laptop | ≥ 60 fps (≤ 16 ms frame), never < 30 fps |
| Hover/selection change | Overlay-only redraw ≤ 2 ms |
| Drag one node in a 10k-node frame | ≤ 8 ms per frame incl. layout |
| First paint after file load (cached WASM) | ≤ 1.5 s for 10 MB file |
| GPU memory | Raster caches capped (e.g. 256 MB) with LRU eviction |
