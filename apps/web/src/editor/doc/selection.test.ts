import { describe, expect, it } from "vitest";
import { ancestorsOf, childrenSelection, containerAt, diveTarget, hitTest, marqueeHits, parentSelection, pickTarget, siblingSelection, toggleInSelection, toggleMarquee, topLevelIds, layersAt } from "./selection";
import { PAGE, scene, type Spec } from "./test-utils";

// A phone screen with a card (group of bg + label), a button rect and a circle; plus a loose
// rectangle on the page and a screen to the right.
const doc = scene({
  screen: [
    "frame",
    {
      x: 0, y: 0, w: 400, h: 800,
      children: {
        card: ["group", { x: 20, y: 20, w: 200, h: 100, children: { bg: ["rectangle", { w: 200, h: 100 }], label: ["text", { x: 10, y: 10, w: 80, h: 20 }] } }],
        button: ["rectangle", { x: 20, y: 200, w: 100, h: 40 }],
        dot: ["ellipse", { x: 300, y: 300, w: 50, h: 50 }],
        overflow: ["rectangle", { x: 380, y: 10, w: 100, h: 20 }],
      },
    },
  ],
  loose: ["rectangle", { x: 500, y: 0, w: 50, h: 50 }],
  hidden: ["rectangle", { x: 500, y: 0, w: 50, h: 50, visible: false }],
  right: ["frame", { x: 600, y: 0, w: 300, h: 300, children: { locked: ["rectangle", { x: 0, y: 0, w: 300, h: 300, locked: true }] } }],
});

describe("hitTest", () => {
  it("returns the path from the top-level layer to the deepest hit", () => {
    expect(hitTest(doc, PAGE, { x: 35, y: 35 })).toEqual(["screen", "card", "label"]);
    expect(hitTest(doc, PAGE, { x: 150, y: 100 })).toEqual(["screen", "card", "bg"]);
    expect(hitTest(doc, PAGE, { x: 50, y: 220 })).toEqual(["screen", "button"]);
  });

  it("hits the frame itself on its empty background, and nothing outside", () => {
    expect(hitTest(doc, PAGE, { x: 200, y: 600 })).toEqual(["screen"]);
    expect(hitTest(doc, PAGE, { x: -10, y: -10 })).toBeNull();
  });

  it("tests ellipses by their shape, not their box", () => {
    expect(hitTest(doc, PAGE, { x: 325, y: 325 })).toEqual(["screen", "dot"]);
    expect(hitTest(doc, PAGE, { x: 302, y: 302 })).toEqual(["screen"]);
  });

  it("clips children to frames that clip content", () => {
    expect(hitTest(doc, PAGE, { x: 390, y: 15 })).toEqual(["screen", "overflow"]);
    expect(hitTest(doc, PAGE, { x: 450, y: 15 })).toBeNull();
  });

  it("skips hidden layers and locked ones (and what's under a locked layer's area falls through)", () => {
    expect(hitTest(doc, PAGE, { x: 520, y: 20 })).toEqual(["loose"]);
    expect(hitTest(doc, PAGE, { x: 700, y: 100 })).toEqual(["right"]);
  });

  it("respects previews (overrides) when testing", () => {
    expect(hitTest(doc, PAGE, { x: 520, y: 120 }, { loose: { transform: { a: 1, b: 0, c: 0, d: 1, e: 500, f: 100 } } })).toEqual(["loose"]);
  });

  it("handles rotated layers through their inverse transform", () => {
    const r = Math.SQRT1_2;
    const rotated = scene({ diamond: ["rectangle", { transform: { a: r, b: r, c: -r, d: r, e: 100, f: 0 }, w: 100, h: 100 } ] });
    expect(hitTest(rotated, PAGE, { x: 100, y: 70 })).toEqual(["diamond"]);
    expect(hitTest(rotated, PAGE, { x: 110, y: 2 })).toBeNull();
  });
});

describe("pickTarget (Move tool click)", () => {
  const path = ["screen", "card", "label"];

  it("selects the screen's direct child by default (groups as a whole)", () => {
    expect(pickTarget(doc, path, [], false)).toBe("card");
    expect(pickTarget(doc, ["loose"], [], false)).toBe("loose");
    expect(pickTarget(doc, ["screen"], [], false)).toBe("screen");
  });

  it("⌘/Ctrl selects the deepest layer", () => {
    expect(pickTarget(doc, path, [], true)).toBe("label");
  });

  it("keeps a selected layer on the path so it can be dragged", () => {
    expect(pickTarget(doc, path, ["label"], false)).toBe("label");
    expect(pickTarget(doc, path, ["card"], false)).toBe("card");
  });

  it("picks siblings in context after diving into a container", () => {
    expect(pickTarget(doc, ["screen", "card", "bg"], ["label"], false)).toBe("bg");
  });

  it("a selected screen doesn't capture clicks on its children", () => {
    expect(pickTarget(doc, path, ["screen"], false)).toBe("card");
  });
});

