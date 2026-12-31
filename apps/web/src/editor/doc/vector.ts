import { multiply, type Affine, type LineCap, type Node, type VectorNetwork, type VectorRegion, type VectorSegment, type WindingRule } from "@vangogh/engine";
import type { Point } from "./geometry";
import { cubicBounds, distToSegment, insidePolylines, pathPolylines, parseSvgPath, pointsBounds, toSvgD, unionBox, type Box, type Cubic, type PathEl } from "./vectorPath";
import { polygonPoints } from "./polygon";
import { ellipseArcPath, smoothRectPath } from "./shapePaths";

export { distToSegment, insidePolylines, pathPolylines } from "./vectorPath";

/*
 * Vector networks (P3.1) on the client: the same derivations as `vangogh_schema::vector` (chains for
 * strokes, regions for fills, tight bounds, the stretch-to-box rule) plus hit testing. A vector's
 * network is drawn stretched from its bounds onto the layer's box, so resizing by any route works.
 */

export const EMPTY_NETWORK: VectorNetwork = { vertices: [], segments: [], regions: [] };

const isZero = (p: Point) => p.x === 0 && p.y === 0;
export const isStraight = (s: VectorSegment) => isZero(s.tangentStart) && isZero(s.tangentEnd);

/** Segment `i` as a cubic from its start vertex (straight ones with controls at the thirds, so `t` runs evenly along them). */
export function segmentCubic(net: VectorNetwork, i: number): Cubic {
  const s = net.segments[i]!;
  const a = net.vertices[s.start]!;
  const b = net.vertices[s.end]!;
  if (isStraight(s)) {
    const dx = (b.x - a.x) / 3;
    const dy = (b.y - a.y) / 3;
    return { p0: { x: a.x, y: a.y }, p1: { x: a.x + dx, y: a.y + dy }, p2: { x: b.x - dx, y: b.y - dy }, p3: { x: b.x, y: b.y } };
  }
  return {
    p0: { x: a.x, y: a.y },
    p1: { x: a.x + s.tangentStart.x, y: a.y + s.tangentStart.y },
    p2: { x: b.x + s.tangentEnd.x, y: b.y + s.tangentEnd.y },
    p3: { x: b.x, y: b.y },
  };
}

/** Path element for walking segment `i` away from vertex `from`, and the vertex it reaches. */
function traverse(net: VectorNetwork, i: number, from: number): [PathEl, number] {
  const s = net.segments[i]!;
  const forward = s.start === from;
  const to = forward ? s.end : s.start;
  const tFrom = forward ? s.tangentStart : s.tangentEnd;
  const tTo = forward ? s.tangentEnd : s.tangentStart;
  const a = net.vertices[from]!;
  const b = net.vertices[to]!;
  const p = { x: b.x, y: b.y };
  if (isZero(tFrom) && isZero(tTo)) return [{ t: "L", p }, to];
  return [{ t: "C", c1: { x: a.x + tFrom.x, y: a.y + tFrom.y }, c2: { x: b.x + tTo.x, y: b.y + tTo.y }, p }, to];
}

function closeSubpath(out: PathEl[]) {
  if (out[out.length - 1]?.t === "L") out.pop();
  out.push({ t: "Z" });
}

/** Segments touching each vertex. */
export function adjacency(net: VectorNetwork): number[][] {
  const adj: number[][] = net.vertices.map(() => []);
  net.segments.forEach((s, i) => {
    adj[s.start]?.push(i);
    adj[s.end]?.push(i);
  });
  return adj;
}

/** Strokes: chains between end points/junctions, then closed cycles (Rust `stroke_path`). */
export function strokePath(net: VectorNetwork): PathEl[] {
  const adj = adjacency(net);
  const used = net.segments.map(() => false);
  const out: PathEl[] = [];
  const walk = (from: number, first: number) => {
    const v = net.vertices[from]!;
    out.push({ t: "M", p: { x: v.x, y: v.y } });
    let cur = from;
    let s = first;
    for (;;) {
      used[s] = true;
      const [el, to] = traverse(net, s, cur);
      out.push(el);
      cur = to;
      if (adj[cur]!.length !== 2) break;
      const next = adj[cur]!.find((k) => !used[k]);
      if (next === undefined) {
        if (cur === from) closeSubpath(out);
        break;
      }
      s = next;
    }
  };
  adj.forEach((segs, v) => {
    if (segs.length === 2) return;
    for (const s of segs) if (!used[s]) walk(v, s);
  });
  net.segments.forEach((s, i) => {
    if (!used[i]) walk(s.start, i);
  });
  return out;
}

