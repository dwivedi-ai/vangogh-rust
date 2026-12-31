import { afterEach, describe, expect, it } from "vitest";
import { usePreview } from "./doc/preview";
import { PAGE, scene } from "./doc/test-utils";
import { useScene } from "./doc/scene";
import { useEditor } from "./store";
import { screenRect } from "./testHooks";

const doc = scene({
  "1:1": ["frame", { x: 100, y: 50, w: 200, h: 100, children: { "1:2": ["rectangle", { x: 10, y: 20, w: 30, h: 40 }] } }],
  "1:3": ["rectangle", { x: 0, y: 0, w: 10, h: 10, visible: false }],
  // Turned 90°: its 20×10 box covers 10×20 on screen.
  "1:4": ["rectangle", { w: 20, h: 10, transform: { a: 0, b: 1, c: -1, d: 0, e: 500, f: 0 } }],
});

function mountCanvas(left: number, top: number): HTMLElement {
  const root = document.createElement("div");
  root.setAttribute("data-canvas-root", "");
  root.getBoundingClientRect = () => ({ left, top, x: left, y: top, width: 800, height: 600, right: left + 800, bottom: top + 600, toJSON: () => ({}) });
  document.body.append(root);
  return root;
}

afterEach(() => {
  document.body.innerHTML = "";
  useScene.setState({ doc: null, suggestion: null });
  usePreview.getState().clear();
});

describe("__vangoghTest.screenRect", () => {
  it("maps a layer's page bounds through the viewport into client pixels", () => {
    mountCanvas(40, 60);
    useScene.setState({ doc });
    useEditor.setState({ pageId: PAGE, viewport: { zoom: 2, panX: 5, panY: 7 } });
    // Child at page (110, 70) size 30×40 → canvas (225, 147) 60×80 → client (+40, +60).
    expect(screenRect("1:2")).toEqual({ x: 265, y: 207, width: 60, height: 80 });
    expect(screenRect("1:4")).toEqual({ x: 40 + 5 + 490 * 2, y: 60 + 7, width: 20, height: 40 });
    expect(window.__vangoghTest?.screenRect("1:2")).toEqual(screenRect("1:2"));
  });

  it("follows drag previews", () => {
    mountCanvas(0, 0);
    useScene.setState({ doc });
    useEditor.setState({ pageId: PAGE, viewport: { zoom: 1, panX: 0, panY: 0 } });
    usePreview.getState().set({ "1:1": { transform: { a: 1, b: 0, c: 0, d: 1, e: 0, f: 0 } } });
    expect(screenRect("1:2")).toEqual({ x: 10, y: 20, width: 30, height: 40 });
  });

  it("is null for layers that aren't drawn: hidden, on another page, missing, or no canvas", () => {
    mountCanvas(0, 0);
    useScene.setState({ doc });
    useEditor.setState({ pageId: PAGE, viewport: { zoom: 1, panX: 0, panY: 0 } });
    expect(screenRect("1:3")).toBeNull();
    expect(screenRect("9:9")).toBeNull();
    useEditor.setState({ pageId: "0:2" });
    expect(screenRect("1:2")).toBeNull();
    document.body.innerHTML = "";
    useEditor.setState({ pageId: PAGE });
    expect(screenRect("1:2")).toBeNull();
  });
});
