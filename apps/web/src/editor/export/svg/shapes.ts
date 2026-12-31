// SVG export: a layer's fills and strokes as SVG element specs (rendered as markup), drawn by the
// engine's rules (crates/vangogh-render) so an exported SVG matches the canvas.
//
// Solid paints are plain `fill`/`stroke` colors. Gradients (P3.3) use SVG gradients in the layer's
// local pixels: linear and radial natively; diamond fills as four linear quadrants clipped by the
// shape (strokes: linear, like Skia); angular as a CSS conic gradient in a <foreignObject> laid out
// in the gradient's handle space, clipped by the shape or masked by the stroke (SVG has none).
// Strokes sit inside the shape like Figma's default: a double-width stroke clipped to it (as Skia draws).

import type { Affine, ImageFilters, LineCap, Node, NodeId, Paint, StrokeAlign, StrokeWeights, WindingRule } from "@vangogh/engine";
import { frameLike } from "../../doc/kinds";
import { colorToCss, cssStops, paintToCss, sortedStops, visiblePaints, type GradientPaint } from "../../paint/color";
import { pointsAttr, polygonPoints } from "../../doc/polygon";
import { capPath, capReach, ellipseArc, placeEls, smoothedRect } from "../../doc/shapePaths";
import { clampRadius, strokeAlignOf } from "../../doc/geometry";
import { svgId, transformAttr } from "./paint";
import { drawnNetwork, endCaps, fillPaths, regionUnfilled, strokeD } from "../../doc/vector";
import { parseSvgPath, toSvgD, type PathEl } from "../../doc/vectorPath";
import { pathPolylines } from "../../doc/vector";
import type { MultiPolygon, Pair, Polygon as PcPolygon, Ring as PcRing } from "polygon-clipping";

/*
 * Polygon clipping (boolean strokes in SVG export) loads on first use: the canvas (the engine)
 * never needs it, so it stays out of the main bundle.
 */
type Clipper = typeof import("polygon-clipping");
let polygonClipping: Clipper | null = null;
let clipperLoad: Promise<void> | null = null;

/** Load the polygon clipper (once). */
export function loadClipper(): Promise<void> {
  clipperLoad ??= import("polygon-clipping").then((m) => {
    // Its ESM build exports one default object; the typings list the functions.
    polygonClipping = (m as unknown as { default?: Clipper }).default ?? m;
  });
  return clipperLoad;
}
import { filterMatrix, imagePlacement, imageUrl, isNeutral, toneTable } from "../../paint/images";

interface SvgEl {
  tag: string;
  attrs: Record<string, string | number | undefined>;
  children?: (SvgEl | string)[];
}

const el = (tag: string, attrs: SvgEl["attrs"], children?: SvgEl["children"]): SvgEl => ({ tag, attrs, children });
const r3 = (v: number) => Math.round(v * 1000) / 1000;
/** Far past anything on a canvas: regions and areas that mustn't cut anything off. */
const BIG = 1e5;
const bigRect = (attrs: SvgEl["attrs"] = {}) => el("rect", { x: -BIG, y: -BIG, width: BIG * 2, height: BIG * 2, ...attrs });

/** Components, sets and instances paint and clip their children just like frames. */
export const svgKind = (n: Node) => frameLike(n) ? "frame" : n.kind;

/** The geometry of a closed shape (as an element without paint), in local pixels. */
function geometry(n: Node): SvgEl | null {
  const { w, h } = n.size;
  switch (svgKind(n)) {
    case "rectangle":
    case "frame":
    case "section": {
      const smooth = smoothedRect(n);
      if (smooth) return el("path", { d: toSvgD(smooth) });
      return el("rect", { width: Math.max(0, w), height: Math.max(0, h), rx: clampRadius(n) || undefined });
    }
    case "ellipse": {
      const arc = ellipseArc(n);
      if (arc) return el("path", { d: toSvgD(arc) });
      return el("ellipse", { cx: w / 2, cy: h / 2, rx: Math.max(0, w / 2), ry: Math.max(0, h / 2) });
    }
    case "polygon":
    case "star":
      return el("polygon", { points: pointsAttr(polygonPoints(n)) });
    case "vector": {
      // Each region fills with its own winding rule, and the fill area is their union (Figma; Rust
      // `regions_path`). A network without regions fills each chain (implicitly closed).
      const region = (f: ReturnType<typeof fillPaths>[number]) => {
        const rule = f.rule === "evenodd" ? "evenodd" : undefined;
        // clip-rule matters when the shape is used as a clip path (inside strokes, angular/diamond fills).
        return el("path", { d: toSvgD(f.els), "fill-rule": rule, "clip-rule": rule });
      };
      // Regions the paint bucket emptied aren't part of the shape.
      const net = drawnNetwork(n);
      const fills = fillPaths(net).filter((_, i) => !net.regions[i] || !regionUnfilled(net.regions[i]!));
      if (fills.length <= 1) return fills[0] ? region(fills[0]) : null;
      // Several regions: a group, painted through a clip of their union (`fillEls`, `clipShapes`).
      return el("g", {}, fills.map(region));
    }
    default:
      return null;
  }
}