/** The vertex a closed loop of segments starts at, or null if it isn't closed. */
export function loopStart(net: VectorNetwork, loop: readonly number[]): number | null {
  if (loop.length < 2) return null;
  const s0 = net.segments[loop[0]!];
  const s1 = net.segments[loop[1]!];
  if (!s0 || !s1) return null;
  const start = s0.end === s1.start || s0.end === s1.end ? s0.start : s0.end;
  let cur = start;
  for (const i of loop) {
    const s = net.segments[i];
    if (!s) return null;
    if (s.start === cur) cur = s.end;
    else if (s.end === cur) cur = s.start;
    else return null;
  }
  return cur === start ? start : null;
}

/** Fills: one path per region; without regions, every chain (implicitly closed). */
export function fillPaths(net: VectorNetwork): { rule: WindingRule; els: PathEl[] }[] {
  if (!net.regions.length) {
    const els = strokePath(net);
    return els.length ? [{ rule: "nonzero", els }] : [];
  }
  return net.regions.map((r) => {
    const els: PathEl[] = [];
    for (const loop of r.loops) {
      const start = loopStart(net, loop);
      if (start === null) continue;
      const v = net.vertices[start]!;
      els.push({ t: "M", p: { x: v.x, y: v.y } });
      let cur = start;
      for (const i of loop) {
        const [el, to] = traverse(net, i, cur);
        els.push(el);
        cur = to;
      }
      closeSubpath(els);
    }
    return { rule: r.windingRule, els };
  });
}

/** Tight bounds of the drawn geometry (null for an empty network). */
export function networkBounds(net: VectorNetwork): Box | null {
  let b = pointsBounds(net.vertices);
  if (!b) return null;
  net.segments.forEach((s, i) => {
    if (!isStraight(s)) b = unionBox(b!, cubicBounds(segmentCubic(net, i)));
  });
  return b;
}

/** Map every point by (sx, sy, tx, ty): p → (p·s + t); handles scale only. */
function mapNetwork(net: VectorNetwork, sx: number, sy: number, tx: number, ty: number): VectorNetwork {
  return {
    vertices: net.vertices.map((v) => ({ ...v, x: v.x * sx + tx, y: v.y * sy + ty })),
    segments: net.segments.map((s) => ({
      ...s,
      tangentStart: { x: s.tangentStart.x * sx, y: s.tangentStart.y * sy },
      tangentEnd: { x: s.tangentEnd.x * sx, y: s.tangentEnd.y * sy },
    })),
    regions: net.regions,
  };
}

/** The network as drawn in a box of `size`: its bounds stretched onto (0,0)–size (flat axes keep scale 1). */
export function fittedNetwork(net: VectorNetwork, size: { w: number; h: number }): VectorNetwork {
  const b = networkBounds(net);
  if (!b) return net;
  const sx = b.w > 1e-9 ? size.w / b.w : 1;
  const sy = b.h > 1e-9 ? size.h / b.h : 1;
  if (Math.abs(sx - 1) < 1e-12 && Math.abs(sy - 1) < 1e-12 && Math.abs(b.x) < 1e-12 && Math.abs(b.y) < 1e-12) return net;
  return mapNetwork(net, sx, sy, -b.x * sx, -b.y * sy);
}

/** The network with every point mapped by `t` (handles by its linear part). */
export function transformNetwork(net: VectorNetwork, t: Affine): VectorNetwork {
  return {
    vertices: net.vertices.map((v) => ({ ...v, x: t.a * v.x + t.c * v.y + t.e, y: t.b * v.x + t.d * v.y + t.f })),
    segments: net.segments.map((s) => ({
      ...s,
      tangentStart: { x: t.a * s.tangentStart.x + t.c * s.tangentStart.y, y: t.b * s.tangentStart.x + t.d * s.tangentStart.y },
      tangentEnd: { x: t.a * s.tangentEnd.x + t.c * s.tangentEnd.y, y: t.b * s.tangentEnd.x + t.d * s.tangentEnd.y },
    })),
    regions: net.regions,
  };
}

/** The network shifted so its bounds start at (0, 0), and those bounds (Rust `normalized`). */
export function normalizeNetwork(net: VectorNetwork): { net: VectorNetwork; box: Box } {
  const box = networkBounds(net) ?? { x: 0, y: 0, w: 0, h: 0 };
  return { net: box.x === 0 && box.y === 0 ? net : mapNetwork(net, 1, 1, -box.x, -box.y), box };
}

