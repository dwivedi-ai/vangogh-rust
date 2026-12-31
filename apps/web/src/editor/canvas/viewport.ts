import type { Rect } from "@vangogh/engine";
import { afterActions } from "../doc/commandSession";
import { selectionBounds, unionRects, type Viewport, worldBounds } from "../doc/geometry";
import { shownDoc } from "../doc/scene";
import { useEditor, ZOOM_MAX, ZOOM_MIN } from "../store";

/** Size of the canvas element, kept up to date by <CanvasViewport>. The floating tool dock covers
 * `dock` px at its bottom (0 while the UI is hidden): fits and reveals place content above it. */
export const canvasSize = { width: 1, height: 1, dock: 0 };

/** The canvas height that nothing floats over. */
export const openHeight = () => Math.max(1, canvasSize.height - canvasSize.dock);

/** A layer to zoom to instead of fitting the page when the canvas first shows it (`?screen=`). */
export const pendingFocus: { id: string | null } = { id: null };

const clampZoom = (z: number) => Math.min(ZOOM_MAX, Math.max(ZOOM_MIN, z));

/** Zoom keeping the given screen point (relative to the canvas) fixed. */
export function zoomAt(nextZoom: number, cx = canvasSize.width / 2, cy = canvasSize.height / 2) {
  const { viewport, setViewport } = useEditor.getState();
  setViewport(zoomAround(viewport, nextZoom, cx, cy));
}

export function zoomAround(viewport: Viewport, nextZoom: number, cx: number, cy: number) {
  const z = clampZoom(nextZoom);
  const wx = (cx - viewport.panX) / viewport.zoom;
  const wy = (cy - viewport.panY) / viewport.zoom;
  return { zoom: z, panX: cx - wx * z, panY: cy - wy * z };
}

const STEPS = [0.01, 0.02, 0.05, 0.1, 0.125, 0.25, 0.333, 0.5, 0.75, 1, 1.5, 2, 3, 4, 6, 8, 12, 16, 32, 64, 128, 256];

/** The next zoom level in or out from `z` (⌘+ / ⌘−, Z-click). */
export function nextZoomStep(z: number, dir: 1 | -1): number {
  return dir > 0 ? (STEPS.find((s) => s > z + 1e-6) ?? ZOOM_MAX) : ([...STEPS].reverse().find((s) => s < z - 1e-6) ?? ZOOM_MIN);
}

/** Step the zoom in or out, around the canvas center or a screen point. */
export function zoomStep(dir: 1 | -1, cx?: number, cy?: number) {
  zoomAt(nextZoomStep(useEditor.getState().viewport.zoom, dir), cx, cy);
}

/** Z-drag: zoom so a page-space area fills the canvas (no padding, up to the max zoom). */
export function zoomToArea(rect: Rect) {
  const { setViewport } = useEditor.getState();
  const z = clampZoom(Math.min(canvasSize.width / Math.max(rect.w, 1e-6), openHeight() / Math.max(rect.h, 1e-6)));
  setViewport({ zoom: z, panX: canvasSize.width / 2 - (rect.x + rect.w / 2) * z, panY: openHeight() / 2 - (rect.y + rect.h / 2) * z });
}

function fitRect(rect: Rect, padding = 72, maxZoom = 1) {
  const { setViewport } = useEditor.getState();
  const availW = Math.max(1, canvasSize.width - padding * 2);
  const availH = Math.max(1, openHeight() - padding * 2);
  const z = clampZoom(Math.min(availW / Math.max(rect.w, 1), availH / Math.max(rect.h, 1), maxZoom));
  setViewport({
    zoom: z,
    panX: (canvasSize.width - rect.w * z) / 2 - rect.x * z,
    panY: (openHeight() - rect.h * z) / 2 - rect.y * z + 12,
  });
}

/**
 * Bring a page-space rect into view with the least change: nothing if it's visible, else pan to
 * center it at the current zoom (or fit it when it's bigger than the canvas).
 */