/** A frame's clip outline (rounded or smoothed corners), as markup for a <clipPath>. */
export function frameClipMarkup(n: Node): string {
  const g = geometry(n);
  return g ? elsToMarkup([g]) : "";
}

/** How far a layer's caps reach past its ends (Rust `cap_reach`): lines always have room for arrowheads. */
export function layerCapReach(n: CapNode): number {
  const caps = layerCaps(n);
  if (n.kind !== "line" && !caps.length) return 0;
  return capReach(n.strokeWeight, caps.map((c) => c.cap));
}

/** A shape as clip-path content: a clip path clips to the union of its children (multi-region vectors). */
const clipShapes = (s: SvgEl): SvgEl[] => (s.tag === "g" ? (s.children as SvgEl[]) : [s]);

function stopEls(p: GradientPaint): SvgEl[] {
  return sortedStops(p).map((s) =>
    el("stop", { offset: r3(s.position), "stop-color": colorToCss({ ...s.color, a: 1 }), "stop-opacity": s.color.a * p.opacity < 1 ? r3(s.color.a * p.opacity) : undefined }),
  );
}

/** The gradient's handles in local pixels: c (start/center), u = end − c, v = width − c. */
function axes(p: GradientPaint, n: Node) {
  const at = (i: number, fx: number, fy: number) => {
    const h = p.handles[i];
    return { x: (h?.x ?? fx) * n.size.w, y: (h?.y ?? fy) * n.size.h };
  };
  const c = at(0, 0.5, 0.5);
  const e = at(1, 1, 0.5);
  const w = at(2, 0.5, 1);
  return { c, u: { x: e.x - c.x, y: e.y - c.y }, v: { x: w.x - c.x, y: w.y - c.y }, e };
}

const matrix = (a: { c: { x: number; y: number }; u: { x: number; y: number }; v: { x: number; y: number } }) =>
  `matrix(${r3(a.u.x)} ${r3(a.u.y)} ${r3(a.v.x)} ${r3(a.v.y)} ${r3(a.c.x)} ${r3(a.c.y)})`;

/**
 * One paint drawn on a shape: `paintAttr` is "fill" or "stroke" and `shape` the geometry to
 * paint (with its own stroke attrs for strokes); `clip` is the shape's outline, for paints that
 * are drawn as separate pieces (diamond, angular).
 */