describe("diveTarget (double-click / Enter-like)", () => {
  it("goes one level below the selected layer along the path", () => {
    expect(diveTarget(["screen", "card", "label"], ["card"])).toBe("label");
    expect(diveTarget(["screen", "card", "label"], ["screen"])).toBe("card");
    expect(diveTarget(["screen", "card", "label"], ["label"])).toBeNull();
    expect(diveTarget(["screen", "card"], [])).toBeNull();
  });
});

describe("marqueeHits", () => {
  it("selects top-level layers it touches", () => {
    expect(marqueeHits(doc, PAGE, { x: 490, y: -10, w: 40, h: 40 })).toEqual(["loose"]);
  });

  it("reaches into frames it doesn't fully enclose", () => {
    expect(marqueeHits(doc, PAGE, { x: 0, y: 150, w: 200, h: 100 })).toEqual(["button"]);
  });

  it("with Alt, selects only what it fully encloses", () => {
    expect(marqueeHits(doc, PAGE, { x: 490, y: -10, w: 40, h: 40 }, undefined, true)).toEqual([]);
    expect(marqueeHits(doc, PAGE, { x: 10, y: 10, w: 220, h: 120 }, undefined, true)).toEqual(["card"]);
    expect(marqueeHits(doc, PAGE, { x: 10, y: 10, w: 100, h: 120 }, undefined, true)).toEqual([]);
  });

  it("selects a frame it fully encloses, and skips hidden or locked layers", () => {
    expect(marqueeHits(doc, PAGE, { x: -10, y: -10, w: 600, h: 900 }).sort()).toEqual(["loose", "screen"]);
  });
});

describe("siblingSelection (Tab / ⇧Tab)", () => {
  it("walks the layers panel order, wrapping, skipping hidden and locked layers", () => {
    expect(siblingSelection(doc, ["button"], 1)).toEqual(["card"]);
    expect(siblingSelection(doc, ["card"], 1)).toEqual(["overflow"]);
    expect(siblingSelection(doc, ["button"], -1)).toEqual(["dot"]);
    expect(siblingSelection(doc, ["loose"], -1)).toEqual(["right"]);
    expect(siblingSelection(doc, ["screen"], 1)).toEqual(["right"]);
    expect(siblingSelection(doc, ["locked"], 1)).toEqual(["locked"]);
  });
});

describe("selection helpers", () => {
  it("topLevelIds drops layers inside other selected layers", () => {
    expect(topLevelIds(doc, ["label", "card", "button"])).toEqual(["card", "button"]);
  });

  it("childrenSelection (Enter) and parentSelection (⇧Enter)", () => {
    expect(childrenSelection(doc, ["card"])).toEqual(["bg", "label"]);
    expect(childrenSelection(doc, ["button"])).toEqual(["button"]);
    expect(parentSelection(doc, ["label", "bg"])).toEqual(["card"]);
    expect(parentSelection(doc, ["screen"])).toEqual(["screen"]);
  });

  it("toggleInSelection adds and removes", () => {
    expect(toggleInSelection(["a"], "b")).toEqual(["a", "b"]);
    expect(toggleInSelection(["a", "b"], "a")).toEqual(["b"]);
  });

  it("ancestorsOf walks up to the document", () => {
    expect(ancestorsOf(doc, "label")).toEqual(["card", "screen", PAGE, "0:0"]);
  });

  it("containerAt finds the deepest frame for new layers (through groups), else the page", () => {
    expect(containerAt(doc, PAGE, { x: 50, y: 50 })).toBe("screen");
    expect(containerAt(doc, PAGE, { x: 520, y: 20 })).toBe(PAGE);
    expect(containerAt(doc, PAGE, { x: 650, y: 50 })).toBe("right");
    const nested = scene({ f: ["frame", { w: 200, h: 200, children: { g: ["group", { children: { inner: ["frame", { x: 10, y: 10, w: 50, h: 50 }] } }] } }] });
    expect(containerAt(nested, PAGE, { x: 20, y: 20 })).toBe("inner");
    expect(containerAt(nested, PAGE, { x: 100, y: 100 })).toBe("f");
  });

  it("containerAt with a size only offers frames the layers fit in, except their own parent (UF1 G9, Figma)", () => {
    const nested = scene({ f: ["frame", { w: 200, h: 200, children: { inner: ["frame", { x: 10, y: 10, w: 50, h: 50 }] } }] });
    expect(containerAt(nested, PAGE, { x: 20, y: 20 }, undefined, undefined, { w: 40, h: 40 })).toBe("inner");
    expect(containerAt(nested, PAGE, { x: 20, y: 20 }, undefined, undefined, { w: 60, h: 40 })).toBe("f");
    expect(containerAt(nested, PAGE, { x: 20, y: 20 }, undefined, undefined, { w: 300, h: 40 })).toBe(PAGE);
    expect(containerAt(nested, PAGE, { x: 20, y: 20 }, undefined, undefined, { w: 300, h: 40, keep: "f" })).toBe("f");
  });
});

