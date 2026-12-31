import type { Paint } from "@vangogh/engine";
import { describe, expect, it } from "vitest";
import type { GradientPaint } from "./color";
import { addStop, colorAt, convertPaint, moveHandle, moveStop, recolorStop, removeStop } from "./gradients";

const blue = { r: 0, g: 0.4, b: 1, a: 1 };
const solid: Paint = { type: "solid", color: blue, opacity: 0.8, visible: true };

describe("gradients", () => {
  it("converts like Figma: the color fades out; back to solid keeps the first stop", () => {
    const g = convertPaint(solid, "linear") as GradientPaint;
    expect(g.stops).toEqual([
      { position: 0, color: blue },
      { position: 1, color: { ...blue, a: 0 } },
    ]);
    expect(g.handles[0]).toEqual({ x: 0.5, y: 0 });
    expect(g.opacity).toBe(0.8);
    const r = convertPaint(g, "radial") as GradientPaint;
    expect(r.stops).toBe(g.stops);
    expect(r.handles[0]).toEqual({ x: 0.5, y: 0.5 });
    expect(convertPaint(r, "solid")).toEqual(solid);
    expect(convertPaint(solid, "solid")).toBe(solid);
  });

  it("adds stops with the color already there, moves, recolors and removes them", () => {
    const g = convertPaint(solid, "linear") as GradientPaint;
    expect(colorAt(g, 0.5)).toEqual({ ...blue, a: 0.5 });
    const { paint, index } = addStop(g, 0.25);
    expect(index).toBe(2);
    expect(paint.stops[2]).toEqual({ position: 0.25, color: { ...blue, a: 0.75 } });
    expect(moveStop(paint, 2, 1.5).stops[2]!.position).toBe(1);
    expect(recolorStop(paint, 0, { r: 1, g: 0, b: 0, a: 1 }).stops[0]!.color.r).toBe(1);
    expect(removeStop(paint, 2).stops).toHaveLength(2);
    expect(removeStop(g, 0).stops).toHaveLength(2); // never fewer than two
    expect(moveHandle(g, 1, { x: 0.123456, y: 2 }).handles[1]).toEqual({ x: 0.1235, y: 2 });
  });
});
