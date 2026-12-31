import { beforeEach, describe, expect, it, vi } from "vitest";
import type { Rect } from "@vangogh/engine";

// One layer on the page; its bounds are what the fits read.
const layer: { bounds: Rect } = { bounds: { x: 0, y: 0, w: 100, h: 100 } };
vi.mock("../doc/useFileSync", async (orig) => ({
  ...(await orig<typeof import("../doc/useFileSync")>()),
  docSnapshot: () => ({ doc: { children: () => ["1:1"], get: () => ({ visible: true }) } }),
}));
vi.mock("../doc/geometry", async (orig) => ({
  ...(await orig<typeof import("../doc/geometry")>()),
  worldBounds: () => layer.bounds,
  selectionBounds: () => layer.bounds,
}));

const { useEditor, ZOOM_MAX, ZOOM_MIN } = await import("../store");
const { canvasSize, fitAll, fitPageFirstView, fitSelection, nextZoomStep, zoomAt, zoomToArea } = await import("./viewport");

describe("zoom", () => {
  beforeEach(() => {
    canvasSize.width = 1000;
    canvasSize.height = 500;
    useEditor.getState().setViewport({ zoom: 1, panX: 0, panY: 0 });
  });

  it("covers Figma's range, 1% to 25600%", () => {
    expect(ZOOM_MIN).toBe(0.01);
    expect(ZOOM_MAX).toBe(256);
    zoomAt(1000);
    expect(useEditor.getState().viewport.zoom).toBe(256);
    zoomAt(0.0001);
    expect(useEditor.getState().viewport.zoom).toBe(0.01);
  });

  it("steps through fixed levels and stops at the limits", () => {
    expect(nextZoomStep(1, 1)).toBe(1.5);
    expect(nextZoomStep(1, -1)).toBe(0.75);
    expect(nextZoomStep(1.2, -1)).toBe(1);
    expect(nextZoomStep(256, 1)).toBe(256);
    expect(nextZoomStep(0.01, -1)).toBe(0.01);
  });

  it("zooms a dragged area to fill the canvas, centered", () => {
    // 200×50 area at (100, 100) in a 1000×500 canvas → limited by width and height equally: 5x.
    zoomToArea({ x: 100, y: 100, w: 200, h: 50 });
    const v = useEditor.getState().viewport;
    expect(v.zoom).toBe(5);
    // The area's center (200, 125) lands at the canvas center (500, 250).
    expect(200 * v.zoom + v.panX).toBeCloseTo(500);
    expect(125 * v.zoom + v.panY).toBeCloseTo(250);
    // A tiny area is capped at the max zoom.
    zoomToArea({ x: 0, y: 0, w: 0.5, h: 0.5 });
    expect(useEditor.getState().viewport.zoom).toBe(256);
  });

  it("⇧1 fits the page with no 100% cap, like Figma (UF2.30); the first view of a page stops at 100%", () => {
    useEditor.setState({ pageId: "0:1" });
    // A 50×20 rectangle in a 1000×500 canvas with 72 px padding: min(856 / 50, 356 / 20) = 17.12×.
    layer.bounds = { x: 10, y: 10, w: 50, h: 20 };
    fitAll();
    let v = useEditor.getState().viewport;
    expect(v.zoom).toBeCloseTo(17.12);
    expect(35 * v.zoom + v.panX).toBeCloseTo(500); // centered horizontally
    fitPageFirstView();
    expect(useEditor.getState().viewport.zoom).toBe(1);
    // Large content still fits below 100% either way.
    layer.bounds = { x: 0, y: 0, w: 4000, h: 1000 };
    fitAll();
    v = useEditor.getState().viewport;
    expect(v.zoom).toBeCloseTo((1000 - 144) / 4000);
    // A tiny layer stops at the max zoom.
    layer.bounds = { x: 0, y: 0, w: 0.5, h: 0.5 };
    fitAll();
    expect(useEditor.getState().viewport.zoom).toBe(ZOOM_MAX);
  });

  it("⇧2 fills the canvas with the selection, up to the max zoom (no 400% cap)", () => {
    useEditor.setState({ pageId: "0:1", selection: ["1:1"] });
    // 24×24 icon, 96 px padding: (500 − 192) / 24 ≈ 12.8×.
    layer.bounds = { x: 0, y: 0, w: 24, h: 24 };
    fitSelection();
    expect(useEditor.getState().viewport.zoom).toBeCloseTo((500 - 192) / 24);
    useEditor.setState({ selection: [] });
  });
});
