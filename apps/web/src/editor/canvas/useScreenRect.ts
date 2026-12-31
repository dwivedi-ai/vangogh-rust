import type { NodeId } from "@vangogh/engine";
import { rectToScreen, worldBounds } from "../doc/geometry";
import { usePreview } from "../doc/preview";
import { useDoc } from "../doc/useFileSync";
import { useEditor } from "../store";

interface ScreenRect {
  left: number;
  top: number;
  width: number;
  height: number;
}

/** A layer's bounds in canvas (screen) pixels, following pan, zoom, edits and previews. */
export function useScreenRect(id: NodeId | null): ScreenRect | null {
  const viewport = useEditor((s) => s.viewport);
  const doc = useDoc((s) => s.doc);
  useDoc((s) => s.version);
  const overrides = usePreview((s) => s.overrides);
  if (!id || !doc?.get(id)) return null;
  const r = rectToScreen(viewport, worldBounds(doc, id, overrides));
  return { left: r.x, top: r.y, width: r.w, height: r.h };
}
