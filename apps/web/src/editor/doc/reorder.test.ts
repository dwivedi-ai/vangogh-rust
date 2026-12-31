import type { AutoLayout, Node } from "@vangogh/engine";
import { afterEach, describe, expect, it } from "vitest";
import { setGridEngine } from "./gridEngine";
import { creationSlot, flowDrag, flowStepCommand, flowOf, flowOrder, insertPosition, insertionIndex, insertionLine, movePosition } from "./reorder";

const node = (id: string, extra: Partial<Node> = {}): Node =>
  ({
    id, kind: "rectangle", name: id, parent: null, index: "a", visible: true, locked: false,
    transform: { a: 1, b: 0, c: 0, d: 1, e: 0, f: 0 }, size: { w: 40, h: 40 }, opacity: 1, fills: [], strokes: [], strokeWeight: 0, cornerRadius: 0, clipsContent: false,
    ...extra,
  }) as Node;
const al = (over: Partial<AutoLayout> = {}): AutoLayout => ({
  mode: "horizontal", wrap: false, gap: 10, crossGap: 10, padding: { top: 0, right: 0, bottom: 0, left: 0 },
  mainAlign: "start", crossAlign: "start", wrapAlign: "start", strokesInLayout: false, reverseZ: false, ...over,
});
const at = (x: number, y: number) => ({ transform: { a: 1, b: 0, c: 0, d: 1, e: x, f: y } });

/** A frame "f" on page "p" holding `kids` (in flow order). */
function scene(layout: AutoLayout | undefined, kids: Node[], extra: Node[] = []) {
  const all = [node("p", { kind: "page" }), node("f", { kind: "frame", parent: "p", size: { w: 300, h: 200 }, autoLayout: layout }), ...kids, ...extra];
  const doc = {
    get: (id: string) => all.find((n) => n.id === id),
    children: (id: string) => all.filter((n) => n.parent === id).map((n) => n.id),
  };
  return doc;
}

// A row a b c d, 40 wide, 10 apart: centers at 20, 70, 120, 170.
const row = () => ["a", "b", "c", "d"].map((id, i) => node(id, { parent: "f", ...at(i * 50, 0) }));