/**
 * What `vector.setNetwork` will make of vector `n` given `net` in its local pixels: the preview
 * override that matches the committed result exactly (so the canvas doesn't jump on ack).
 */
export function networkOverride(n: Pick<Node, "transform"> & Partial<Pick<Node, "kind">>, net: VectorNetwork): Pick<Node, "vector" | "size" | "transform"> & Partial<Pick<Node, "kind">> {
  const { net: norm, box } = normalizeNetwork(net);
  const out = { vector: norm, size: { w: box.w, h: box.h }, transform: multiply(n.transform, { a: 1, b: 0, c: 0, d: 1, e: box.x, f: box.y }) };
  // A shape being edited previews as the vector it becomes.
  return n.kind && n.kind !== "vector" ? { ...out, kind: "vector" } : out;
}

/** Whether two networks are the same to a millionth of a pixel (an edit that ends where it started commits nothing). */
export function sameNetwork(a: VectorNetwork, b: VectorNetwork): boolean {
  const key = (n: VectorNetwork) => JSON.stringify(n, (_, v: unknown) => (typeof v === "number" ? Math.round(v * 1e6) / 1e6 : v));
  return a === b || key(a) === key(b);
}

/** The vector layer's network in its local pixels. */
function nodeNetwork(n: Pick<Node, "vector" | "size">): VectorNetwork {
  return n.vector ? fittedNetwork(n.vector, n.size) : EMPTY_NETWORK;
}

/** Layers whose points vector edit mode edits: vectors, and shapes (they become vectors on the first edit; P3.1d). */
export const POINT_EDITABLE: ReadonlySet<string> = new Set(["vector", "rectangle", "ellipse", "polygon", "star"]);

/**
 * A shape's geometry as an editable network in its local pixels (Rust `shape_network`): a
 * rectangle's four corners keep its radius as per-point radii (smoothed corners become curves),
 * an ellipse is four mirrored curves (or its pie/ring), polygons and stars their corners.
 */
export function shapeNetwork(n: Node): VectorNetwork {
  const { w, h } = n.size;
  switch (n.kind) {
    case "vector":
      return nodeNetwork(n);
    case "rectangle": {
      const smooth = smoothRectPath(n.size, n.cornerRadius, n.cornerSmoothing ?? 0);
      if (smooth) return networkFromPath(smooth);
      const net = networkFromPath(parseSvgPath(`M0 0 L${w} 0 L${w} ${h} L0 ${h} Z`));
      const r = Math.min(Math.max(n.cornerRadius, 0), Math.min(w, h) / 2);
      return r > 0 ? { ...net, vertices: net.vertices.map((v) => ({ ...v, cornerRadius: r })) } : net;
    }
    case "ellipse": {
      const arc = n.arc ? ellipseArcPath(n.size, n.arc) : null;
      if (arc) return networkFromPath(arc);
      const k = 0.5522847498307934;
      const [rx, ry] = [w / 2, h / 2];
      const net = networkFromPath(
        parseSvgPath(`M${rx} 0 C${rx + rx * k} 0 ${w} ${ry - ry * k} ${w} ${ry} C${w} ${ry + ry * k} ${rx + rx * k} ${h} ${rx} ${h} C${rx - rx * k} ${h} 0 ${ry + ry * k} 0 ${ry} C0 ${ry - ry * k} ${rx - rx * k} 0 ${rx} 0 Z`),
      );
      return { ...net, vertices: net.vertices.map((v) => ({ ...v, mirror: "angleAndLength" as const })) };
    }
    case "polygon":
    case "star": {
      const pts = polygonPoints(n);
      return networkFromPath([{ t: "M", p: pts[0]! }, ...pts.slice(1).map((p): PathEl => ({ t: "L", p })), { t: "Z" }]);
    }
    default:
      return EMPTY_NETWORK;
  }
}

/** The vector layer's network as drawn: fitted, with its per-point corner radii (Rust `drawn`). */
export function drawnNetwork(n: Pick<Node, "vector" | "size">): VectorNetwork {
  return roundedNetwork(nodeNetwork(n));
}

/**
 * Each rounded corner made an arc (Figma's per-point radius; Rust `VectorNetwork::rounded`): a
 * point with a radius between exactly two straight segments moves back along the first and gains
 * a twin along the second, joined by one cubic; at most half of each segment is used.
 */