function paintShape(p: Paint, n: Node, id: string, paintAttr: "fill" | "stroke", shape: SvgEl, clip: SvgEl | null): SvgEl[] {
  if (p.type === "solid") return [{ ...shape, attrs: { ...shape.attrs, [paintAttr]: paintToCss(p) } }];
  if (p.type === "image") {
    // Images: the picture placed (and turned) by its scale mode — a pattern for tiles and strokes —
    // clipped to the shape, through its adjustments' filter (P3.4b; Skia `adjust.rs`).
    const t = imagePlacement(p, n.size.w, n.size.h);
    const m = `matrix(${r3(t.a)} ${r3(t.b)} ${r3(t.c)} ${r3(t.d)} ${r3(t.e)} ${r3(t.f)})`;
    const href = imageUrl(p.hash);
    const iid = svgId("im", id);
    const opacity = p.opacity < 1 ? r3(p.opacity) : undefined;
    const fid = svgId("if", id);
    const filter = isNeutral(p.filters) ? null : adjustmentFilter(fid, p.filters!);
    const image = el("image", { href, width: p.width, height: p.height, preserveAspectRatio: "none", filter: filter ? `url(#${fid})` : undefined });
    const defs = (more: SvgEl[]) => el("defs", {}, filter ? [filter, ...more] : more);
    if (p.scaleMode === "tile" || paintAttr === "stroke" || !clip) {
      // Tiles repeat the picture in its own pixels, then the whole grid is placed (and turned).
      const tile = p.scaleMode === "tile";
      const pattern = el(
        "pattern",
        tile
          ? { id: iid, patternUnits: "userSpaceOnUse", width: p.width, height: p.height, patternTransform: m }
          : { id: iid, patternUnits: "userSpaceOnUse", width: Math.max(1, n.size.w), height: Math.max(1, n.size.h) },
        [tile ? image : { ...image, attrs: { ...image.attrs, transform: m } }],
      );
      return [defs([pattern]), { ...shape, attrs: { ...shape.attrs, [paintAttr]: `url(#${iid})`, [`${paintAttr}-opacity`]: opacity } }];
    }
    const cid = svgId("ic", id);
    return [defs([el("clipPath", { id: cid }, clipShapes(clip))]), el("g", { "clip-path": `url(#${cid})`, opacity }, [{ ...image, attrs: { ...image.attrs, transform: m } }])];
  }
  const a = axes(p, n);
  const gid = svgId("g", id);
  if (p.kind === "linear" || (p.kind === "diamond" && !clip)) {
    // Diamond strokes (and stroke rings) are linear along u, as Skia draws them; diamond fills are pieces below.
    const end = p.kind === "linear" ? a.e : { x: a.c.x + a.u.x, y: a.c.y + a.u.y };
    const g = el("linearGradient", { id: gid, gradientUnits: "userSpaceOnUse", x1: r3(a.c.x), y1: r3(a.c.y), x2: r3(end.x), y2: r3(end.y) }, stopEls(p));
    return [el("defs", {}, [g]), { ...shape, attrs: { ...shape.attrs, [paintAttr]: `url(#${gid})` } }];
  }
  if (p.kind === "radial") {
    const g = el("radialGradient", { id: gid, gradientUnits: "userSpaceOnUse", cx: 0, cy: 0, r: 1, gradientTransform: matrix(a) }, stopEls(p));
    return [el("defs", {}, [g]), { ...shape, attrs: { ...shape.attrs, [paintAttr]: `url(#${gid})` } }];
  }
  // Diamond fills and angular paints have no SVG paint server: they're drawn as pieces in the
  // gradient's handle space, like Skia — (1, 0) ↦ u, (0, 1) ↦ v around c — seen through what the
  // paint covers: the shape's outline (fills), or the painted shape itself as a mask (strokes).
  const sw = Number(shape.attrs["stroke-width"] ?? 0);
  const k = unitExtent(a, n, paintAttr === "stroke" ? sw * 4 : 0);
  if (k === null) return [];
  const cid = svgId("gc", id);
  const areaDef = clip
    ? el("clipPath", { id: cid }, clipShapes(clip))
    : el("mask", { id: cid, maskUnits: "userSpaceOnUse", x: -BIG, y: -BIG, width: BIG * 2, height: BIG * 2 }, [{ ...shape, attrs: { ...shape.attrs, [paintAttr]: "#fff" } }]);
  const through = clip ? { "clip-path": `url(#${cid})` } : { mask: `url(#${cid})` };
  if (p.kind === "diamond") {
    // Four quadrants around the center, each a linear gradient toward the diamond's edge.
    const pieces: SvgEl[] = [];
    const defs: SvgEl[] = [areaDef];
    [
      [1, 1],
      [-1, 1],
      [-1, -1],
      [1, -1],
    ].forEach(([sx, sy], q) => {
      const qid = `${gid}-${q}`;
      defs.push(el("linearGradient", { id: qid, gradientUnits: "userSpaceOnUse", x1: 0, y1: 0, x2: sx! * 0.5, y2: sy! * 0.5, gradientTransform: matrix(a) }, stopEls(p)));
      const pt = (s: number, t: number) => `${r3(a.c.x + s * a.u.x + t * a.v.x)},${r3(a.c.y + s * a.u.y + t * a.v.y)}`;
      pieces.push(el("polygon", { points: [pt(0, 0), pt(k * sx!, 0), pt(k * sx!, k * sy!), pt(0, k * sy!)].join(" "), fill: `url(#${qid})` }));
    });
    return [el("defs", {}, defs), el("g", through, pieces)];
  }
  // Angular: Skia's sweep starts along u and turns toward v, evenly in handle space — a CSS conic
  // gradient laid out there (scaled up by SWEEP_SCALE so CSS layout keeps its precision).
  const s = SWEEP_SCALE;
  const half = Math.ceil(k * s);
  const m = `matrix(${r3(a.u.x / s)} ${r3(a.u.y / s)} ${r3(a.v.x / s)} ${r3(a.v.y / s)} ${r3(a.c.x)} ${r3(a.c.y)})`;
  return [
    el("defs", {}, [areaDef]),
    el("g", through, [
      el("foreignObject", { x: -half, y: -half, width: half * 2, height: half * 2, transform: m }, [
        el("div", { xmlns: "http://www.w3.org/1999/xhtml", style: `width:100%;height:100%;background:conic-gradient(from 90deg, ${cssStops(p)})` }),
      ]),
    ]),
  ];
}

const SWEEP_SCALE = 100;

/** An image's adjustments as an SVG filter: the colour matrix, then the tone curve (Rust `adjust.rs`). */
function adjustmentFilter(id: string, f: ImageFilters): SvgEl {
  const prims: SvgEl[] = [el("feColorMatrix", { type: "matrix", values: filterMatrix(f).map((v) => r3(v * 1000) / 1000).join(" ") })];
  if (f.highlights || f.shadows) {
    const table = toneTable(f, 33).map((v) => Math.round(v * 10000) / 10000).join(" ");
    prims.push(el("feComponentTransfer", {}, ["feFuncR", "feFuncG", "feFuncB"].map((tag) => el(tag, { type: "table", tableValues: table }))));
  }
  return el("filter", { id, "color-interpolation-filters": "sRGB", x: 0, y: 0, width: 1, height: 1 }, prims);
}

