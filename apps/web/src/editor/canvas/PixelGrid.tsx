import { useEditor } from "../store";
import { PIXEL_GRID_ZOOM, useRenderSettings } from "./renderSettings";

/**
 * The pixel grid (Figma, View ▸ Pixel grid, ⌘'): a hairline at every page pixel from 800 % zoom,
 * over the drawing and under the overlays. A repeating CSS background, so it costs nothing to pan
 * and works the same over either renderer.
 */
export function PixelGrid() {
  const on = useRenderSettings((s) => s.pixelGrid);
  const { zoom, panX, panY } = useEditor((s) => s.viewport);
  if (!on || zoom < PIXEL_GRID_ZOOM) return null;
  return <div className="canvas__pixel-grid" aria-hidden="true" style={{ backgroundSize: `${zoom}px ${zoom}px`, backgroundPosition: `${panX}px ${panY}px` }} />;
}
