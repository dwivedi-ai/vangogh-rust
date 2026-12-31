import type { Node } from "@vangogh/engine";
import { describe, expect, it } from "vitest";
import {
  ALIGN_KEYS, alignCommand, createFrameCommand, createShapeCommand, dragRect, newTextCommand, duplicateCommand, nudgeDelta, positionCommand,
  boxTransform, reorderCommand, resizeCommand, resizeRect, shiftOrigin, sizeCommand, translateCommand,
} from "./commands";
import { scene } from "./test-utils";

const doc = scene({
  screen: ["frame", { x: 0, y: 0, w: 393, h: 852, children: { r: ["rectangle", { x: 10, y: 20, w: 100, h: 50 }] } }],
  t: ["text", { x: 5, y: 5, w: 80.4, h: 19.2, text: { characters: "Hi", fontFamily: "Geist", fontWeight: 400, fontSize: 16, letterSpacing: 0, align: "left", resize: "autoWidth" } }],
});
const rect = doc.get("r")!;
const text = doc.get("t")!;

describe("drag to move", () => {
  it("is one node.translate in page space", () => {
    expect(translateCommand(["a", "b"], 12, -3)).toEqual({ command: "node.translate", args: { ids: ["a", "b"], dx: 12, dy: -3 } });
  });

  it("skips zero moves and empty selections", () => {
    expect(translateCommand(["a"], 0, 0)).toBeNull();
    expect(translateCommand([], 5, 5)).toBeNull();
  });

});

describe("nudge", () => {
  it("moves 1px, or 10px with Shift", () => {
    expect(nudgeDelta("ArrowLeft", false)).toEqual({ dx: -1, dy: 0 });
    expect(nudgeDelta("ArrowDown", true)).toEqual({ dx: 0, dy: 10 });
    // Settings → Keyboard nudge amounts (UF1.15).
    expect(nudgeDelta("ArrowRight", false, { small: 0.5, big: 8 })).toEqual({ dx: 0.5, dy: 0 });
    expect(nudgeDelta("ArrowUp", true, { small: 0.5, big: 8 })).toEqual({ dx: 0, dy: -8 });
    expect(nudgeDelta("Enter", false)).toBeNull();
  });
});

describe("resizeRect", () => {
  const size = { w: 100, h: 50 };

  it("east/south handles grow from the top-left", () => {
    expect(resizeRect("se", size, { x: 20, y: 10 })).toEqual({ x: 0, y: 0, w: 120, h: 60 });
    expect(resizeRect("e", size, { x: 20, y: 999 })).toEqual({ x: 0, y: 0, w: 120, h: 50 });
  });

  it("west/north handles move the origin", () => {
    expect(resizeRect("nw", size, { x: -10, y: -5 })).toEqual({ x: -10, y: -5, w: 110, h: 55 });
    expect(resizeRect("w", size, { x: 30, y: 0 })).toEqual({ x: 30, y: 0, w: 70, h: 50 });
  });

  it("Shift keeps the aspect ratio", () => {
    expect(resizeRect("se", size, { x: 100, y: 0 }, { shift: true })).toEqual({ x: 0, y: 0, w: 200, h: 100 });
    // Edge handle + Shift scales the other axis around the center.
    expect(resizeRect("e", size, { x: 100, y: 0 }, { shift: true })).toEqual({ x: 0, y: -25, w: 200, h: 100 });
  });

  it("Alt resizes around the center", () => {
    expect(resizeRect("e", size, { x: 10, y: 0 }, { alt: true })).toEqual({ x: -10, y: 0, w: 120, h: 50 });
  });

  it("never goes below 1×1 with noFlip (multi-selection)", () => {
    expect(resizeRect("se", size, { x: -500, y: -500 }, { noFlip: true })).toEqual({ x: 0, y: 0, w: 1, h: 1 });
    expect(resizeRect("nw", size, { x: 500, y: 500 }, { noFlip: true })).toEqual({ x: 99, y: 49, w: 1, h: 1 });
  });

  it("flips when a handle crosses the opposite edge", () => {
    // East handle dragged 150 px left: the box now spans x ∈ [-50, 0], mirrored.
    expect(resizeRect("e", size, { x: -150, y: 0 })).toEqual({ x: -50, y: 0, w: 50, h: 50, flipX: true });
    // West handle dragged past the right edge: spans [100, 130].
    expect(resizeRect("w", size, { x: 130, y: 0 })).toEqual({ x: 100, y: 0, w: 30, h: 50, flipX: true });
    // Corner: both axes.
    expect(resizeRect("se", size, { x: -120, y: -60 })).toEqual({ x: -20, y: -10, w: 20, h: 10, flipX: true, flipY: true });
    // Exactly onto the opposite edge stays 1 px wide, not flipped.
    expect(resizeRect("e", size, { x: -100, y: 0 })).toEqual({ x: 0, y: 0, w: 1, h: 50 });
  });

  it("flips around the center with Alt and keeps the ratio with Shift", () => {
    expect(resizeRect("e", size, { x: -70, y: 0 }, { alt: true })).toEqual({ x: 30, y: 0, w: 40, h: 50, flipX: true });
    expect(resizeRect("se", size, { x: -300, y: 0 }, { shift: true })).toEqual({ x: -200, y: 0, w: 200, h: 100, flipX: true });
  });

  it("leaves untouched axes exactly as they were", () => {
    expect(resizeRect("e", { w: 80.4, h: 19.2 }, { x: 10, y: 0 })).toEqual({ x: 0, y: 0, w: 90, h: 19.2 });
  });
});