describe("reordering inside auto layout (P4.4)", () => {
  it("applies to in-flow children of one horizontal or vertical auto-layout frame", () => {
    expect(flowDrag(scene(al(), row()), ["b"])).toEqual({ parent: "f", axis: "x", wrap: false });
    expect(flowDrag(scene(al({ mode: "vertical" }), row()), ["b", "c"])?.axis).toBe("y");
    expect(flowDrag(scene(undefined, row()), ["b"])).toBeNull();
    expect(flowDrag(scene(al({ mode: "grid" }), row()), ["b"])).toEqual({ parent: "f", axis: "x", wrap: true, grid: true });
    const abs = node("x", { parent: "f", layout: { sizingH: "fixed", sizingV: "fixed", absolute: true } });
    expect(flowDrag(scene(al(), [...row(), abs]), ["b", "x"])).toBeNull();
    expect(flowDrag(scene(al(), row(), [node("o", { parent: "p" })]), ["b", "o"])).toBeNull();
  });

  it("counts the staying layers before the pointer along the flow", () => {
    const doc = scene(al(), row());
    const flow = flowDrag(doc, ["b"])!;
    // Staying: a(20) c(120) d(170).
    expect(insertionIndex(doc, flow, ["b"], { x: 5, y: 20 })).toBe(0);
    expect(insertionIndex(doc, flow, ["b"], { x: 60, y: 20 })).toBe(1);
    expect(insertionIndex(doc, flow, ["b"], { x: 140, y: 20 })).toBe(2);
    expect(insertionIndex(doc, flow, ["b"], { x: 400, y: 20 })).toBe(3);
  });

  it("in wrapped frames, rows above the pointer come first", () => {
    // Two rows: a b / c d (each 40 tall, 10 apart).
    const kids = [node("a", { parent: "f", ...at(0, 0) }), node("b", { parent: "f", ...at(50, 0) }), node("c", { parent: "f", ...at(0, 50) }), node("d", { parent: "f", ...at(50, 50) })];
    const doc = scene(al({ wrap: true }), kids);
    const flow = flowDrag(doc, ["a"])!;
    expect(insertionIndex(doc, flow, ["a"], { x: 80, y: 20 })).toBe(1); // after b, in row 1
    expect(insertionIndex(doc, flow, ["a"], { x: 10, y: 70 })).toBe(1); // before c, in row 2
    expect(insertionIndex(doc, flow, ["a"], { x: 80, y: 70 })).toBe(3); // after d
  });

  it("places the dragged block before the index-th staying layer; absolute and hidden layers keep their places", () => {
    const abs = node("x", { parent: "f", layout: { sizingH: "fixed", sizingV: "fixed", absolute: true } });
    const hidden = node("h", { parent: "f", visible: false });
    const doc = scene(al(), [...row(), abs, hidden]);
    const flow = flowDrag(doc, ["b"])!;
    expect(flowOrder(doc, flow, ["b"], 0)).toEqual(["b", "a", "c", "d", "x", "h"]);
    expect(flowOrder(doc, flow, ["b"], 2)).toEqual(["a", "c", "b", "d", "x", "h"]);
    expect(flowOrder(doc, flow, ["b"], 3)).toEqual(["a", "c", "d", "b", "x", "h"]); // the end: before the absolute layer
    // Several layers keep their own order, wherever they are dragged from.
    expect(flowOrder(doc, flow, ["d", "a"], 1)).toEqual(["b", "a", "d", "c", "x", "h"]);
  });

  it("gives node.move's position among the layers that stay, or null when nothing changes", () => {
    const doc = scene(al(), row());
    const flow = flowDrag(doc, ["b"])!;
    expect(movePosition(doc, flow, ["b"], flowOrder(doc, flow, ["b"], 1))).toBeNull();
    expect(movePosition(doc, flow, ["b"], flowOrder(doc, flow, ["b"], 3))).toBe(3);
    expect(movePosition(doc, flow, ["b"], flowOrder(doc, flow, ["b"], 0))).toBe(0);
    expect(movePosition(doc, flow, ["d", "a"], flowOrder(doc, flow, ["d", "a"], 1))).toBe(1);
  });

  it("drops layers from outside into the flow at an index, shown by a line midway in the gap", () => {
    const loose = node("o", { parent: "p", ...at(500, 500) });
    const doc = scene(al(), row(), [loose]);
    const flow = flowOf(doc, "f")!;
    expect(insertionIndex(doc, flow, ["o"], { x: 95, y: 20 })).toBe(2); // past a and b
    expect(insertPosition(doc, flow, ["o"], 2)).toBe(2);
    expect(insertPosition(doc, flow, ["o"], 4)).toBe(4);
    // Between b (50–90) and c (100–140): x 95, as tall as c.
    expect(insertionLine(doc, flow, ["o"], 2)).toEqual({ x1: 95, y1: 0, x2: 95, y2: 40 });
    expect(insertionLine(doc, flow, ["o"], 0)).toEqual({ x1: -5, y1: 0, x2: -5, y2: 40 }); // half a gap before a
    expect(insertionLine(doc, flow, ["o"], 4)).toEqual({ x1: 195, y1: 0, x2: 195, y2: 40 }); // half a gap after d
    // Vertical: a horizontal line.
    const col = ["a", "b"].map((id, i) => node(id, { parent: "f", ...at(0, i * 50) }));
    const vdoc = scene(al({ mode: "vertical" }), col, [loose]);
    expect(insertionLine(vdoc, flowOf(vdoc, "f")!, ["o"], 1)).toEqual({ x1: 0, y1: 45, x2: 40, y2: 45 });
    // An empty frame: at the start of its content box, across it.
    const padded = al({ padding: { top: 12, right: 16, bottom: 12, left: 16 } });
    const empty = scene(padded, [], [loose]);
    expect(insertionLine(empty, flowOf(empty, "f")!, ["o"], 0)).toEqual({ x1: 16, y1: 12, x2: 16, y2: 188 });
    expect(flowOf(scene(al({ mode: "grid" }), []), "f")?.grid).toBe(true);
  });
});

