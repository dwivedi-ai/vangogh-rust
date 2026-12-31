import type { LayoutGrid, Node } from "@vangogh/engine";
import { afterEach, describe, expect, it } from "vitest";
import { snapMove, snapTargets } from "./snapping";
import { PAGE, scene } from "./test-utils";
import { useView } from "../viewState";
import { guideTargets, ownerOffset, placedGuides, rulerStep } from "./guides";
import { gridSnapTargets } from "./layoutGrids";

const COLUMNS: LayoutGrid = { pattern: "columns", count: 2, align: "stretch", size: 10, gutter: 20, margin: 10, color: { r: 1, g: 0, b: 0, a: 0.1 }, visible: true };

function doc() {
  const d = scene({
    f: ["frame", { x: 100, y: 50, w: 200, h: 100, children: { a: ["rectangle", { x: 0, y: 0, w: 10, h: 10 }] } }],
  });
  const page = d.get(PAGE)!;
  page.page = { ...page.page!, guides: [{ axis: "x", offset: 40 }, { axis: "y", offset: -5 }] };
  (d.get("f") as Node).guides = [{ axis: "y", offset: 30 }];
  return d;
}

afterEach(() => useView.setState({ rulers: false, layoutGrids: true, snapToPixelGrid: true }));

describe("guides (P4.5a)", () => {
  it("places page guides across the canvas and frame guides across their frame", () => {
    const d = doc();
    expect(placedGuides(d, PAGE)).toEqual([
      { owner: PAGE, index: 0, axis: "x", at: 40, span: null },
      { owner: PAGE, index: 1, axis: "y", at: -5, span: null },
      { owner: "f", index: 0, axis: "y", at: 80, span: [100, 300] },
    ]);
    expect(ownerOffset(d, "f", "y", 80)).toBe(30);
    expect(ownerOffset(d, PAGE, "x", 12.5)).toBe(12.5);
    expect(guideTargets(d, PAGE)[2]).toEqual({ x: 100, y: 80, w: 200, h: 0 });
  });

  it("snap targets include guides only while the rulers show, and grid columns while grids show", () => {
    const d = doc();
    (d.get("f") as Node).layoutGrids = [COLUMNS];
    useView.setState({ rulers: false, layoutGrids: false });
    expect(snapTargets(d, ["a"])).toEqual([{ x: 100, y: 50, w: 200, h: 100 }]);
    useView.setState({ rulers: true, layoutGrids: true });
    const t = snapTargets(d, ["a"]);
    expect(t).toContainEqual({ x: 40, y: -1e6, w: 0, h: 2e6 });
    // Two columns of (200 − 20 − 20) / 2 = 80: edges at 10, 90, 110, 190 from the frame.
    expect(gridSnapTargets(d, d.get("f")!).map((r) => r.x)).toEqual([110, 190, 210, 290]);
    expect(t).toContainEqual({ x: 210, y: 50, w: 0, h: 100 });
    // A layer moved near the column edge snaps to it.
    expect(snapMove({ x: 100, y: 50, w: 10, h: 10 }, 108, 0, t, 5).dx).toBe(110);
  });

  it("lands on fractions with Snap to pixel grid off", () => {
    expect(snapMove({ x: 0, y: 0, w: 10, h: 10 }, 3.3, 1.25, [], 5, false)).toMatchObject({ dx: 3.3, dy: 1.25 });
    expect(snapMove({ x: 0, y: 0, w: 10, h: 10 }, 3.3, 1.25, [], 5)).toMatchObject({ dx: 3, dy: 1 });
  });

  it("picks round ruler steps for the zoom", () => {
    expect(rulerStep(1)).toBe(100);
    expect(rulerStep(2)).toBe(50);
    expect(rulerStep(0.1)).toBe(1000);
    expect(rulerStep(16)).toBe(5);
  });
});