describe("resizeCommand", () => {
  it("is a plain node.resize when the origin stays put", () => {
    expect(resizeCommand(rect, { x: 0, y: 0, w: 120, h: 60 })).toEqual({ command: "node.resize", args: { ids: ["r"], w: 120, h: 60 } });
  });

  it("sets size and transform together (one undo step, constraints applied) when the origin moves", () => {
    expect(resizeCommand(rect, { x: -10, y: -5, w: 110, h: 55 })).toEqual({
      command: "node.setGeometry",
      args: { items: [{ id: "r", size: { w: 110, h: 55 }, transform: { a: 1, b: 0, c: 0, d: 1, e: 0, f: 15 } }] },
    });
  });

  it("passes ⌘ (ignore constraints) on", () => {
    expect(resizeCommand(rect, { x: 0, y: 0, w: 120, h: 60 }, true)?.args).toEqual({ ids: ["r"], w: 120, h: 60, ignoreConstraints: true });
    expect(resizeCommand(rect, { x: -10, y: 0, w: 110, h: 50 }, true)?.args).toMatchObject({ ignoreConstraints: true });
  });

  it("mirrors the transform when the box flipped", () => {
    // rect: 100×50 at (10, 20). East handle crossed: box x ∈ [-50, 0] → origin at local x = 0, a = -1.
    const c = resizeCommand(rect, { x: -50, y: 0, w: 50, h: 50, flipX: true });
    expect(c).toEqual({
      command: "node.setGeometry",
      args: { items: [{ id: "r", size: { w: 50, h: 50 }, transform: { a: -1, b: 0, c: 0, d: 1, e: 10, f: 20 } }] },
    });
    const t = boxTransform({ a: 1, b: 0, c: 0, d: 1, e: 0, f: 0 }, { x: 0, y: -20, w: 10, h: 20, flipY: true });
    expect(t).toEqual({ a: 1, b: 0, c: 0, d: -1, e: 0, f: 0 });
  });

  it("returns null for no change", () => {
    expect(resizeCommand(rect, { x: 0, y: 0, w: 100, h: 50 })).toBeNull();
  });

  it("makes auto-width text wrap (width only) or fixed (height changed)", () => {
    expect(resizeCommand(text, { x: 0, y: 0, w: 120, h: 19.2 })?.args).toEqual({ ids: ["t"], properties: { "text.resize": "autoHeight", size: { w: 120, h: 19.2 } } });
    expect(resizeCommand(text, { x: 0, y: 0, w: 120, h: 40 })?.args).toMatchObject({ properties: { "text.resize": "fixed" } });
  });

  it("shiftOrigin follows the layer's own axes", () => {
    const r = Math.SQRT1_2;
    const t = shiftOrigin({ a: r, b: r, c: -r, d: r, e: 100, f: 0 }, 10, 0);
    expect(t.e).toBeCloseTo(100 + 10 * r);
    expect(t.f).toBeCloseTo(10 * r);
  });
});

describe("panel commands", () => {
  it("X/Y: setPosition for one layer, one setProperties for several", () => {
    expect(positionCommand(["r"], "x", 40)).toEqual({ command: "node.setPosition", args: { id: "r", x: 40 } });
    expect(positionCommand(["a", "b"], "y", 7)).toEqual({ command: "node.setProperties", args: { ids: ["a", "b"], properties: { "transform.f": 7 } } });
    expect(positionCommand([], "x", 1)).toBeNull();
  });

  it("W/H: node.resize, rejecting sizes below 1", () => {
    expect(sizeCommand(["a", "b"], "w", 200)).toEqual({ command: "node.resize", args: { ids: ["a", "b"], w: 200 } });
    expect(sizeCommand(["a"], "h", 0)).toBeNull();
  });
});

