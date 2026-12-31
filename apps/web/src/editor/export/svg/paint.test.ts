import type { Node, Paint } from "@vangogh/engine";
import { describe, expect, it } from "vitest";
import { colorToCss, colorToHex, paintToCss, setColorProfile, visiblePaints } from "../../paint/color";
import { clampRadius } from "../../doc/geometry";
import { fontStack } from "../../text/richTextHtml";
import { svgId, transformAttr } from "./paint";

const solid = (r: number, g: number, b: number, a = 1, opacity = 1, visible = true): Paint => ({ type: "solid", color: { r, g, b, a }, opacity, visible });

describe("colors", () => {
  it("maps sRGB floats to CSS, folding paint opacity into alpha", () => {
    expect(colorToCss({ r: 1, g: 0.5, b: 0, a: 1 })).toBe("rgb(255 128 0)");
    expect(colorToCss({ r: 0, g: 0, b: 0, a: 0.5 }, 0.5)).toBe("rgb(0 0 0 / 0.25)");
    expect(paintToCss(solid(0.0784, 0.451, 0.902, 1, 0.8))).toBe("rgb(20 115 230 / 0.8)");
  });

  it("formats uppercase hex for panels and commands", () => {
    expect(colorToHex({ r: 0.0784, g: 0.451, b: 0.902, a: 0.3 })).toBe("#1473E6");
    expect(colorToHex({ r: 2, g: -1, b: 0, a: 1 })).toBe("#FF0000");
  });

  it("skips hidden and fully transparent paints", () => {
    const paints = [solid(1, 0, 0), solid(0, 1, 0, 1, 1, false), solid(0, 0, 1, 0), solid(0, 0, 0, 1, 0), solid(1, 1, 1)];
    expect(visiblePaints(paints)).toEqual([paints[0], paints[4]]);
  });
});