/**
 * Half-size of the square around the origin of handle space that covers the layer's box (grown by
 * `reach` px for what strokes draw past it), or null when the handles are degenerate (u ∥ v).
 */
function unitExtent(a: ReturnType<typeof axes>, n: Node, reach: number): number | null {
  const det = a.u.x * a.v.y - a.u.y * a.v.x;
  if (Math.abs(det) < 1e-9) return null;
  let k = 0;
  for (const x of [-reach, n.size.w + reach]) {
    for (const y of [-reach, n.size.h + reach]) {
      const [dx, dy] = [x - a.c.x, y - a.c.y];
      k = Math.max(k, Math.abs((a.v.y * dx - a.v.x * dy) / det), Math.abs((a.u.x * dy - a.u.y * dx) / det));
    }
  }
  return k;
}

/** Fills of a closed shape (rect, frame background, ellipse, polygon, star), bottom to top. */
export function fillEls(n: Node, uid: string): SvgEl[] {
  if (n.kind === "vector" && n.vector?.regions.some((r) => r.fills)) {
    // Regions with their own paints (the paint bucket): each region with its paints, or the layer's.
    const net = drawnNetwork(n);
    return fillPaths(net).flatMap((f, i) => {
      const rule = f.rule === "evenodd" ? "evenodd" : undefined;
      const shape = el("path", { d: toSvgD(f.els), "fill-rule": rule, "clip-rule": rule });
      return visiblePaints(net.regions[i]?.fills ?? n.fills).flatMap((p, j) => paintShape(p, n, `${uid}-r${i}f${j}`, "fill", shape, shape));
    });
  }
  const shape = geometry(n);
  if (!shape) return [];
  const paints = visiblePaints(n.fills);
  if (shape.tag !== "g") return paints.flatMap((p, i) => paintShape(p, n, `${uid}-f${i}`, "fill", shape, shape));
  // Several regions: each paint is drawn once, clipped to their union (overlaps aren't painted twice).
  const cid = svgId("rc", uid);
  const area = bigRect();
  return [el("defs", {}, [el("clipPath", { id: cid }, clipShapes(shape))]), el("g", { "clip-path": `url(#${cid})` }, paints.flatMap((p, i) => paintShape(p, n, `${uid}-f${i}`, "fill", area, area)))];
}

/** SVG stroke attributes for a layer's stroke style (dashes, join, cap). */
function styleAttrs(n: Node): SvgEl["attrs"] {
  const st = n.strokeStyle;
  return {
    "stroke-dasharray": st?.dashes.length ? st.dashes.map(r3).join(" ") : undefined,
    "stroke-linejoin": st && st.join !== "miter" ? st.join : undefined,
    "stroke-linecap": st && st.cap !== "none" ? st.cap : undefined,
  };
}

/** Strokes of a closed shape or line: inside by default like Figma, or centered / outside (lines: centered, with arrowheads). */
/** A radius per corner (top-left, top-right, bottom-right, bottom-left), each [horizontal, vertical]. */
type Radii = [[number, number], [number, number], [number, number], [number, number]];

/** A rounded rect with a radius per corner (both 0, or both positive). */
interface RingRect {
  x: number;
  y: number;
  w: number;
  h: number;
  radii: Radii;
}

/**
 * The area per-side strokes paint: inside `outer`, outside `inner` (null when they fill the shape).
 * Mirrors `vangogh_schema::stroke_ring` (crates/vangogh-schema/src/shapes.rs) — same numbers in tests.
 */
export function strokeRing(size: { w: number; h: number }, radius: number, wt: StrokeWeights, align: StrokeAlign): { outer: RingRect; inner: RingRect | null } {
  const r = Math.min(Math.max(radius, 0), size.w / 2, size.h / 2);
  const sides: [number, number, number, number] = [wt.top, wt.right, wt.bottom, wt.left];
  const zero: [number, number, number, number] = [0, 0, 0, 0];
  const [outer, inner] =
    align === "inside" ? [zero, sides] : align === "outside" ? [sides.map((v) => 0 - v) as typeof sides, zero] : [sides.map((v) => (0 - v) / 2) as typeof sides, sides.map((v) => v / 2) as typeof sides];
  const rect = ([t, rt, b, l]: [number, number, number, number]): RingRect => {
    const w = size.w - l - rt;
    const h = size.h - t - b;
    // CSS borders: each way, the radius less the side the edge moves in by (more when it moves
    // out); worn to 0 either way, the corner is square.
    const corner = (sideX: number, sideY: number): [number, number] => {
      const rx = Math.min(Math.max(r - sideX, 0), Math.max(w, 0) / 2);
      const ry = Math.min(Math.max(r - sideY, 0), Math.max(h, 0) / 2);
      return r === 0 || rx === 0 || ry === 0 ? [0, 0] : [rx, ry];
    };
    const radii: Radii = [corner(l, t), corner(rt, t), corner(rt, b), corner(l, b)];
    return { x: l, y: t, w, h, radii };
  };
  const i = rect(inner);
  return { outer: rect(outer), inner: i.w > 0 && i.h > 0 ? i : null };
}