export function revealRect(rect: Rect, margin = 48) {
  const { viewport, setViewport } = useEditor.getState();
  const z = viewport.zoom;
  const x = rect.x * z + viewport.panX;
  const y = rect.y * z + viewport.panY;
  const w = rect.w * z;
  const h = rect.h * z;
  if (x >= margin && y >= margin && x + w <= canvasSize.width - margin && y + h <= openHeight() - margin) return;
  if (w > canvasSize.width - margin * 2 || h > openHeight() - margin * 2) return fitRect(rect, margin, z);
  setViewport({ zoom: z, panX: canvasSize.width / 2 - (rect.x + rect.w / 2) * z, panY: openHeight() / 2 - (rect.y + rect.h / 2) * z });
}

/** Bounds of every visible layer drawn on the current page (page space). */
function pageBounds(): Rect | null {
  const doc = shownDoc();
  const { pageId } = useEditor.getState();
  if (!doc || !pageId) return null;
  return unionRects(
    doc
      .children(pageId)
      .filter((id) => doc.get(id)?.visible)
      .map((id) => worldBounds(doc, id)),
  );
}

/**
 * Zoom to fit (⇧1): fit everything on the page, as far in as that takes — Figma has no 100% cap
 * (a lone small rectangle goes to ~700%). Takes no arguments: it's used as an event handler.
 * Like ⇧2, it waits for a ⌘Z or paste still in flight, to fit the page as that leaves it.
 */
export function fitAll() {
  afterActions(() => fitPage(ZOOM_MAX));
}

/**
 * Reopen a page where the person left it (`viewMemory`): the saved centre at the saved zoom. Returns
 * false, changing nothing, when that view would show none of the page's layers (they moved or went
 * away), so the caller fits the page instead of opening on empty canvas.
 */
export function restoreView(view: { cx: number; cy: number; zoom: number }): boolean {
  const zoom = clampZoom(view.zoom);
  const halfW = canvasSize.width / 2 / zoom;
  const halfH = canvasSize.height / 2 / zoom;
  const b = pageBounds();
  if (!b) return false;
  const shows = b.x < view.cx + halfW && b.x + b.w > view.cx - halfW && b.y < view.cy + halfH && b.y + b.h > view.cy - halfH;
  if (!shows) return false;
  useEditor.getState().setViewport({ zoom, panX: canvasSize.width / 2 - view.cx * zoom, panY: canvasSize.height / 2 - view.cy * zoom });
  return true;
}

/** The world point at the canvas centre and the zoom: the view as `viewMemory` keeps it. */
export function currentView() {
  const { zoom, panX, panY } = useEditor.getState().viewport;
  return { cx: (canvasSize.width / 2 - panX) / zoom, cy: (canvasSize.height / 2 - panY) / zoom, zoom };
}

/** The canvas's first view of a page: fit it, but never above 100%. */
export function fitPageFirstView() {
  fitPage(1);
}

function fitPage(maxZoom: number) {
  const b = pageBounds();
  if (b) fitRect(b, 72, maxZoom);
  else useEditor.getState().setViewport({ zoom: 1, panX: canvasSize.width / 2, panY: canvasSize.height / 2 });
}

/**
 * Go to the selection from a list (Design check findings): nothing if it's in view, else frame it
 * at 100% — or the current zoom, when that's closer — rather than filling the canvas with a small
 * layer as Zoom to selection does.
 */
export function revealSelection(margin = 48) {
  const doc = shownDoc();
  const { selection, viewport } = useEditor.getState();
  const b = doc ? selectionBounds(doc, selection.filter((id) => doc.get(id))) : null;
  if (!b) return;
  const z = viewport.zoom;
  const [x, y] = [b.x * z + viewport.panX, b.y * z + viewport.panY];
  if (x >= margin && y >= margin && x + b.w * z <= canvasSize.width - margin && y + b.h * z <= canvasSize.height - margin) return;
  fitRect(b, 96, Math.max(1, z));
}

/** Zoom to selection (⇧2): fill the canvas with the selection, up to the max zoom, like Figma. */
export function fitSelection() {
  afterActions(fitSelectionNow);
}

function fitSelectionNow() {
  const doc = shownDoc();
  const { selection } = useEditor.getState();
  const b = doc ? selectionBounds(doc, selection.filter((id) => doc.get(id))) : null;
  if (!b) return fitPage(ZOOM_MAX);
  fitRect(b, 96, ZOOM_MAX);
}