describe("reordering inside a grid (P4.4a)", () => {
  afterEach(() => setGridEngine(null));
  // A 3-column grid: a b c in row 1, d in row 2 (cells 40 × 40, 10 apart), from the layout module.
  const cells = [
    { id: "a", column: 0, columnSpan: 1, row: 0, rowSpan: 1 },
    { id: "b", column: 1, columnSpan: 1, row: 0, rowSpan: 1 },
    { id: "c", column: 2, columnSpan: 1, row: 0, rowSpan: 1 },
    { id: "d", column: 0, columnSpan: 1, row: 1, rowSpan: 1 },
  ];
  const geometry = { columns: [[0, 40], [50, 40], [100, 40]], rows: [[0, 40], [50, 40]], columnGap: 10, rowGap: 10, cells };
  const grid = () => {
    const kids = ["a", "b", "c", "d"].map((id, i) => node(id, { parent: "f", ...at((i % 3) * 50, Math.floor(i / 3) * 50) }));
    return scene(al({ mode: "grid", grid: { columns: [], rows: [], columnGap: 10, rowGap: 10 } }), kids, [node("o", { parent: "p", ...at(500, 500) })]);
  };

  it("puts the dragged layers in the cell under the pointer (reading order)", () => {
    setGridEngine(() => JSON.stringify(geometry));
    const doc = grid();
    const flow = flowDrag(doc, ["a"])!;
    // Over the empty cell (row 2, column 2): after b, c and d.
    expect(flowOrder(doc, flow, ["a"], insertionIndex(doc, flow, ["a"], { x: 70, y: 70 }))).toEqual(["b", "c", "d", "a"]);
    // Over d's right half: after it; left half of c: before it.
    expect(insertionIndex(doc, flow, ["a"], { x: 30, y: 70 })).toBe(3);
    expect(insertionIndex(doc, flow, ["a"], { x: 105, y: 20 })).toBe(1);
  });

  it("drops from outside show a line before the cell, as tall as its row", () => {
    setGridEngine(() => JSON.stringify(geometry));
    const doc = grid();
    const flow = flowOf(doc, "f")!;
    expect(insertionLine(doc, flow, ["o"], 1)).toEqual({ x1: 45, y1: 0, x2: 45, y2: 40 });
    expect(insertionLine(doc, flow, ["o"], 4)).toEqual({ x1: 45, y1: 50, x2: 45, y2: 90 });
    expect(creationSlot(doc, "f", { x: 70, y: 70 })?.position).toBe(4);
  });

  it("without the layout module, falls back to rows of layers", () => {
    const doc = grid();
    const flow = flowDrag(doc, ["a"])!;
    expect(insertionIndex(doc, flow, ["a"], { x: 70, y: 70 })).toBe(3);
  });
});

describe("creating inside auto layout (UF1 C6)", () => {
  it("takes the place in the flow under the pointer, shown by the insertion line", () => {
    const doc = scene(al(), row());
    // Between b (center 70) and c (center 120): position 2, the line midway in the gap.
    expect(creationSlot(doc, "f", { x: 95, y: 20 })).toEqual({ position: 2, line: { x1: 95, y1: 0, x2: 95, y2: 40 } });
    expect(creationSlot(doc, "f", { x: 0, y: 20 })?.position).toBe(0);
    expect(creationSlot(doc, "f", { x: 290, y: 20 })?.position).toBe(4);
    // Absolute layers keep their stacking: past the last in-flow layer goes right after it.
    const abs = node("x", { parent: "f", layout: { sizingH: "fixed", sizingV: "fixed", absolute: true } });
    expect(creationSlot(scene(al(), [...row(), abs]), "f", { x: 290, y: 20 })?.position).toBe(4);
  });

  it("is null outside auto layout (new layers go on top there)", () => {
    expect(creationSlot(scene(undefined, row()), "f", { x: 95, y: 20 })).toBeNull();
    expect(creationSlot(scene(al(), row()), "p", { x: 95, y: 20 })).toBeNull();
  });
});

describe("arrow keys inside auto layout (UF1 G8, Figma M12)", () => {
  it("move the selection one place along the flow, and stop at the ends", () => {
    const doc = scene(al(), row());
    const flow = flowDrag(doc, ["b"])!;
    expect(flowStepCommand(doc, flow, ["b"], 1)).toEqual({ command: "node.move", args: { ids: ["b"], parent: "f", position: 2 } });
    expect(flowStepCommand(doc, flow, ["b"], -1)).toEqual({ command: "node.move", args: { ids: ["b"], parent: "f", position: 0 } });
    expect(flowStepCommand(doc, flowDrag(doc, ["a"])!, ["a"], -1)).toBeNull();
    expect(flowStepCommand(doc, flowDrag(doc, ["d"])!, ["d"], 1)).toBeNull();
    // A block of two moves together.
    expect(flowStepCommand(doc, flowDrag(doc, ["b", "c"])!, ["b", "c"], 1)).toEqual({ command: "node.move", args: { ids: ["b", "c"], parent: "f", position: 2 } });
  });
});