describe("hitTest on vectors (P3.1)", () => {
  const z = { x: 0, y: 0 };
  // An open "V" from (0,0) down to (50,100) and up to (100,0), stroked 2 px.
  const vee = {
    vertices: [{ x: 0, y: 0 }, { x: 50, y: 100 }, { x: 100, y: 0 }],
    segments: [
      { start: 0, end: 1, tangentStart: z, tangentEnd: z },
      { start: 1, end: 2, tangentStart: z, tangentEnd: z },
    ],
    regions: [],
  };
  const stroke = [{ type: "solid" as const, color: { r: 0, g: 0, b: 0, a: 1 }, opacity: 1, visible: true }];

  it("hits the stroke, not the empty inside of an unfilled path", () => {
    const doc = scene({ v: ["vector", { x: 100, y: 100, w: 100, h: 100, vector: vee, strokes: stroke, strokeWeight: 2 }] });
    expect(hitTest(doc, PAGE, { x: 125, y: 151 }, undefined, 3)).toEqual(["v"]);
    expect(hitTest(doc, PAGE, { x: 150, y: 120 }, undefined, 3)).toBeNull();
  });

  it("hits inside a visible fill", () => {
    const doc = scene({ v: ["vector", { x: 100, y: 100, w: 100, h: 100, vector: vee, fills: stroke }] });
    expect(hitTest(doc, PAGE, { x: 150, y: 120 }, undefined, 3)).toEqual(["v"]);
    expect(hitTest(doc, PAGE, { x: 105, y: 190 }, undefined, 3)).toBeNull();
  });

  it("hits a flat (zero-height) path within the tolerance", () => {
    const flat = { vertices: [{ x: 0, y: 0 }, { x: 100, y: 0 }], segments: [{ start: 0, end: 1, tangentStart: z, tangentEnd: z }], regions: [] };
    const doc = scene({ v: ["vector", { x: 0, y: 50, w: 100, h: 0, vector: flat, strokes: stroke, strokeWeight: 1 }] });
    expect(hitTest(doc, PAGE, { x: 40, y: 52 }, undefined, 3)).toEqual(["v"]);
    expect(hitTest(doc, PAGE, { x: 40, y: 56 }, undefined, 3)).toBeNull();
  });
});

describe("boolean groups (P3.2)", () => {
  const red = [{ type: "solid" as const, color: { r: 1, g: 0, b: 0, a: 1 }, opacity: 1, visible: true }];
  const make = (op: "union" | "subtract" | "intersect" | "exclude") =>
    scene({
      b: ["booleanOp", { x: 0, y: 0, w: 150, h: 100, boolean: { op }, fills: red, children: { a: ["rectangle", { x: 0, y: 0, w: 100, h: 100 }], c: ["rectangle", { x: 50, y: 0, w: 100, h: 100 }] } }],
    });
  it("hits the combined area by operation, diving to the shape under the point", () => {
    expect(hitTest(make("subtract"), PAGE, { x: 25, y: 50 })).toEqual(["b", "a"]);
    expect(hitTest(make("subtract"), PAGE, { x: 75, y: 50 })).toBeNull();
    expect(hitTest(make("subtract"), PAGE, { x: 125, y: 50 })).toBeNull();
    expect(hitTest(make("intersect"), PAGE, { x: 75, y: 50 })).toEqual(["b", "c"]);
    expect(hitTest(make("intersect"), PAGE, { x: 25, y: 50 })).toBeNull();
    expect(hitTest(make("exclude"), PAGE, { x: 75, y: 50 })).toBeNull();
    expect(hitTest(make("exclude"), PAGE, { x: 125, y: 50 })).toEqual(["b", "c"]);
    expect(hitTest(make("union"), PAGE, { x: 125, y: 50 })).toEqual(["b", "c"]);
  });

  it("ignores hidden and line children, as the drawing does (H1 W5)", () => {
    const withExtra = (op: "subtract" | "intersect") =>
      scene({
        b: ["booleanOp", { w: 150, h: 100, boolean: { op }, fills: red, children: {
          h: ["rectangle", { w: 150, h: 100, visible: false }],
          l: ["line", { w: 150, h: 0, strokeWeight: 2 }],
          a: ["rectangle", { w: 100, h: 100 }],
          c: ["rectangle", { x: 50, w: 100, h: 100 }],
        } }],
      });
    expect(hitTest(withExtra("subtract"), PAGE, { x: 25, y: 50 })).toEqual(["b", "a"]);
    expect(hitTest(withExtra("subtract"), PAGE, { x: 75, y: 50 })).toBeNull();
    expect(hitTest(withExtra("intersect"), PAGE, { x: 75, y: 50 })).toEqual(["b", "c"]);
  });
});