describe("transforms and shapes", () => {
  it("uses translate() for plain moves and matrix() otherwise", () => {
    expect(transformAttr({ a: 1, b: 0, c: 0, d: 1, e: 0, f: 0 })).toBeUndefined();
    expect(transformAttr({ a: 1, b: 0, c: 0, d: 1, e: 10, f: -5 })).toBe("translate(10 -5)");
    expect(transformAttr({ a: 0, b: 1, c: -1, d: 0, e: 3, f: 4 })).toBe("matrix(0 1 -1 0 3 4)");
  });

  it("clamps the corner radius to half the short side", () => {
    expect(clampRadius({ cornerRadius: 999, size: { w: 100, h: 40 } })).toBe(20);
    expect(clampRadius({ cornerRadius: 8, size: { w: 100, h: 40 } })).toBe(8);
    expect(clampRadius({ cornerRadius: -3, size: { w: 10, h: 10 } })).toBe(0);
  });

  it("draws inside/outside strokes of every closed shape as a clipped double stroke, like Skia (H1 W6)", async () => {
    const { elsToMarkup, strokeEls } = await import("./shapes");
    const red = [{ type: "solid" as const, color: { r: 1, g: 0, b: 0, a: 1 }, opacity: 1, visible: true }];
    const shape = (kind: Node["kind"], extra: Partial<Node> = {}): Node => ({
      id: "1:1", kind, parent: "0:1", index: "a", name: "s", visible: true, locked: false, transform: { a: 1, b: 0, c: 0, d: 1, e: 0, f: 0 },
      size: { w: 100, h: 4 }, opacity: 1, fills: [], strokes: red, strokeWeight: 4, cornerRadius: 4, clipsContent: false, ...extra,
    });
    // A 100×4 rect with a 4 px inside stroke: was a zero-height inset rect (invisible); now the
    // whole shape is stroke, clipped by its own rounded outline.
    const inside = elsToMarkup(strokeEls(shape("rectangle"), "u"));
    expect(inside).toContain('<clipPath id="sc-u"><rect width="100" height="4" rx="2"/></clipPath>');
    expect(inside).toContain('<g clip-path="url(#sc-u)"><rect width="100" height="4" rx="2" fill="none" stroke-width="8" stroke="');
    const ellipse = elsToMarkup(strokeEls(shape("ellipse", { size: { w: 200, h: 20 } }), "u"));
    expect(ellipse).toContain('<ellipse cx="100" cy="10" rx="100" ry="10" fill="none" stroke-width="8"');
    const outside = elsToMarkup(strokeEls(shape("rectangle", { strokeStyle: { align: "outside", dashes: [], join: "miter", cap: "none" } }), "u"));
    expect(outside).toContain('<mask id="sm-u"');
    expect(outside).toContain('stroke-width="8"');
    const center = elsToMarkup(strokeEls(shape("ellipse", { strokeStyle: { align: "center", dashes: [], join: "miter", cap: "none" } }), "u"));
    expect(center).not.toContain("clip-path");
    expect(center).toContain('stroke-width="4"');
  });

  it("fills each vector region with its own rule, as one union (H1 W8)", async () => {
    const { elsToMarkup, fillEls } = await import("./shapes");
    const { networkFromPath, insideNetworkFill } = await import("../../doc/vector");
    const { parseSvgPath } = await import("../../doc/vectorPath");
    // An evenodd ring (0–100 with a 25–75 hole) and a nonzero square over its corner (0–20).
    const ring = networkFromPath(parseSvgPath("M0 0 H100 V100 H0 Z M25 25 H75 V75 H25 Z"), "evenodd");
    const sq = networkFromPath(parseSvgPath("M0 0 H20 V20 H0 Z"));
    const k = ring.vertices.length;
    const s = ring.segments.length;
    const vector = {
      vertices: [...ring.vertices, ...sq.vertices],
      segments: [...ring.segments, ...sq.segments.map((g) => ({ ...g, start: g.start + k, end: g.end + k }))],
      regions: [...ring.regions, ...sq.regions.map((r) => ({ ...r, loops: r.loops.map((l) => l.map((i) => i + s)) }))],
    };
    const red = [{ type: "solid" as const, color: { r: 1, g: 0, b: 0, a: 0.5 }, opacity: 1, visible: true }];
    const n: Node = {
      id: "1:1", kind: "vector", parent: "0:1", index: "a", name: "v", visible: true, locked: false, transform: { a: 1, b: 0, c: 0, d: 1, e: 0, f: 0 },
      size: { w: 100, h: 100 }, opacity: 1, fills: red, strokes: [], strokeWeight: 0, cornerRadius: 0, clipsContent: false, vector,
    };
    const svg = elsToMarkup(fillEls(n, "u"));
    // Was: one path, evenodd for everything — the square's overlap with the ring cancelled out.
    expect(svg.match(/<path /g)).toHaveLength(2);
    expect(svg).toMatch(/<clipPath id="rc-u"><path d="[^"]+" fill-rule="evenodd" clip-rule="evenodd"\/><path d="[^"]+"\/><\/clipPath>/);
    expect(svg).toContain('<g clip-path="url(#rc-u)"><rect x="-100000"');
    // Hit testing agrees: the square's corner over the ring is inside, the ring's hole is not.
    expect(insideNetworkFill(vector, { x: 10, y: 10 })).toBe(true);
    expect(insideNetworkFill(vector, { x: 50, y: 50 })).toBe(false);
    // One region stays one path with its rule.
    expect(elsToMarkup(fillEls({ ...n, vector: ring }, "u"))).toMatch(/^<path d="[^"]+" fill-rule="evenodd" clip-rule="evenodd" fill="/);
  });

  it("skips paints and effects this build doesn't know instead of crashing (H1 W9)", async () => {
    const { elsToMarkup, fillEls, strokeEls } = await import("./shapes");
    const { effectFilter, effectsCss } = await import("../../doc/effects");
    const { textEls } = await import("../../text/richTextHtml");
    const { paintColor } = await import("../../paint/color");
    // What a newer server might send: a new paint type, a new gradient kind, a new effect type.
    const mesh = { type: "mesh", patches: [], opacity: 1, visible: true } as unknown as Paint;
    const spiral = { type: "gradient", kind: "spiral", stops: [], handles: [], opacity: 1, visible: true } as unknown as Paint;
    const glow = { type: "glow", radius: 4, visible: true } as unknown as NonNullable<Node["effects"]>[number];
    const red = solid(1, 0, 0);
    const n: Node = {
      id: "1:1", kind: "rectangle", parent: "0:1", index: "a", name: "r", visible: true, locked: false, transform: { a: 1, b: 0, c: 0, d: 1, e: 0, f: 0 },
      size: { w: 10, h: 10 }, opacity: 1, fills: [mesh, red, spiral], strokes: [spiral, mesh], strokeWeight: 2, cornerRadius: 0, clipsContent: false, effects: [glow],
    };
    expect(visiblePaints(n.fills)).toEqual([red]);
    expect(paintToCss(mesh)).toBe("transparent");
    expect(paintColor(spiral)).toEqual({ r: 0.5, g: 0.5, b: 0.5, a: 1 });
    expect(elsToMarkup(fillEls(n, "u")).match(/<rect /g)).toHaveLength(1);
    expect(strokeEls(n, "u")).toEqual([]);
    // Was: treated as an inner shadow, then threw reading `color.r`.
    expect(effectFilter(n)).toBeNull();
    expect(effectsCss(n)).toEqual([]);
    expect(textEls({ characters: "Hi", fontFamily: "Geist", fontSize: 12, fontWeight: 400, letterSpacing: 0, align: "left", resize: "autoWidth" },[red, mesh], n.size).style).toMatchObject({ color: "rgb(255 0 0)" });
  });

  it("lays gradients out on the box in pixels, like Skia and codegen (H1 W15 = D2)", async () => {
    const { elsToMarkup, fillEls, strokeEls } = await import("./shapes");
    const grad = (kind: "linear" | "radial" | "angular" | "diamond", handles: { x: number; y: number }[]): Paint => ({
      type: "gradient", kind, handles, opacity: 1, visible: true,
      stops: [{ position: 0, color: { r: 1, g: 0, b: 0, a: 1 } }, { position: 1, color: { r: 0, g: 0, b: 1, a: 1 } }],
    });
    const box = { w: 200, h: 100 };
    // Angular from the center toward the top-right corner: Skia starts at 63.43° (in pixels), not 45°.
    const angular = grad("angular", [{ x: 0.5, y: 0.5 }, { x: 1, y: 0 }, { x: 0.5, y: 1 }]);
    expect(paintToCss(angular, box)).toBe("conic-gradient(from 63.43deg at 50% 50%, rgb(255 0 0) 0%, rgb(0 0 255) 100%)");
    // Linear from the top to the middle: Skia ends the gradient at 50%, not at the bottom.
    expect(paintToCss(grad("linear", [{ x: 0.5, y: 0 }, { x: 0.5, y: 0.5 }]), { w: 100, h: 100 })).toBe("linear-gradient(180deg, rgb(255 0 0) 0%, rgb(0 0 255) 50%)");
    // A diagonal on a wide box: stops re-projected onto CSS's gradient line (codegen's exact rule).
    expect(paintToCss(grad("linear", [{ x: 0, y: 0 }, { x: 1, y: 1 }]), box)).toBe("linear-gradient(116.57deg, rgb(255 0 0) 0%, rgb(0 0 255) 100%)");
    expect(paintToCss(grad("radial", [{ x: 0.5, y: 0.5 }, { x: 1, y: 0.5 }, { x: 0.5, y: 1 }]), box)).toBe("radial-gradient(50% 50% at 50% 50%, rgb(255 0 0) 0%, rgb(0 0 255) 100%)");
    // A Display P3 document (P3.8b): the values are P3 colours, blended in P3 like Skia blends them.
    expect(setColorProfile("displayP3")).toBe(true);
    try {
      expect(colorToCss({ r: 1, g: 0.5, b: 0, a: 0.5 })).toBe("color(display-p3 1 0.5 0 / 0.5)");
      expect(paintToCss(angular, box)).toBe("conic-gradient(from 63.43deg at 50% 50% in display-p3, color(display-p3 1 0 0) 0%, color(display-p3 0 0 1) 100%)");
      expect(paintToCss(grad("linear", [{ x: 0, y: 0 }, { x: 1, y: 1 }]), box)).toMatch(/^linear-gradient\(116\.57deg in display-p3, color\(display-p3 1 0 0\) 0%/);
      expect(paintToCss(grad("radial", [{ x: 0.5, y: 0.5 }, { x: 1, y: 0.5 }, { x: 0.5, y: 1 }]), box)).toMatch(/^radial-gradient\(50% 50% at 50% 50% in display-p3, /);
    } finally {
      setColorProfile("srgb");
    }
    expect(colorToCss({ r: 1, g: 0.5, b: 0, a: 1 })).toBe("rgb(255 128 0)");

    // The canvas draws angular in handle space (Skia's sweep): a conic gradient under the handle matrix.
    const rect = (extra: Partial<Node>): Node => ({
      id: "1:1", kind: "rectangle", parent: "0:1", index: "a", name: "r", visible: true, locked: false, transform: { a: 1, b: 0, c: 0, d: 1, e: 0, f: 0 },
      size: box, opacity: 1, fills: [], strokes: [], strokeWeight: 0, cornerRadius: 0, clipsContent: false, ...extra,
    });
    const fill = elsToMarkup(fillEls(rect({ fills: [angular] }), "u"));
    expect(fill).toContain('transform="matrix(1 -0.5 0 0.5 100 50)"'); // u = (100, −50), v = (0, 50), ÷ 100
    expect(fill).toContain("conic-gradient(from 90deg, rgb(255 0 0) 0%, rgb(0 0 255) 100%)");
    expect(fill).toContain('<clipPath id="gc-u-f0">');
    // Strokes too, through a mask of the stroke (was: drawn as a linear gradient).
    const stroke = elsToMarkup(strokeEls(rect({ strokes: [angular], strokeWeight: 4, strokeStyle: { align: "center", dashes: [], join: "miter", cap: "none" } }), "u"));
    expect(stroke).toContain('<mask id="gc-u-s0"');
    expect(stroke).toContain('stroke="#fff"');
    expect(stroke).toContain("conic-gradient(from 90deg");
    expect(stroke).not.toContain("linearGradient");
    // Skia draws diamond strokes as linear along u; diamond fills as four quadrants.
    const diamond = grad("diamond", [{ x: 0.5, y: 0.5 }, { x: 1, y: 0.5 }, { x: 0.5, y: 1 }]);
    expect(elsToMarkup(strokeEls(rect({ strokes: [diamond], strokeWeight: 4 }), "u"))).toContain('<linearGradient id="g-u-s0" gradientUnits="userSpaceOnUse" x1="100" y1="50" x2="200" y2="50">');
    expect(elsToMarkup(fillEls(rect({ fills: [diamond] }), "u")).match(/<polygon /g)).toHaveLength(4);
  });

  it("makes SVG-safe ids", () => {
    expect(svgId("clip", "12:345")).toBe("clip-12_345");
  });
});

describe("text", () => {
  it("falls back to Geist for unknown families", () => {
    expect(fontStack("Geist")).toBe('"Geist", system-ui, sans-serif');
    expect(fontStack('Evil"Font')).toBe('"Evil\\"Font", "Geist", system-ui, sans-serif');
    expect(fontStack("A\\B\n2\tC\0D")).toBe('"A\\\\B\\a 2\\9 C\ufffdD", "Geist", system-ui, sans-serif');
  });
});

describe("boolean masks", () => {
  it("builds one mask per operation from the children's areas", async () => {
    const { booleanMask, elsToMarkup, booleanFillEls } = await import("./shapes");
    const kids: Record<string, Node> = {};
    const base = (id: string, x: number): Node => ({
      id, kind: "rectangle", parent: "b", index: "a", name: id, visible: true, locked: false,
      transform: { a: 1, b: 0, c: 0, d: 1, e: x, f: 0 }, size: { w: 10, h: 10 }, opacity: 1, fills: [], strokes: [], strokeWeight: 0, cornerRadius: 0, clipsContent: false,
    });
    kids.a = base("a", 0);
    kids.c = base("c", 5);
    const src = { get: (id: string) => kids[id], children: () => ["a", "c"] };
    const b = { ...base("b", 0), kind: "booleanOp" as const, boolean: { op: "subtract" as const }, fills: [{ type: "solid" as const, color: { r: 1, g: 0, b: 0, a: 1 }, opacity: 1, visible: true }] };
    const sub = elsToMarkup([booleanMask(src, b, "u")!.mask]);
    expect(sub).toContain('fill="#fff"');
    expect(sub).toContain('fill="#000" transform="translate(5 0)"');
    const ex = elsToMarkup([booleanMask(src, { ...b, boolean: { op: "exclude" } }, "u")!.mask]);
    expect(ex).toContain("mix-blend-mode:difference");
    const inter = elsToMarkup([booleanMask(src, { ...b, boolean: { op: "intersect" } }, "u")!.mask]);
    expect(inter.match(/<mask /g)!.length).toBe(2);
    expect(elsToMarkup(booleanFillEls(src, b, "u"))).toContain('mask="url(#bm-u)"');
  });

  it("skips hidden and line children like Rust; the subtract base is the first remaining one (H1 W5)", async () => {
    const { booleanMask, elsToMarkup } = await import("./shapes");
    const node = (id: string, x: number, extra: Partial<Node> = {}): Node => ({
      id, kind: "rectangle", parent: "b", index: "a", name: id, visible: true, locked: false,
      transform: { a: 1, b: 0, c: 0, d: 1, e: x, f: 0 }, size: { w: 10, h: 10 }, opacity: 1, fills: [], strokes: [], strokeWeight: 0, cornerRadius: 0, clipsContent: false, ...extra,
    });
    const kids: Record<string, Node> = { h: node("h", 0, { visible: false }), l: node("l", 1, { kind: "line" }), a: node("a", 2), c: node("c", 5) };
    const src = { get: (id: string) => kids[id], children: () => ["h", "l", "a", "c"] };
    const b = node("b", 0, { kind: "booleanOp", boolean: { op: "subtract" } });
    const sub = elsToMarkup([booleanMask(src, b, "u")!.mask]);
    // Was: the hidden bottom child left no white base, so every remaining child painted black.
    expect(sub).toContain('fill="#fff" transform="translate(2 0)"');
    expect(sub).toContain('fill="#000" transform="translate(5 0)"');
    expect(sub).not.toContain("translate(0 0)");
    expect(sub).not.toContain("translate(1 0)");
    // Was: a hidden child made the intersection empty. Now it's a ∩ c (two masks).
    const inter = elsToMarkup([booleanMask(src, { ...b, boolean: { op: "intersect" } }, "u")!.mask]);
    expect(inter.match(/<mask /g)!.length).toBe(2);
    expect(inter.match(/<rect /g)!.length).toBe(2);
    // No operands → nothing to draw.
    expect(booleanMask({ get: (id: string) => kids[id], children: () => ["h", "l"] }, b, "u")).toBeNull();
  });
});