/** SVG path data of a per-corner rounded rect (clockwise from the top-left corner's end). */
export function ringRectD({ x, y, w, h, radii: [[tlx, tly], [trx, try_], [brx, bry], [blx, bly]] }: RingRect): string {
  const n = (v: number) => Math.round(v * 1000) / 1000;
  return [
    `M${n(x + tlx)} ${n(y)}`,
    `H${n(x + w - trx)}`,
    trx ? `A${n(trx)} ${n(try_)} 0 0 1 ${n(x + w)} ${n(y + try_)}` : "",
    `V${n(y + h - bry)}`,
    brx ? `A${n(brx)} ${n(bry)} 0 0 1 ${n(x + w - brx)} ${n(y + h)}` : "",
    `H${n(x + blx)}`,
    blx ? `A${n(blx)} ${n(bly)} 0 0 1 ${n(x)} ${n(y + h - bly)}` : "",
    `V${n(y + tly)}`,
    tlx ? `A${n(tlx)} ${n(tly)} 0 0 1 ${n(x + tlx)} ${n(y)}` : "",
    "Z",
  ].join("");
}

/** A layer's capped ends (Rust `end_caps`): a line's two ends, or a vector's open ends. */
type CapNode = Pick<Node, "kind" | "line" | "size" | "strokeWeight" | "vector">;

function layerCaps(n: CapNode): { pos: { x: number; y: number }; dir: { x: number; y: number }; cap: LineCap }[] {
  if (n.kind === "line") {
    const c = n.line;
    return [
      { pos: { x: 0, y: 0 }, dir: { x: -1, y: 0 }, cap: c?.startCap ?? "none" },
      { pos: { x: n.size.w, y: 0 }, dir: { x: 1, y: 0 }, cap: c?.endCap ?? "none" },
    ].filter((e) => e.cap !== "none");
  }
  return n.kind === "vector" ? endCaps(drawnNetwork(n)) : [];
}

/** Cap shapes placed at a layer's ends: filled ones, and stroked line arrows. */
function capEls(n: Node, sw: number): SvgEl[] {
  return layerCaps(n).flatMap(({ pos, dir, cap }) => {
    const c = capPath(cap, n.strokeWeight);
    if (!c) return [];
    const d = toSvgD(placeEls(c.els, pos, dir));
    return [c.filled ? el("path", { d, "data-cap": "fill" }) : el("path", { d, fill: "none", "stroke-width": sw, "stroke-linecap": "round", "stroke-linejoin": "round" })];
  });
}

/** Paint cap shapes: filled caps take the stroke paint as their fill. */
function paintCaps(p: Paint, n: Node, uid: string, caps: SvgEl[]): SvgEl[] {
  return caps.flatMap((c, j) => {
    const filled = c.attrs["data-cap"] === "fill";
    const shape = filled ? { ...c, attrs: { ...c.attrs, "data-cap": undefined } } : c;
    return paintShape(p, n, `${uid}-c${j}`, filled ? "fill" : "stroke", shape, filled ? shape : null);
  });
}

/**
 * Dashed per-side strokes (P3.7a; Rust `side_dash_lines`): each side's centre line inside the
 * ring's outer rect, across its full extent, with that side's weight. Sides of weight 0 are left out.
 */
export function sideDashLines(outer: RingRect, w: StrokeWeights): { from: { x: number; y: number }; to: { x: number; y: number }; weight: number }[] {
  const x0 = outer.x;
  const y0 = outer.y;
  const x1 = outer.x + outer.w;
  const y1 = outer.y + outer.h;
  return [
    { from: { x: x0, y: y0 + w.top / 2 }, to: { x: x1, y: y0 + w.top / 2 }, weight: w.top },
    { from: { x: x1 - w.right / 2, y: y0 }, to: { x: x1 - w.right / 2, y: y1 }, weight: w.right },
    { from: { x: x1, y: y1 - w.bottom / 2 }, to: { x: x0, y: y1 - w.bottom / 2 }, weight: w.bottom },
    { from: { x: x0 + w.left / 2, y: y1 }, to: { x: x0 + w.left / 2, y: y0 }, weight: w.left },
  ].filter((l) => l.weight > 0);
}