describe("hitTest at scale (H1 W3)", () => {
  // 10k 10×10 rects on a 12 px grid; (11, 11) is in a gap, so every layer is visited.
  const rects = (n: number) =>
    Object.fromEntries(Array.from({ length: n }, (_, i) => [`r${i}`, ["rectangle", { x: (i % 100) * 12, y: Math.floor(i / 100) * 12, w: 10, h: 10 }] as ["rectangle", Spec]]));
  it("finds layers and gaps on a 10k grid, flat or inside a frame", () => {
    const flat = scene(rects(10_000));
    const framed = scene({ f: ["frame", { w: 1200, h: 1200, children: rects(10_000) }] });
    expect(hitTest(flat, PAGE, { x: 11, y: 11 })).toBeNull();
    expect(hitTest(framed, PAGE, { x: 11, y: 11 })).toEqual(["f"]);
    expect(hitTest(flat, PAGE, { x: 50 * 12 + 5, y: 12 + 5 })).toEqual(["r150"]);
    expect(hitTest(framed, PAGE, { x: 1193, y: 1193 })).toEqual(["f", "r9999"]);
  });

  it("the index follows the document: an edit moves what's hit (H1 W3)", () => {
    const d = scene(rects(100));
    expect(hitTest(d, PAGE, { x: 5, y: 5 })).toEqual(["r0"]);
    d.apply({ id: "t", ops: [{ op: "set", id: "r0", path: "transform", value: { a: 1, b: 0, c: 0, d: 1, e: 500, f: 500 } }], actor: { type: "system" }, label: "", origin: "local", timestamp: 0 } as never);
    expect(hitTest(d, PAGE, { x: 5, y: 5 })).toBeNull();
    expect(hitTest(d, PAGE, { x: 505, y: 505 })).toEqual(["r0"]);
    // Previews (overrides) are honoured too.
    expect(hitTest(d, PAGE, { x: 5, y: 5 }, { r0: { transform: { a: 1, b: 0, c: 0, d: 1, e: 0, f: 0 } } })).toEqual(["r0"]);
  });
});

describe("layersAt (Figma's right-click Select layer ▸, UF2.12)", () => {
  it("lists every visible layer under the point in Layers-panel order, locked ones too", () => {
    const d = scene({
      f: ["frame", { x: 0, y: 0, w: 200, h: 200, clipsContent: true, children: { low: ["rectangle", { x: 10, y: 10, w: 50, h: 50 }], high: ["rectangle", { x: 20, y: 20, w: 50, h: 50, locked: true }], out: ["rectangle", { x: 190, y: 30, w: 50, h: 50 }] } }],
      top: ["ellipse", { x: 30, y: 30, w: 10, h: 10 }],
      hidden: ["rectangle", { x: 0, y: 0, w: 300, h: 300, visible: false }],
    });
    expect(layersAt(d, PAGE, { x: 35, y: 35 })).toEqual(["top", "f", "high", "low"]);
    // A clipping frame hides its children outside it.
    expect(layersAt(d, PAGE, { x: 220, y: 40 })).toEqual([]);
    expect(layersAt(d, PAGE, { x: 195, y: 40 })).toEqual(["f", "out"]);
  });
});

describe("toggleMarquee (⇧-marquee, Figma; UF2.29)", () => {
  it("removes selected layers in the box and adds the others, against the selection at drag start", () => {
    expect(toggleMarquee(["a", "b"], ["b", "c"])).toEqual(["a", "c"]);
    expect(toggleMarquee([], ["b", "c"])).toEqual(["b", "c"]);
    expect(toggleMarquee(["a", "b"], [])).toEqual(["a", "b"]);
    expect(toggleMarquee(["a", "b"], ["a", "b"])).toEqual([]);
  });
});