export function roundedNetwork(net: VectorNetwork): VectorNetwork {
  if (!net.vertices.some((v) => (v.cornerRadius ?? 0) > 0)) return net;
  const adj = adjacency(net);
  type Corner = { v: number; s1: number; s2: number; p1: Point; p2: Point; t1: Point; t2: Point };
  const corners: Corner[] = [];
  net.vertices.forEach((vx, v) => {
    const r = vx.cornerRadius ?? 0;
    const segs = adj[v]!;
    if (r <= 0 || segs.length !== 2) return;
    const [s1, s2] = segs as [number, number];
    if (!isStraight(net.segments[s1]!) || !isStraight(net.segments[s2]!)) return;
    const other = (s: number) => {
      const g = net.segments[s]!;
      return net.vertices[g.start === v ? g.end : g.start]!;
    };
    const a = { x: other(s1).x - vx.x, y: other(s1).y - vx.y };
    const b = { x: other(s2).x - vx.x, y: other(s2).y - vx.y };
    const la = Math.hypot(a.x, a.y);
    const lb = Math.hypot(b.x, b.y);
    if (la < 1e-9 || lb < 1e-9) return;
    const da = { x: a.x * (1 / la), y: a.y * (1 / la) };
    const db = { x: b.x * (1 / lb), y: b.y * (1 / lb) };
    const phi = Math.acos(Math.min(1, Math.max(-1, da.x * db.x + da.y * db.y)));
    if (!(phi >= 1e-6 && phi < Math.PI - 1e-6)) return;
    const half = Math.tan(phi / 2);
    const t = Math.min(r / half, la / 2, lb / 2);
    const k = (4 / 3) * Math.tan((Math.PI - phi) / 4) * t * half;
    corners.push({
      v, s1, s2,
      p1: { x: vx.x + da.x * t, y: vx.y + da.y * t },
      p2: { x: vx.x + db.x * t, y: vx.y + db.y * t },
      t1: { x: da.x * -k, y: da.y * -k },
      t2: { x: db.x * -k, y: db.y * -k },
    });
  });
  if (!corners.length) return net;
  const vertices = net.vertices.slice();
  const segments = net.segments.slice();
  const regions = net.regions.map((r) => ({ ...r, loops: r.loops.map((l) => l.slice()) }));
  for (const { v, s1, s2, p1, p2, t1, t2 } of corners) {
    const twin = vertices.length;
    vertices[v] = { ...vertices[v]!, x: p1.x, y: p1.y, cornerRadius: undefined };
    vertices.push({ x: p2.x, y: p2.y });
    const g = { ...segments[s2]! };
    if (g.start === v) g.start = twin;
    else g.end = twin;
    segments[s2] = g;
    const arc = segments.length;
    segments.push({ start: v, end: twin, tangentStart: t1, tangentEnd: t2 });
    for (const lp of regions.flatMap((r) => r.loops)) {
      const n = lp.length;
      for (let i = 0; i < n; i++) {
        const x = lp[i]!;
        const y = lp[(i + 1) % n]!;
        if ((x === s1 && y === s2) || (x === s2 && y === s1)) {
          lp.splice(i + 1, 0, arc);
          break;
        }
      }
    }
  }
  return { vertices, segments, regions };
}

/** The capped open ends: where each is, the unit direction the path leaves in, and its cap (Rust `end_caps`). */
export function endCaps(net: VectorNetwork): { pos: Point; dir: Point; cap: LineCap }[] {
  const adj = adjacency(net);
  const out: { pos: Point; dir: Point; cap: LineCap }[] = [];
  net.vertices.forEach((vx, v) => {
    const cap = vx.cap;
    if (!cap || cap === "none" || adj[v]!.length !== 1) return;
    const s = net.segments[adj[v]![0]!]!;
    const [handle, far, farHandle] = s.start === v ? [s.tangentStart, s.end, s.tangentEnd] : [s.tangentEnd, s.start, s.tangentStart];
    const fv = net.vertices[far]!;
    const inward = isZero(handle) ? { x: fv.x + farHandle.x - vx.x, y: fv.y + farHandle.y - vx.y } : handle;
    const len = Math.hypot(inward.x, inward.y);
    if (len < 1e-12) return;
    out.push({ pos: { x: vx.x, y: vx.y }, dir: { x: -inward.x / len, y: -inward.y / len }, cap });
  });
  return out;
}

/** Whether a region paints nothing (the paint bucket emptied it). */
export const regionUnfilled = (r: VectorRegion): boolean => !!r.fills && r.fills.every((p) => !p.visible);

export const strokeD = (net: VectorNetwork) => toSvgD(strokePath(net));