export function strokeEls(n: Node, uid: string): SvgEl[] {
  const paints = visiblePaints(n.strokes);
  if (!paints.length) return [];
  const style = styleAttrs(n);
  if (n.kind === "line") {
    const w = n.size.w;
    const sw = Math.max(n.strokeWeight, 0.01);
    const caps = n.line;
    const round = caps?.startCap === "arrow" || caps?.endCap === "arrow";
    const heads = capEls(n, sw);
    return paints.flatMap((p, i) => {
      const line = el("line", { x1: 0, y1: 0, x2: w, y2: 0, "stroke-width": sw, ...style, "stroke-linecap": round ? "round" : (style["stroke-linecap"] ?? "butt"), fill: "none" });
      // Caps go past the line's box, so gradients use the line's own axis.
      const axis = { ...n, size: { w, h: Math.max(1, sw) } };
      return [...paintShape(p, axis, `${uid}-s${i}-0`, "stroke", line, null), ...paintCaps(p, axis, `${uid}-s${i}`, heads)];
    });
  }
  if (n.strokeWeight <= 0) return [];
  const align = strokeAlignOf(n);
  const weights = n.strokeStyle?.weights;
  if (weights && (n.kind === "rectangle" || frameLike(n))) {
    // Per-side weights: the stroke paints fill the ring between two rounded rects.
    const { outer, inner } = strokeRing(n.size, n.cornerRadius, weights, align);
    const ring = el("path", { d: ringRectD(outer) + (inner ? ringRectD(inner) : ""), "fill-rule": "evenodd" });
    const dashes = n.strokeStyle?.dashes ?? [];
    if (!dashes.length) return paints.flatMap((p, i) => paintShape(p, n, `${uid}-s${i}`, "fill", ring, null));
    // Dashed: each side dashed along its centre line, kept inside the ring (a mask, so overlapping
    // dashes at the corners don't paint twice).
    const mid = svgId("sd", uid);
    const lines = sideDashLines(outer, weights).map((l) =>
      el("line", { x1: r3(l.from.x), y1: r3(l.from.y), x2: r3(l.to.x), y2: r3(l.to.y), stroke: "#fff", "stroke-width": r3(l.weight), "stroke-dasharray": dashes.map(r3).join(" ") }),
    );
    const rid = svgId("sr", uid);
    const mask = el("mask", { id: mid, maskUnits: "userSpaceOnUse", x: -BIG, y: -BIG, width: BIG * 2, height: BIG * 2 }, [el("g", { "clip-path": `url(#${rid})` }, lines)]);
    return [el("defs", {}, [el("clipPath", { id: rid }, [{ ...ring, attrs: { ...ring.attrs, "clip-rule": "evenodd" } }]), mask]), el("g", { mask: `url(#${mid})` }, paints.flatMap((p, i) => paintShape(p, n, `${uid}-s${i}`, "fill", ring, null)))];
  }
  const fillShape = geometry(n);
  // Vectors stroke along their segments (open paths too); the fill area clips inside/outside strokes.
  const shape = n.kind === "vector" ? el("path", { d: strokeD(drawnNetwork(n)) }) : fillShape;
  if (!shape) return [];
  const heads = n.kind === "vector" ? capEls(n, n.strokeWeight) : [];
  const capped = paints.flatMap((p, i) => paintCaps(p, n, `${uid}-s${i}`, heads));
  return [...alignedStroke(n, uid, shape, fillShape), ...capped];
}

/**
 * Strokes along `shape`, aligned to the area `fillShape` (Skia's way, vangogh-render `stroke_shape`):
 * centered as is; inside = a double-width stroke clipped to the area; outside = the same, masked
 * to everything but the area.
 */
function alignedStroke(n: Node, uid: string, shape: SvgEl, fillShape: SvgEl | null): SvgEl[] {
  const paints = visiblePaints(n.strokes);
  const style = styleAttrs(n);
  const align = strokeAlignOf(n);
  const stroke = (sw: number) =>
    paints.flatMap((p, i) => paintShape(p, n, `${uid}-s${i}`, "stroke", { ...shape, attrs: { ...shape.attrs, fill: "none", "stroke-width": sw, ...style } }, null));
  if (align === "center" || !fillShape) return stroke(n.strokeWeight);
  // Like Skia (vangogh-render `draw_strokes`): inside = a double-width stroke clipped to the shape;
  // outside = the same, masked to everything but the shape.
  const mid = svgId(align === "inside" ? "sc" : "sm", uid);
  const def =
    align === "inside"
      ? el("clipPath", { id: mid }, clipShapes(fillShape))
      : el("mask", { id: mid, maskUnits: "userSpaceOnUse", x: -1e4, y: -1e4, width: 2e4, height: 2e4 }, [
          el("rect", { x: -1e4, y: -1e4, width: 2e4, height: 2e4, fill: "#fff" }),
          { ...fillShape, attrs: { ...fillShape.attrs, fill: "#000" } },
        ]);
  return [el("defs", {}, [def]), el("g", align === "inside" ? { "clip-path": `url(#${mid})` } : { mask: `url(#${mid})` }, stroke(n.strokeWeight * 2))];
}

