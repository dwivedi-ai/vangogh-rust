import type { Node } from "@vangogh/engine";
import { describe, expect, it } from "vitest";
import { areaContains } from "../../doc/selection";
import { scene } from "../../doc/test-utils";
import { networkFromPath } from "../../doc/vector";
import { parseSvgPath } from "../../doc/vectorPath";
import { dragArc } from "../../canvas/ArcHandles";
import { booleanStrokeEls, elsToMarkup, fillEls, layerCapReach, loadClipper, strokeEls, type NodeSource } from "./shapes";

// WP-D graphics on the SVG canvas and in SVG export: the same geometry as Skia (shared fixtures
// cover the numbers; these check that the renderer uses it).

const black = [{ type: "solid" as const, color: { r: 0, g: 0, b: 0, a: 1 }, opacity: 1, visible: true }];
const shape = (kind: Node["kind"], extra: Partial<Node> = {}): Node => ({
  id: "1:1", kind, parent: "0:1", index: "a", name: "s", visible: true, locked: false, transform: { a: 1, b: 0, c: 0, d: 1, e: 0, f: 0 },
  size: { w: 100, h: 100 }, opacity: 1, fills: black, strokes: [], strokeWeight: 0, cornerRadius: 0, clipsContent: false, ...extra,
});

describe("shapes on the SVG canvas", () => {
  it("draws smoothed corners and ellipse arcs as paths (P3.2c, P3.2d)", () => {
    const smooth = elsToMarkup(fillEls(shape("rectangle", { cornerRadius: 20, cornerSmoothing: 0.6 }), "u"));
    expect(smooth).toMatch(/^<path d="M0 32 C/);
    expect(elsToMarkup(fillEls(shape("rectangle", { cornerRadius: 20 }), "u"))).toContain('<rect width="100" height="100" rx="20"');
    const pie = elsToMarkup(fillEls(shape("ellipse", { arc: { startingAngle: 0, endingAngle: Math.PI / 2, innerRadius: 0 } }), "u"));
    expect(pie).toMatch(/^<path d="M100 50 C.* L50 50 Z"/);
  });

  it("hit-tests pies and rings by their area (P3.2d)", () => {
    const doc = scene({ "1:1": ["ellipse", { w: 100, h: 100, arc: { startingAngle: 0, endingAngle: Math.PI / 2, innerRadius: 0 } }], "1:2": ["ellipse", { x: 200, w: 100, h: 100, arc: { startingAngle: 0, endingAngle: 2 * Math.PI, innerRadius: 0.5 } }] });
    expect(areaContains(doc, "1:1", { x: 75, y: 75 })).toBe(true);
    expect(areaContains(doc, "1:1", { x: 25, y: 25 })).toBe(false);
    expect(areaContains(doc, "1:2", { x: 250, y: 250 - 200 })).toBe(false);
    expect(areaContains(doc, "1:2", { x: 205, y: 50 })).toBe(true);
  });

  it("dashes per-side strokes through a mask of dashed side lines (P3.7a)", () => {
    const n = shape("rectangle", { fills: [], strokes: black, strokeWeight: 4, strokeStyle: { dashes: [10, 10], join: "miter", cap: "none", weights: { top: 4, right: 0, bottom: 0, left: 2 } } });
    const svg = elsToMarkup(strokeEls(n, "u"));
    expect(svg).toContain('<mask id="sd-u"');
    expect(svg).toContain('<line x1="0" y1="2" x2="100" y2="2" stroke="#fff" stroke-width="4" stroke-dasharray="10 10"/>');
    expect(svg).toContain('<line x1="1" y1="100" x2="1" y2="0" stroke="#fff" stroke-width="2"');
    // Without dashes the ring is filled as before.
    expect(elsToMarkup(strokeEls({ ...n, strokeStyle: { ...n.strokeStyle!, dashes: [] } }, "u"))).not.toContain("<mask");
  });

  it("draws caps on lines and open vector ends (P3.2b)", () => {
    const line = shape("line", { size: { w: 100, h: 0 }, fills: [], strokes: black, strokeWeight: 2, line: { startCap: "none", endCap: "triangleArrow" } });
    const svg = elsToMarkup(strokeEls(line, "u"));
    expect(svg).toContain('<path d="M100 -4.2 L107.275 0 L100 4.2 Z" fill="');
    expect(layerCapReach(line)).toBeCloseTo(7.275, 3);
    const net = networkFromPath(parseSvgPath("M0 0 L50 0"));
    net.vertices[0]!.cap = "arrow";
    const v = shape("vector", { size: { w: 50, h: 0 }, fills: [], strokes: black, strokeWeight: 2, vector: net });
    expect(elsToMarkup(strokeEls(v, "v"))).toContain('<path d="M7 4.2 L0 0 L7 -4.2" fill="none" stroke-width="2"');
    expect(layerCapReach(v)).toBe(7);
  });

  it("strokes a boolean group's combined outline (P3.2a)", async () => {
    await loadClipper();
    const kids: Record<string, Node> = {
      "1:2": shape("rectangle", { id: "1:2", size: { w: 10, h: 10 } }),
      "1:3": shape("rectangle", { id: "1:3", size: { w: 10, h: 10 }, transform: { a: 1, b: 0, c: 0, d: 1, e: 5, f: 0 } }),
    };
    const src: NodeSource = { get: (id) => kids[id], children: () => ["1:2", "1:3"] };
    const group = shape("booleanOp", { boolean: { op: "union" }, strokes: black, strokeWeight: 1, strokeStyle: { align: "center", dashes: [], join: "miter", cap: "none" } });
    const svg = elsToMarkup(booleanStrokeEls(src, group, "u"));
    // One outline around the union (0–15 × 0–10), not the two squares.
    expect(svg).toMatch(/<path d="M0 0 L15 0 L15 10 L0 10 Z"|<path d="M0 0 L0 10 L15 10 L15 0 Z"/);
    const sub = elsToMarkup(booleanStrokeEls(src, { ...group, boolean: { op: "subtract" } }, "u"));
    expect(sub).toMatch(/5 0|0 5/);
    expect(booleanStrokeEls(src, { ...group, strokes: [] }, "u")).toEqual([]);
  });
});

describe("arc handles (P3.2d)", () => {
  const size = { w: 100, h: 100 };
  const full = { startingAngle: 0, endingAngle: 2 * Math.PI, innerRadius: 0 };
  it("sweep follows the pointer round, past ±180°", () => {
    let a = dragArc(full, "sweep", { x: 50, y: 100 }, size, 0);
    expect(a.arc.endingAngle).toBeCloseTo(Math.PI / 2, 9);
    a = dragArc(a.arc, "sweep", { x: 0, y: 50 }, size, a.angle);
    a = dragArc(a.arc, "sweep", { x: 50, y: 0 }, size, a.angle);
    expect(a.arc.endingAngle).toBeCloseTo((3 * Math.PI) / 2, 9);
  });
  it("start keeps the sweep; ratio opens a hole", () => {
    const pie = { ...full, endingAngle: Math.PI / 2 };
    const s = dragArc(pie, "start", { x: 50, y: 0 }, size, 0);
    expect(s.arc.startingAngle).toBeCloseTo(-Math.PI / 2, 9);
    expect(s.arc.endingAngle - s.arc.startingAngle).toBeCloseTo(Math.PI / 2, 9);
    expect(dragArc(pie, "ratio", { x: 75, y: 50 }, size, 0).arc.innerRadius).toBeCloseTo(0.5, 9);
  });
});