describe("arrange commands", () => {
  it("maps Alt+A/D/W/S/H/V to align edges", () => {
    expect(ALIGN_KEYS).toEqual({ a: "left", d: "right", w: "top", s: "bottom", h: "horizontalCenter", v: "verticalCenter" });
    expect(alignCommand(["a", "b"], "top")).toEqual({ command: "node.align", args: { ids: ["a", "b"], edge: "top" } });
    expect(alignCommand([], "top")).toBeNull();
  });

  it("reorders", () => {
    expect(reorderCommand(["a"], "front")).toEqual({ command: "node.reorder", args: { ids: ["a"], direction: "front" } });
  });

  it("duplicates layers in place and screens to the right", () => {
    const isScreen = (n: Node) => doc.isScreen(n.id);
    expect(duplicateCommand([rect], isScreen)?.args).toEqual({ ids: ["r"], dx: 0, dy: 0 });
    const screen = doc.get("screen")!;
    expect(duplicateCommand([screen], isScreen)?.args).toEqual({ ids: ["screen"], beside: true });
    expect(duplicateCommand([screen, rect], isScreen)?.args).toEqual({ ids: ["screen", "r"], dx: 0, dy: 0 });
    expect(duplicateCommand([], isScreen)).toBeNull();
  });
});

describe("creation", () => {
  it("dragRect normalizes any drag direction", () => {
    expect(dragRect({ x: 50, y: 50 }, { x: 10, y: 20 })).toEqual({ x: 10, y: 20, w: 40, h: 30 });
  });

  it("Shift draws squares, Alt draws from the center", () => {
    expect(dragRect({ x: 0, y: 0 }, { x: 30, y: -10 }, { shift: true })).toEqual({ x: 0, y: -30, w: 30, h: 30 });
    expect(dragRect({ x: 100, y: 100 }, { x: 110, y: 120 }, { alt: true })).toEqual({ x: 90, y: 80, w: 20, h: 40 });
  });

  it("builds create commands with rounded geometry in the parent's space", () => {
    expect(createShapeCommand("rect", "screen", { x: 10.4, y: 20.6, w: 99.5, h: 0.2 })).toEqual({
      command: "shape.createRectangle",
      args: { parent: "screen", x: 10, y: 21, w: 100, h: 1 },
    });
    expect(createShapeCommand("ellipse", "p", { x: 0, y: 0, w: 5, h: 5 }).command).toBe("shape.createEllipse");
    expect(createShapeCommand("frame", "p", { x: 0, y: 0, w: 5, h: 5 }).command).toBe("frame.create");
  });

  it("the Frame tool makes plain frames: top-level ones are not screens; drawn around layers, it wraps them", () => {
    expect(createFrameCommand("0:1", { x: 12.2, y: 7.8, w: 100, h: 100 }, { topLevel: true })).toEqual({ command: "frame.create", args: { parent: "0:1", x: 12, y: 8, w: 100, h: 100, fill: "#FFFFFF", screen: false } });
    expect(createFrameCommand("f", { x: 0, y: 0, w: 50, h: 0.2 }, { wrap: ["a", "b"], position: 1, name: "A4" }).args).toEqual({ parent: "f", x: 0, y: 0, w: 50, h: 1, fill: "#FFFFFF", wrap: ["a", "b"], position: 1, name: "A4" });
  });

  it("the Text tool creates an empty layer: auto width on a click, a fixed box on a drag (UF1 G3/G5)", () => {
    expect(newTextCommand("p", { x: 1.4, y: 2.6 })).toEqual({ command: "text.create", args: { parent: "p", x: 1, y: 3, characters: "" } });
    expect(newTextCommand("p", { x: 1, y: 2 }, { box: { w: 200.4, h: 0.2 }, position: 0 })).toEqual({
      command: "text.create",
      args: { parent: "p", x: 1, y: 2, characters: "", w: 200, h: 1, position: 0 },
    });
  });

  it("creating in auto layout passes the flow position (UF1 C6)", () => {
    expect(createShapeCommand("rect", "f", { x: 0, y: 0, w: 5, h: 5 }, 2).args).toEqual({ parent: "f", x: 0, y: 0, w: 5, h: 5, position: 2 });
    expect(createShapeCommand("rect", "f", { x: 0, y: 0, w: 5, h: 5 }, null).args).not.toHaveProperty("position");
  });
});