const esc = (s: string) => s.replace(/&/g, "&amp;").replace(/"/g, "&quot;").replace(/</g, "&lt;");

/** Markup for element specs (export). */
export function elsToMarkup(els: readonly (SvgEl | string)[]): string {
  return els
    .map((e) => {
      if (typeof e === "string") return esc(e);
      const attrs = Object.entries(e.attrs)
        .filter(([, v]) => v !== undefined)
        .map(([k, v]) => ` ${k}="${esc(String(v))}"`)
        .join("");
      return e.children?.length ? `<${e.tag}${attrs}>${elsToMarkup(e.children)}</${e.tag}>` : `<${e.tag}${attrs}/>`;
    })
    .join("");
}


/** Where boolean groups read their children from (the scene, with previews applied). */
export interface NodeSource {
  get(id: NodeId): Node | undefined;
  children(id: NodeId): readonly NodeId[];
}


/**
 * A boolean child's area in the group's coordinates, filled white (the mask's "inside"; the fill
 * is on the outer element, so a caller can recolor it). Null when it has none — hidden, a line,
 * or an empty nested group — like Rust's `child_outline`.
 */
function areaEl(src: NodeSource, id: NodeId, uid: string): SvgEl | null {
  const n = src.get(id);
  if (!n || !n.visible || n.kind === "line") return null;
  const transform = transformAttr(n.transform);
  if (n.kind === "booleanOp") {
    const m = booleanMask(src, n, `${uid}-${id}`);
    if (!m) return null;
    return el("g", { transform, fill: "#fff" }, [el("defs", {}, [m.mask]), el("g", { mask: `url(#${m.id})` }, [bigRect()])]);
  }
  const g = geometry(n);
  return g ? { ...g, attrs: { ...g.attrs, fill: "#fff", transform } } : null;
}

const withAttrs = (e: SvgEl, attrs: SvgEl["attrs"]): SvgEl => ({ ...e, attrs: { ...e.attrs, ...attrs } });

/**
 * The SVG mask of a boolean group's combined area, over the children that have an area (Rust's
 * `booleans::outline`): union = all white; subtract = the first of them white, the others black;
 * exclude = white with difference blending (odd overlaps stay white); intersect = each one masked
 * by the previous ones. Null when no child has an area.
 */
export function booleanMask(src: NodeSource, n: Node, uid: string): { id: string; mask: SvgEl } | null {
  const areas = src.children(n.id).flatMap((k) => areaEl(src, k, uid) ?? []);
  if (!areas.length) return null;
  const op = n.boolean?.op ?? "union";
  const id = svgId("bm", uid);
  const mask = (mid: string, content: SvgEl[]) => el("mask", { id: mid, maskUnits: "userSpaceOnUse", x: -BIG, y: -BIG, width: BIG * 2, height: BIG * 2 }, content);
  switch (op) {
    case "subtract":
      return { id, mask: mask(id, areas.map((a, i) => (i === 0 ? a : withAttrs(a, { fill: "#000" })))) };
    case "exclude":
      return { id, mask: mask(id, [bigRect({ fill: "#000" }), ...areas.map((a) => withAttrs(a, { style: "mix-blend-mode:difference" }))]) };
    case "intersect": {
      // m0 = area 0; m_i = area i shown only inside m_{i-1}.
      let prev = mask(areas.length === 1 ? id : `${id}-0`, [areas[0]!]);
      areas.slice(1).forEach((a, j) => {
        const mid = j === areas.length - 2 ? id : `${id}-${j + 1}`;
        prev = mask(mid, [el("defs", {}, [prev]), el("g", { mask: `url(#${prev.attrs.id})` }, [a])]);
      });
      return { id, mask: prev };
    }
    default:
      return { id, mask: mask(id, areas) };
  }
}

/** A shape's closed outline as paths with their fill rules (no lines, groups or text). */
function outlineEls(n: Node): { rule: WindingRule; els: PathEl[] }[] {
  const { w, h } = n.size;
  const nonzero = (els: PathEl[] | null) => (els ? [{ rule: "nonzero" as const, els }] : []);
  switch (svgKind(n)) {
    case "rectangle":
    case "frame": {
      const r = clampRadius(n);
      return nonzero(smoothedRect(n) ?? parseSvgPath(ringRectD({ x: 0, y: 0, w: Math.max(0, w), h: Math.max(0, h), radii: [[r, r], [r, r], [r, r], [r, r]] })));
    }
    case "ellipse":
      return nonzero(ellipseArc(n) ?? parseSvgPath(`M0 ${h / 2} A${w / 2} ${h / 2} 0 1 0 ${w} ${h / 2} A${w / 2} ${h / 2} 0 1 0 0 ${h / 2} Z`));
    case "polygon":
    case "star": {
      const pts = polygonPoints(n);
      return nonzero([{ t: "M", p: pts[0]! }, ...pts.slice(1).map((p): PathEl => ({ t: "L", p })), { t: "Z" }]);
    }
    case "vector": {
      const net = drawnNetwork(n);
      return fillPaths(net).filter((_, i) => !net.regions[i] || !regionUnfilled(net.regions[i]!));
    }
    default:
      return [];
  }
}

/** A shape's filled outline as one path (`d`) and whether it fills even-odd (the drop-shadow cutout); null without one. */
export function shapeD(n: Node): { d: string; evenodd: boolean } | null {
  const parts = outlineEls(n);
  if (!parts.length) return null;
  return { d: toSvgD(parts.flatMap((p) => p.els)), evenodd: parts.some((p) => p.rule === "evenodd") };
}

const ringArea = (r: PcRing) => r.reduce((a, p, i) => a + p[0] * r[(i + 1) % r.length]![1] - r[(i + 1) % r.length]![0] * p[1], 0) / 2;

/** Polygons (flattened curves) covering a path under its fill rule: even-odd as an xor of its rings; nonzero as a union, or an xor when rings wind both ways (holes). */
function pathPolys({ rule, els }: { rule: WindingRule; els: PathEl[] }, t: Affine, pc: Clipper): MultiPolygon {
  const rings: PcRing[] = pathPolylines(els, 16)
    .filter((l) => l.length >= 3)
    .map((l) => l.map((p): Pair => [t.a * p.x + t.c * p.y + t.e, t.b * p.x + t.d * p.y + t.f]));
  if (!rings.length) return [];
  const polys: PcPolygon[] = rings.map((r) => [r]);
  const mixed = rings.some((r) => ringArea(r) > 0) && rings.some((r) => ringArea(r) < 0);
  return rule === "evenodd" || mixed ? pc.xor(polys[0]!, ...polys.slice(1)) : pc.union(polys[0]!, ...polys.slice(1));
}

/** A layer's area in its parent's coordinates (Rust `child_outline`): a boolean group's combined result. */
function areaPolys(src: NodeSource, id: NodeId, pc: Clipper): MultiPolygon | null {
  const n = src.get(id);
  if (!n || !n.visible || n.kind === "line") return null;
  if (n.kind === "booleanOp") {
    const own = booleanPolys(src, n, pc);
    if (!own) return null;
    const t = n.transform;
    return own.map((poly) => poly.map((ring) => ring.map(([x, y]): Pair => [t.a * x + t.c * y + t.e, t.b * x + t.d * y + t.f])));
  }
  const parts = outlineEls(n).map((o) => pathPolys(o, n.transform, pc));
  if (!parts.length) return null;
  return parts.length === 1 ? parts[0]! : pc.union(parts[0]!, ...parts.slice(1));
}

/** A boolean group's combined area (Rust `booleans::outline`), in its own coordinates; null without operands. */
function booleanPolys(src: NodeSource, n: Node, pc: Clipper): MultiPolygon | null {
  const areas = src.children(n.id).flatMap((k): MultiPolygon[] => {
    const a = areaPolys(src, k, pc);
    return a ? [a] : [];
  });
  if (!areas.length) return null;
  const [first, ...rest] = areas as [MultiPolygon, ...MultiPolygon[]];
  switch (n.boolean?.op ?? "union") {
    case "subtract":
      return rest.length ? pc.difference(first, ...rest) : first;
    case "intersect":
      return rest.length ? pc.intersection(first, ...rest) : first;
    case "exclude":
      return rest.length ? pc.xor(first, ...rest) : first;
    default:
      return rest.length ? pc.union(first, ...rest) : first;
  }
}

/**
 * A boolean group's strokes along its combined outline (P3.2a; Skia strokes the path-op result).
 * The outline comes from polygon clipping of the operands' flattened outlines (16 steps per curve);
 * nothing until the clipper has loaded (`loadClipper`).
 */
export function booleanStrokeEls(src: NodeSource, n: Node, uid: string): SvgEl[] {
  if (n.strokeWeight <= 0 || !visiblePaints(n.strokes).length) return [];
  if (!polygonClipping) {
    // The export loads it first (`loadClipper`).
    return [];
  }
  const polys = booleanPolys(src, n, polygonClipping);
  if (!polys?.length) return [];
  const d = polys
    // Rings repeat their first point at the end; Z closes them instead.
    .flatMap((poly) => poly.map((ring) => `M${ring.slice(0, -1).map(([x, y]) => `${r3(x)} ${r3(y)}`).join(" L")} Z`))
    .join(" ");
  const shape = el("path", { d, "fill-rule": "evenodd", "clip-rule": "evenodd" });
  return alignedStroke(n, `${uid}-b`, shape, shape);
}

/** A boolean group's fills: its paints over everything, shown through the combined area's mask. */
export function booleanFillEls(src: NodeSource, n: Node, uid: string): SvgEl[] {
  const m = booleanMask(src, n, uid);
  if (!m) return [];
  const area = bigRect();
  const paints = visiblePaints(n.fills).flatMap((p, i) => paintShape(p, n, `${uid}-f${i}`, "fill", area, area));
  return [el("defs", {}, [m.mask]), el("g", { mask: `url(#${m.id})` }, paints)];
}