/** Shortest distance from `p` to the network's strokes. */
export function distanceToNetwork(net: VectorNetwork, p: Point): number {
  let best = Infinity;
  for (const line of pathPolylines(strokePath(net))) {
    for (let i = 1; i < line.length; i++) best = Math.min(best, distToSegment(p, line[i - 1]!, line[i]!));
    if (line.length === 1) best = Math.min(best, Math.hypot(p.x - line[0]!.x, p.y - line[0]!.y));
  }
  return best;
}

/** Whether `p` is inside any of the network's fill areas. */
export function insideNetworkFill(net: VectorNetwork, p: Point): boolean {
  return fillPaths(net).some((f) => insidePolylines(pathPolylines(f.els), p, f.rule));
}

/**
 * A network from path elements (Rust `VectorNetwork::from_path`): each subpath becomes a chain;
 * closed subpaths share their first vertex and become loops of one region with `rule`.
 */
export function networkFromPath(els: readonly PathEl[], rule: WindingRule = "nonzero"): VectorNetwork {
  const net: { vertices: VectorNetwork["vertices"]; segments: VectorSegment[]; regions: VectorNetwork["regions"] } = { vertices: [], segments: [], regions: [] };
  const loops: number[][] = [];
  let first: number | null = null;
  let sub: number[] = [];
  const EPS = 1e-6;
  const finishOpen = () => {
    if (first !== null && !sub.length && first === net.vertices.length - 1) net.vertices.pop();
  };
  for (const e of els) {
    const last = net.vertices.length;
    if (e.t === "M") {
      finishOpen();
      net.vertices.push({ x: e.p.x, y: e.p.y });
      first = net.vertices.length - 1;
      sub = [];
    } else if (e.t === "L" || e.t === "C") {
      if (first === null) continue;
      const prev = last - 1;
      const a = net.vertices[prev]!;
      let seg: VectorSegment;
      if (e.t === "C") {
        seg = { start: prev, end: last, tangentStart: { x: e.c1.x - a.x, y: e.c1.y - a.y }, tangentEnd: { x: e.c2.x - e.p.x, y: e.c2.y - e.p.y } };
      } else {
        if (Math.abs(e.p.x - a.x) < EPS && Math.abs(e.p.y - a.y) < EPS) continue;
        seg = { start: prev, end: last, tangentStart: { x: 0, y: 0 }, tangentEnd: { x: 0, y: 0 } };
      }
      net.vertices.push({ x: e.p.x, y: e.p.y });
      net.segments.push(seg);
      sub.push(net.segments.length - 1);
    } else {
      if (first === null || !sub.length) continue;
      const lastV = last - 1;
      const f = net.vertices[first]!;
      const l = net.vertices[lastV]!;
      if (lastV !== first && Math.abs(f.x - l.x) < EPS && Math.abs(f.y - l.y) < EPS && sub.length >= 2) {
        net.vertices.pop();
        net.segments[net.segments.length - 1]!.end = first;
      } else if (lastV !== first) {
        net.segments.push({ start: lastV, end: first, tangentStart: { x: 0, y: 0 }, tangentEnd: { x: 0, y: 0 } });
        sub.push(net.segments.length - 1);
      }
      if (sub.length >= 2) loops.push(sub);
      net.vertices.push({ x: f.x, y: f.y });
      first = net.vertices.length - 1;
      sub = [];
    }
  }
  finishOpen();
  if (loops.length) net.regions.push({ windingRule: rule, loops });
  return net;
}

const FLATTENABLE = new Set(["rectangle", "ellipse", "polygon", "star", "line", "vector"]);

/** Whether `node.flatten` accepts these layers: shapes, lines, vectors and groups of them (not a lone vector). */
export function canFlatten(doc: { get(id: string): Node | undefined; children(id: string): readonly string[] }, ids: readonly string[]): boolean {
  const ok = (id: string): boolean => {
    const n = doc.get(id);
    if (!n) return false;
    if (n.kind === "group") return doc.children(id).length > 0 && doc.children(id).every(ok);
    return FLATTENABLE.has(n.kind);
  };
  if (!ids.length || !ids.every(ok)) return false;
  return !(ids.length === 1 && doc.get(ids[0]!)?.kind === "vector");
}

/** Total enclosed area of the fills (shoelace over flattened loops; overlaps count twice). Zero = fills draw nothing. */
export function fillArea(net: VectorNetwork): number {
  let total = 0;
  for (const f of fillPaths(net)) {
    for (const line of pathPolylines(f.els, 8)) {
      let a = 0;
      for (let i = 0; i < line.length; i++) {
        const p = line[i]!;
        const q = line[(i + 1) % line.length]!;
        a += p.x * q.y - q.x * p.y;
      }
      total += Math.abs(a) / 2;
    }
  }
  return total;
}
