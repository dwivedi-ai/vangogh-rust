import { apply, type NodeId } from "@vangogh/engine";
import { rectToScreen, selectionBounds, worldBounds, worldTransform, type SceneDoc } from "./doc/geometry";
import { usePreview } from "./doc/preview";
import { docSnapshot } from "./doc/useFileSync";
import { engineMemory, readCanvasPixels, textGeometry } from "./canvas/sharedEngine";
import { shownDoc } from "./doc/scene";
import { useEditor } from "./store";
import { canvasSize } from "./canvas/viewport";
import { inlineImages, layersToSvg, paintOrder } from "./export";

/*
 * The canvas as the e2e suites read it (`window.__vangoghTest`): the engine draws pixels, so where a
 * layer is drawn comes from the same geometry the overlays use, what it looks like from the
 * engine's pixels, and where text sits from the engine's text layout.
 */

/** A layer's box in page (client) CSS pixels, like Playwright's `boundingBox()`. */
interface ClientBox {
  x: number;
  y: number;
  width: number;
  height: number;
}

/** The document the canvas draws: a drag's preview, else the scene's. */
function drawnDoc(): SceneDoc | null {
  return usePreview.getState().doc ?? shownDoc();
}

/** True when `id` and its ancestors are visible and it sits on the page being shown. */
function drawn(doc: SceneDoc, id: NodeId, pageId: NodeId | null): boolean {
  for (let n = doc.get(id); n; n = n.parent ? doc.get(n.parent) : undefined) {
    if (n.kind === "page") return n.id === pageId;
    if (!n.visible) return false;
  }
  return false;
}

/** Where layer `id` is drawn (its rotated bounds, previews applied), or null when it isn't drawn. */
export function screenRect(id: NodeId): ClientBox | null {
  const doc = drawnDoc();
  const root = document.querySelector("[data-canvas-root]");
  const { viewport, pageId } = useEditor.getState();
  if (!doc || !root || !drawn(doc, id, pageId)) return null;
  const r = rectToScreen(viewport, worldBounds(doc, id, usePreview.getState().overrides));
  const o = root.getBoundingClientRect();
  return { x: o.left + r.x, y: o.top + r.y, width: r.w, height: r.h };
}

/** Where text layer `id`'s first line sits: the start of its baseline in client px (null when not drawn). */
function textBaseline(id: NodeId): { x: number; y: number } | null {
  const doc = drawnDoc();
  const root = document.querySelector("[data-canvas-root]");
  const g = doc?.get(id) ? textGeometry(id, 0, 0) : null;
  if (!doc || !root || g?.baseline == null) return null;
  const { viewport } = useEditor.getState();
  const p = apply(worldTransform(doc, id, usePreview.getState().overrides), 0, g.baseline);
  const o = root.getBoundingClientRect();
  return { x: o.left + viewport.panX + p.x * viewport.zoom, y: o.top + viewport.panY + p.y * viewport.zoom };
}

/** The view: zoom and pan (client px = page px × zoom + pan, from the canvas's corner). */
function viewport(): { zoom: number; panX: number; panY: number } {
  const { zoom, panX, panY } = useEditor.getState().viewport;
  return { zoom, panX, panY };
}

/** Select `ids` and show them centred at `zoom` (overlay audits at set zooms). */
function show(ids: NodeId[], zoom: number) {
  const { select, setViewport } = useEditor.getState();
  select(ids);
  const doc = shownDoc();
  const b = doc && ids.length ? selectionBounds(doc, ids) : null;
  if (!b) return;
  setViewport({ zoom, panX: canvasSize.width / 2 - (b.x + b.w / 2) * zoom, panY: canvasSize.height / 2 - (b.y + b.h / 2) * zoom });
}

declare global {
  interface Window {
    __vangoghTest?: { screenRect: typeof screenRect; textBaseline: typeof textBaseline; viewport: typeof viewport; pixels: typeof pixels; engineMemory: () => number; svg: typeof svg; show: typeof show };
  }
}

/**
 * The canvas's pixels in a client-pixel rectangle, as plain RGBA numbers (device resolution), or
 * null before the engine draws: what it drew, for colours and for comparing with native renders.
 */
function pixels(x: number, y: number, w: number, h: number): { width: number; height: number; data: number[] } | null {
  const p = readCanvasPixels(x, y, w, h);
  return p && { width: p.width, height: p.height, data: [...p.data] };
}

/** The SVG export of layers (images inlined), as File ▸ Export and Copy as SVG write it (P3.X1 parity). */
async function svg(ids: NodeId[]): Promise<string> {
  const doc = docSnapshot().doc;
  if (!doc) throw new Error("no document");
  return inlineImages(layersToSvg(doc, paintOrder(doc, ids)).svg);
}

window.__vangoghTest = { screenRect, textBaseline, viewport, pixels, svg, show, engineMemory };
