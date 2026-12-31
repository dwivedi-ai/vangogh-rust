import type { HandleMirror, Paint, VectorNetwork, VectorRegion, VectorSegment } from "@vangogh/engine";
import type { Point } from "./geometry";
import { splitCubic, cubicAt } from "./vectorPath";
import { adjacency, distToSegment, fillPaths, insidePolylines, isStraight, loopStart, pathPolylines, segmentCubic } from "./vector";

/*
 * Vector edit mode and pen/pencil operations (P3.1), as pure functions from one network to the
 * next. The canvas previews the result locally while a gesture runs and commits it once with
 * `vector.setNetwork` (or `shape.createVector`), so every gesture is one undo step.
 */

const ZERO: Point = { x: 0, y: 0 };
const add = (a: Point, b: Point): Point => ({ x: a.x + b.x, y: a.y + b.y });
const sub = (a: Point, b: Point): Point => ({ x: a.x - b.x, y: a.y - b.y });
const scale = (a: Point, k: number): Point => ({ x: a.x * k, y: a.y * k });
const len = (a: Point) => Math.hypot(a.x, a.y);
const neg = (a: Point): Point => ({ x: -a.x, y: -a.y });

/** Which end of a segment: its tangent at that end is a handle of that vertex. */
export type SegEnd = "start" | "end";

interface Handle {
  seg: number;
  end: SegEnd;
  /** The vertex the handle belongs to. */
  vertex: number;
  /** Offset from the vertex. */
  tangent: Point;
}

const vertexAt = (s: VectorSegment, end: SegEnd) => (end === "start" ? s.start : s.end);

function withTangent(s: VectorSegment, end: SegEnd, t: Point): VectorSegment {
  return end === "start" ? { ...s, tangentStart: t } : { ...s, tangentEnd: t };
}

/** The handles of vertex `v` (one per segment touching it), including zero-length ones. */
export function vertexHandles(net: VectorNetwork, v: number): Handle[] {
  const out: Handle[] = [];
  net.segments.forEach((s, seg) => {
    if (s.start === v) out.push({ seg, end: "start", vertex: v, tangent: s.tangentStart });
    if (s.end === v) out.push({ seg, end: "end", vertex: v, tangent: s.tangentEnd });
  });
  return out;
}

/** Move vertices by (dx, dy); their handles come along (they are relative). */
export function moveVertices(net: VectorNetwork, vs: readonly number[], dx: number, dy: number): VectorNetwork {
  const set = new Set(vs);
  return { ...net, vertices: net.vertices.map((v, i) => (set.has(i) ? { ...v, x: v.x + dx, y: v.y + dy } : v)) };
}

/**
 * Set one handle. Mirrored vertices with exactly two segments move the opposite handle too
 * (opposite direction; same length for angle+length). `breakMirror` (Alt) frees the vertex.
 */
export function setHandle(net: VectorNetwork, seg: number, end: SegEnd, t: Point, breakMirror = false): VectorNetwork {
  const s = net.segments[seg];
  if (!s) return net;
  const v = vertexAt(s, end);
  const segments = net.segments.slice();
  segments[seg] = withTangent(s, end, t);
  let vertices = net.vertices;
  const mirror: HandleMirror = breakMirror ? "none" : (net.vertices[v]?.mirror ?? "none");
  if (breakMirror && (net.vertices[v]?.mirror ?? "none") !== "none") {
    vertices = vertices.map((x, i) => (i === v ? { ...x, mirror: "none" as const } : x));
  }
  if (mirror !== "none") {
    const others = vertexHandles(net, v).filter((h) => !(h.seg === seg && h.end === end));
    if (others.length === 1) {
      const o = others[0]!;
      const l = len(t);
      const ol = mirror === "angleAndLength" ? l : len(o.tangent);
      const next = l > 1e-9 ? scale(t, -ol / l) : ZERO;
      segments[o.seg] = withTangent(segments[o.seg]!, o.end, next);
    }
  }
  return { ...net, vertices, segments };
}

/** Rebuild after removing/merging segments: `segMap[old]` = new index (or -1). Regions keep loops that stay closed. */
function remapRegions(net: VectorNetwork, regions: readonly VectorRegion[], segMap: readonly number[]): VectorRegion[] {
  const out: VectorRegion[] = [];
  for (const r of regions) {
    const loops: number[][] = [];
    for (const loop of r.loops) {
      const mapped: number[] = [];
      let ok = true;
      for (const i of loop) {
        const m = segMap[i] ?? -1;
        if (m < 0) {
          ok = false;
          break;
        }
        if (mapped[mapped.length - 1] !== m) mapped.push(m);
      }
      if (mapped.length > 1 && mapped[0] === mapped[mapped.length - 1]) mapped.pop();
      if (ok && loopStart(net, mapped) !== null) loops.push(mapped);
    }
    if (loops.length) out.push({ ...r, loops });
  }
  return out;
}

/** Drop vertices no segment uses, renumbering segments. */
function dropIsolated(net: VectorNetwork): VectorNetwork {
  const used = net.vertices.map(() => false);
  for (const s of net.segments) used[s.start] = used[s.end] = true;
  if (used.every(Boolean)) return net;
  const map: number[] = [];
  let next = 0;
  net.vertices.forEach((_, i) => {
    map[i] = used[i] ? next++ : -1;
  });
  const vertices = net.vertices.filter((_, i) => used[i]);
  return {
    vertices,
    segments: net.segments.map((s) => ({ ...s, start: map[s.start]!, end: map[s.end]! })),
    regions: net.regions,
  };
}

/**
 * Delete vertices (Figma): a vertex joining exactly two segments heals them into one; others go
 * with their segments. Vertices left without segments are removed. An empty result means the
 * layer should be deleted.
 */
export function deleteVertices(net: VectorNetwork, vs: readonly number[]): VectorNetwork {
  const del = new Set(vs);
  const segs: (VectorSegment | null)[] = net.segments.slice();
  // owner[i]: the segment that now stands for segment i (after heals merged it into another).
  const owner = net.segments.map((_, i) => i);
  const find = (i: number): number => {
    while (owner[i] !== i) i = owner[i]!;
    return i;
  };
  const adj = adjacency(net);
  for (const v of [...del].sort((a, b) => a - b)) {
    const live = [...new Set((adj[v] ?? []).map(find))].filter((i) => segs[i]);
    if (live.length === 2) {
      const [i, j] = live as [number, number];
      const a = segs[i]!;
      const b = segs[j]!;
      const aOther = a.start === v ? a.end : a.start;
      const bOther = b.start === v ? b.end : b.start;
      if (aOther !== bOther && !del.has(aOther) && !del.has(bOther)) {
        const tA = a.start === aOther ? a.tangentStart : a.tangentEnd;
        const tB = b.start === bOther ? b.tangentStart : b.tangentEnd;
        segs[i] = { start: aOther, end: bOther, tangentStart: tA, tangentEnd: tB };
        segs[j] = null;
        owner[j] = i;
        continue;
      }
    }
    for (const i of live) segs[i] = null;
  }
  const newSeg: number[] = [];
  const kept: VectorSegment[] = [];
  segs.forEach((s, i) => {
    newSeg[i] = s ? kept.push(s) - 1 : -1;
  });
  const vMap: number[] = [];
  let nextV = 0;
  net.vertices.forEach((_, i) => {
    vMap[i] = del.has(i) ? -1 : nextV++;
  });
  const out: VectorNetwork = {
    vertices: net.vertices.filter((_, i) => !del.has(i)),
    segments: kept.map((s) => ({ ...s, start: vMap[s.start]!, end: vMap[s.end]! })),
    regions: [],
  };
  out.regions = remapRegions(
    out,
    net.regions,
    net.segments.map((_, i) => newSeg[find(i)] ?? -1),
  );
  return dropIsolated(out);
}

/** Split segment `seg` at `t` with a new vertex (its index is the old vertex count). */
export function splitSegment(net: VectorNetwork, seg: number, t: number): VectorNetwork {
  const s = net.segments[seg];
  if (!s) return net;
  const c = segmentCubic(net, seg);
  const nv = net.vertices.length;
  const straight = isStraight(s);
  const [a, b] = splitCubic(c, t);
  const m = a.p3;
  const first: VectorSegment = straight ? { ...s, end: nv } : { start: s.start, end: nv, tangentStart: sub(a.p1, a.p0), tangentEnd: sub(a.p2, a.p3) };
  const second: VectorSegment = straight
    ? { start: nv, end: s.end, tangentStart: ZERO, tangentEnd: ZERO }
    : { start: nv, end: s.end, tangentStart: sub(b.p1, b.p0), tangentEnd: sub(b.p2, b.p3) };
  const segments = net.segments.slice();
  segments[seg] = first;
  segments.push(second);
  const next: VectorNetwork = {
    vertices: [...net.vertices, { x: m.x, y: m.y, ...(straight ? {} : { mirror: "angle" as const }) }],
    segments,
    regions: [],
  };
  const ns = segments.length - 1;
  next.regions = net.regions.map((r) => ({
    ...r,
    loops: r.loops.map((loop) => {
      const k = loop.indexOf(seg);
      if (k < 0) return loop;
      const after = [...loop.slice(0, k + 1), ns, ...loop.slice(k + 1)];
      return loopStart(next, after) !== null ? after : [...loop.slice(0, k), ns, ...loop.slice(k)];
    }),
  }));
  return next;
}

/** The closest point on any segment: segment index, curve parameter, point and distance. */
export function nearestOnNetwork(net: VectorNetwork, p: Point): { seg: number; t: number; point: Point; dist: number } | null {
  let best: { seg: number; t: number; point: Point; dist: number } | null = null;
  const STEPS = 48;
  net.segments.forEach((_, seg) => {
    const c = segmentCubic(net, seg);
    let bt = 0;
    let bd = Infinity;
    for (let i = 0; i <= STEPS; i++) {
      const q = cubicAt(c, i / STEPS);
      const d = Math.hypot(q.x - p.x, q.y - p.y);
      if (d < bd) {
        bd = d;
        bt = i / STEPS;
      }
    }
    // Refine around the best sample.
    let lo = Math.max(0, bt - 1 / STEPS);
    let hi = Math.min(1, bt + 1 / STEPS);
    for (let k = 0; k < 24; k++) {
      const m1 = lo + (hi - lo) / 3;
      const m2 = hi - (hi - lo) / 3;
      const d1 = Math.hypot(cubicAt(c, m1).x - p.x, cubicAt(c, m1).y - p.y);
      const d2 = Math.hypot(cubicAt(c, m2).x - p.x, cubicAt(c, m2).y - p.y);
      if (d1 < d2) hi = m2;
      else lo = m1;
    }
    const t = (lo + hi) / 2;
    const q = cubicAt(c, t);
    const d = Math.hypot(q.x - p.x, q.y - p.y);
    if (!best || d < best.dist) best = { seg, t, point: q, dist: d };
  });
  return best;
}

/**
 * Double-click a vertex (Figma): a corner becomes smooth (mirrored handles along its neighbors),
 * a smooth or curved vertex becomes a sharp corner.
 */
export function toggleSmooth(net: VectorNetwork, v: number): VectorNetwork {
  const hs = vertexHandles(net, v);
  const vert = net.vertices[v];
  if (!vert || !hs.length) return net;
  const curved = hs.some((h) => len(h.tangent) > 1e-9);
  const segments = net.segments.slice();
  const vertices = net.vertices.slice();
  if (curved) {
    for (const h of hs) segments[h.seg] = withTangent(segments[h.seg]!, h.end, ZERO);
    vertices[v] = { x: vert.x, y: vert.y };
    return { ...net, vertices, segments };
  }
  const others = hs.map((h) => {
    const s = net.segments[h.seg]!;
    const o = net.vertices[h.end === "start" ? s.end : s.start]!;
    return { h, o: { x: o.x, y: o.y } };
  });
  const here = { x: vert.x, y: vert.y };
  if (others.length === 2) {
    const [a, b] = others as [(typeof others)[0], (typeof others)[0]];
    const dir = sub(b.o, a.o);
    const dl = len(dir) || 1;
    const l = (len(sub(here, a.o)) + len(sub(b.o, here))) / 6;
    const u = scale(dir, l / dl);
    segments[a.h.seg] = withTangent(segments[a.h.seg]!, a.h.end, neg(u));
    segments[b.h.seg] = withTangent(segments[b.h.seg]!, b.h.end, u);
  } else {
    for (const { h, o } of others) segments[h.seg] = withTangent(segments[h.seg]!, h.end, scale(sub(o, here), 1 / 3));
  }
  vertices[v] = { ...vert, mirror: "angleAndLength" };
  return { ...net, vertices, segments };
}

/**
 * Bend tool: drag the point at `t` of a segment by `delta`; both control points move together so
 * the curve follows the pointer there (B(t) moves by 3t(1−t)·k when both controls move by k).
 */
export function bendSegment(net: VectorNetwork, seg: number, t: number, delta: Point): VectorNetwork {
  const s = net.segments[seg];
  if (!s) return net;
  const tt = Math.min(0.85, Math.max(0.15, t));
  const k = scale(delta, 1 / (3 * tt * (1 - tt)));
  // Straight segments start from controls at the thirds, so the grabbed point is where `t` says.
  const c = segmentCubic(net, seg);
  const segments = net.segments.slice();
  segments[seg] = { ...s, tangentStart: add(sub(c.p1, c.p0), k), tangentEnd: add(sub(c.p2, c.p3), k) };
  return { ...net, segments };
}

/** Vertex within `radius` of `p` (topmost = last), or null. */
export function vertexAtPoint(net: VectorNetwork, p: Point, radius: number): number | null {
  let best: number | null = null;
  let bd = radius;
  net.vertices.forEach((v, i) => {
    const d = Math.hypot(v.x - p.x, v.y - p.y);
    if (d <= bd) {
      bd = d;
      best = i;
    }
  });
  return best;
}

// ---------- Pen ----------

/** The pen tool's path in progress: the network, the vertex it continues from and its outgoing handle. */
export interface PenState {
  net: VectorNetwork;
  /** Vertex the next click connects from (null = the next click starts a new chain). */
  last: number | null;
  /** Outgoing handle of `last` (set by click-dragging it). */
  out: Point;
  /** First vertex of the chain being drawn (clicking it closes the path). */
  chainStart: number | null;
  /**
   * Segments of the current chain, in order (they become the region's loop on close). After a
   * connect (`last` null) it's the chain just finished, so dragging the connecting click can
   * bend its first segment.
   */
  chain: number[];
}

export const penStart = (net: VectorNetwork, from: number | null = null): PenState => ({ net, last: from, out: ZERO, chainStart: from, chain: [] });

/** Click: a corner at `p` connected from the last vertex. */
export function penAdd(s: PenState, p: Point): PenState {
  const v = s.net.vertices.length;
  const vertices = [...s.net.vertices, { x: p.x, y: p.y }];
  if (s.last === null) return { net: { ...s.net, vertices }, last: v, out: ZERO, chainStart: v, chain: [] };
  const seg: VectorSegment = { start: s.last, end: v, tangentStart: s.out, tangentEnd: ZERO };
  return { net: { ...s.net, vertices, segments: [...s.net.segments, seg] }, last: v, out: ZERO, chainStart: s.chainStart, chain: [...s.chain, s.net.segments.length] };
}

/** Click-drag after adding: the new (last) vertex becomes smooth with outgoing handle `d`. */
export function penDragHandle(s: PenState, d: Point, breakMirror = false): PenState {
  if (s.last === null) return s;
  const segments = s.net.segments.slice();
  const arriving = s.chain[s.chain.length - 1];
  if (arriving !== undefined && segments[arriving]?.end === s.last && !breakMirror) {
    segments[arriving] = { ...segments[arriving]!, tangentEnd: neg(d) };
  }
  const vertices = s.net.vertices.slice();
  const vert = vertices[s.last]!;
  vertices[s.last] = len(d) > 1e-9 ? { ...vert, mirror: breakMirror ? "none" : "angleAndLength" } : { x: vert.x, y: vert.y };
  return { ...s, net: { ...s.net, vertices, segments }, out: d };
}

/**
 * Connect the last vertex to an existing vertex `v`. Closing onto the chain's first vertex makes
 * a filled region; either way the chain ends (Figma).
 */
export function penConnect(s: PenState, v: number): PenState {
  if (s.last === null || v === s.last) return s;
  const seg: VectorSegment = { start: s.last, end: v, tangentStart: s.out, tangentEnd: ZERO };
  const segIndex = s.net.segments.length;
  const segments = [...s.net.segments, seg];
  const chain = [...s.chain, segIndex];
  let regions = s.net.regions;
  if (v === s.chainStart && chain.length >= 2) regions = [...regions, { windingRule: "nonzero", loops: [chain] }];
  return { net: { ...s.net, segments, regions }, last: null, out: ZERO, chainStart: null, chain };
}

/**
 * While click-dragging the connecting click: shape the arriving handle at `v`, and mirror it onto
 * the segment that continues past `v` — the chain's first segment when the click closed the path,
 * or the only other segment of an endpoint it joined (a junction has no single continuation).
 */
export function penDragClose(s: PenState, v: number, d: Point): PenState {
  const segIndex = s.net.segments.length - 1;
  const seg = s.net.segments[segIndex];
  if (!seg || seg.end !== v) return s;
  const segments = s.net.segments.slice();
  segments[segIndex] = { ...seg, tangentEnd: neg(d) };
  const first = s.chain[0];
  const others = segments.flatMap((x, i) => (i !== segIndex && (x.start === v || x.end === v) ? [i] : []));
  const next = first !== undefined && first !== segIndex && segments[first]!.start === v ? first : others.length === 1 ? others[0]! : -1;
  if (next >= 0) segments[next] = segments[next]!.start === v ? { ...segments[next]!, tangentStart: d } : { ...segments[next]!, tangentEnd: d };
  const vertices = s.net.vertices.slice();
  vertices[v] = { ...vertices[v]!, mirror: "angleAndLength" };
  return { ...s, net: { ...s.net, vertices, segments } };
}

/** Undo the last pen click (⌘Z while drawing). Returns null when nothing is left. */
export function penUndo(s: PenState, base: VectorNetwork): PenState | null {
  if (s.last === null) return null;
  if (s.net.vertices.length <= base.vertices.length) return null;
  const lastSeg = s.chain[s.chain.length - 1];
  const vertices = s.net.vertices.slice(0, -1);
  const segments = lastSeg === undefined ? s.net.segments : s.net.segments.slice(0, lastSeg);
  const prev = lastSeg === undefined ? null : s.net.segments[lastSeg]!.start;
  if (prev === null && vertices.length === base.vertices.length) return null;
  const prevSeg = s.chain[s.chain.length - 2];
  return {
    net: { ...s.net, vertices, segments },
    last: prev,
    out: prevSeg === undefined || prev === null ? ZERO : neg(s.net.segments[prevSeg]!.tangentEnd),
    chainStart: prev === null ? null : s.chainStart,
    chain: s.chain.slice(0, -1),
  };
}

// ---------- Pencil ----------

/** Ramer–Douglas–Peucker simplification. */
export function simplify(pts: readonly Point[], epsilon: number): Point[] {
  if (pts.length < 3) return pts.slice();
  const keep = new Array<boolean>(pts.length).fill(false);
  keep[0] = keep[pts.length - 1] = true;
  const stack: [number, number][] = [[0, pts.length - 1]];
  while (stack.length) {
    const [a, b] = stack.pop()!;
    let idx = -1;
    let dmax = epsilon;
    for (let i = a + 1; i < b; i++) {
      const d = distToSegment(pts[i]!, pts[a]!, pts[b]!);
      if (d > dmax) {
        dmax = d;
        idx = i;
      }
    }
    if (idx >= 0) {
      keep[idx] = true;
      stack.push([a, idx], [idx, b]);
    }
  }
  return pts.filter((_, i) => keep[i]);
}

/**
 * A freehand stroke as a smooth network: simplified, then Catmull-Rom curves through the kept
 * points. A stroke ending near its start (`closeWithin`) closes into a filled-capable loop.
 */
export function fitFreehand(raw: readonly Point[], epsilon: number, closeWithin: number): VectorNetwork | null {
  const pts = simplify(raw, epsilon);
  if (pts.length < 2) return null;
  const first = pts[0]!;
  const lastP = pts[pts.length - 1]!;
  const closed = pts.length >= 4 && Math.hypot(lastP.x - first.x, lastP.y - first.y) <= closeWithin;
  const ring = closed ? pts.slice(0, -1) : pts;
  const n = ring.length;
  const at = (i: number) => (closed ? ring[(i + n) % n]! : ring[Math.max(0, Math.min(n - 1, i))]!);
  const vertices = ring.map((p, i) => ({ x: p.x, y: p.y, ...(closed || (i > 0 && i < n - 1) ? { mirror: "angle" as const } : {}) }));
  const segments: VectorSegment[] = [];
  const count = closed ? n : n - 1;
  for (let i = 0; i < count; i++) {
    const p0 = at(i - 1);
    const p1 = at(i);
    const p2 = at(i + 1);
    const p3 = at(i + 2);
    segments.push({ start: i, end: (i + 1) % n, tangentStart: scale(sub(p2, p0), 1 / 6), tangentEnd: scale(sub(p1, p3), 1 / 6) });
  }
  return { vertices, segments, regions: closed ? [{ windingRule: "nonzero", loops: [segments.map((_, i) => i)] }] : [] };
}

// ---------- Snapping (P3.1a) ----------

/** What a point snapped to: a vertex, where two segments cross, or a point on a segment. */
type SnapKind = "vertex" | "intersection" | "segment";

/** Polylines of each segment (16 steps), for intersection and nearest-point tests. */
function segmentPolylines(net: VectorNetwork): Point[][] {
  return net.segments.map((_, i) => {
    const c = segmentCubic(net, i);
    return isStraight(net.segments[i]!) ? [c.p0, c.p3] : Array.from({ length: 17 }, (_, k) => cubicAt(c, k / 16));
  });
}

function crossing(a: Point, b: Point, c: Point, d: Point): Point | null {
  const r = sub(b, a);
  const s = sub(d, c);
  const den = r.x * s.y - r.y * s.x;
  if (Math.abs(den) < 1e-12) return null;
  const t = ((c.x - a.x) * s.y - (c.y - a.y) * s.x) / den;
  const u = ((c.x - a.x) * r.y - (c.y - a.y) * r.x) / den;
  return t > 1e-9 && t < 1 - 1e-9 && u > 1e-9 && u < 1 - 1e-9 ? add(a, scale(r, t)) : null;
}

/** Where segments cross away from their end points (networks up to 300 segments). */
export function segmentCrossings(net: VectorNetwork): Point[] {
  if (net.segments.length > 300) return [];
  const lines = segmentPolylines(net);
  const out: Point[] = [];
  for (let i = 0; i < lines.length; i++) {
    for (let j = i + 1; j < lines.length; j++) {
      const a = lines[i]!;
      const b = lines[j]!;
      for (let p = 1; p < a.length; p++) {
        for (let q = 1; q < b.length; q++) {
          const x = crossing(a[p - 1]!, a[p]!, b[q - 1]!, b[q]!);
          if (x) out.push(x);
        }
      }
    }
  }
  return out;
}

/**
 * Snap to geometry (Figma's vector edit mode; P3.1a), in whatever space `net` is in: the nearest
 * vertex (not in `skip`) or segment crossing within `threshold`, else the nearest point on a
 * segment not touching a skipped vertex. Null when nothing is that close.
 */
export function snapToGeometry(net: VectorNetwork, p: Point, threshold: number, skip: ReadonlySet<number> = new Set(), crossings?: readonly Point[]): { point: Point; kind: SnapKind } | null {
  let best: { point: Point; kind: SnapKind; d: number } | null = null;
  const consider = (q: Point, kind: SnapKind) => {
    const d = len(sub(q, p));
    if (d <= threshold && (!best || d < best.d)) best = { point: q, kind, d };
  };
  net.vertices.forEach((v, i) => {
    if (!skip.has(i)) consider({ x: v.x, y: v.y }, "vertex");
  });
  for (const x of crossings ?? segmentCrossings(net)) consider(x, "intersection");
  if (best) return best;
  const free = net.segments.map((s, i) => (skip.has(s.start) || skip.has(s.end) ? -1 : i)).filter((i) => i >= 0);
  if (free.length) {
    const sub2 = { ...net, segments: free.map((i) => net.segments[i]!) };
    const n = nearestOnNetwork(sub2, p);
    if (n && n.dist <= threshold) return { point: n.point, kind: "segment" };
  }
  return null;
}

/** A handle offset turned to the nearest 45° (⇧ while dragging a handle; P3.1f), keeping its length. */
export function snapHandleAngle(t: Point): Point {
  const l = len(t);
  if (l < 1e-9) return t;
  const step = Math.PI / 4;
  const a = Math.round(Math.atan2(t.y, t.x) / step) * step;
  const r = (v: number) => (Math.abs(v) < 1e-12 ? 0 : v);
  return { x: r(Math.cos(a) * l), y: r(Math.sin(a) * l) };
}

// ---------- Paint bucket (P3.1c) ----------

/** A closed area between segments: its boundary loop (segment indices) and holes, with polylines for tests. */
export interface Face {
  loops: number[][];
  rings: Point[][];
  area: number;
}

/** Points of segment `seg` walked away from vertex `from` (the start point left out). */
function walkPoints(net: VectorNetwork, seg: number, from: number): Point[] {
  const s = net.segments[seg]!;
  const c = segmentCubic(net, seg);
  const pts = isStraight(s) ? [c.p3] : Array.from({ length: 8 }, (_, k) => cubicAt(c, (k + 1) / 8));
  return s.start === from ? pts : [...pts.slice(0, -1).reverse(), c.p0];
}

const shoelace = (r: readonly Point[]) => r.reduce((a, p, i) => a + p.x * r[(i + 1) % r.length]!.y - r[(i + 1) % r.length]!.x * p.y, 0) / 2;

/**
 * The closed areas of a network (its planar faces; crossings without a shared vertex don't split
 * them). Each segment side is walked turning to the next segment around each vertex: one way
 * round are areas, the other way the outlines of connected pieces, which become holes of the smallest area of another piece around them. Spurs (dead ends) are dropped.
 */
export function networkFaces(net: VectorNetwork): Face[] {
  const adj = adjacency(net);
  const angle = (seg: number, from: number) => {
    const s = net.segments[seg]!;
    const fwd = s.start === from;
    const v = net.vertices[from]!;
    const other = net.vertices[fwd ? s.end : s.start]!;
    let d = fwd ? s.tangentStart : s.tangentEnd;
    if (d.x === 0 && d.y === 0) d = add(sub(other, v), fwd ? s.tangentEnd : s.tangentStart);
    if (d.x === 0 && d.y === 0) d = sub(other, v);
    return Math.atan2(d.y, d.x);
  };
  // Outgoing half-edges around each vertex by angle: half-edge = seg * 2 + (0 forward | 1 back).
  const around = net.vertices.map((_, v) => adj[v]!.map((seg) => seg * 2 + (net.segments[seg]!.start === v ? 0 : 1)).sort((a, b) => angle(a >> 1, v) - angle(b >> 1, v)));
  const tail = (h: number) => (h & 1 ? net.segments[h >> 1]!.end : net.segments[h >> 1]!.start);
  const head = (h: number) => (h & 1 ? net.segments[h >> 1]!.start : net.segments[h >> 1]!.end);
  const seen = new Set<number>();
  const cycles: { segs: number[]; ring: Point[]; area: number; piece: number }[] = [];
  // Connected pieces, so holes come from other pieces.
  const piece = new Array<number>(net.vertices.length).fill(-1);
  net.vertices.forEach((_, v) => {
    if (piece[v] !== -1) return;
    const stack = [v];
    piece[v] = v;
    while (stack.length) {
      const u = stack.pop()!;
      for (const seg of adj[u]!) {
        const s = net.segments[seg]!;
        const w = s.start === u ? s.end : s.start;
        if (piece[w] === -1) {
          piece[w] = v;
          stack.push(w);
        }
      }
    }
  });
  for (let h0 = 0; h0 < net.segments.length * 2; h0++) {
    if (seen.has(h0)) continue;
    const segs: number[] = [];
    const ring: Point[] = [];
    let h = h0;
    for (let guard = 0; guard <= net.segments.length * 2 && !seen.has(h); guard++) {
      seen.add(h);
      segs.push(h >> 1);
      ring.push(...walkPoints(net, h >> 1, tail(h)));
      const v = head(h);
      const list = around[v]!;
      const twin = h ^ 1;
      h = list[(list.indexOf(twin) + 1) % list.length]!;
    }
    // Spurs: a segment walked there and straight back.
    for (let i = 0; i < segs.length && segs.length > 1; ) {
      const j = (i + 1) % segs.length;
      if (segs[i] === segs[j]) {
        segs.splice(Math.max(i, j), 1);
        segs.splice(Math.min(i, j), 1);
        i = Math.max(0, i - 1);
      } else i++;
    }
    if (segs.length < 2) continue;
    cycles.push({ segs, ring, area: shoelace(ring), piece: piece[tail(h0)]! });
  }
  // Turning to the next segment counter-clockwise walks areas with negative shoelace area (y down)
  // and each piece's outline with positive area.
  const faces = cycles.filter((c) => c.area < -1e-9).map((c) => ({ loops: [c.segs], rings: [c.ring], area: -c.area, piece: c.piece }));
  for (const outline of cycles.filter((c) => c.area > 1e-9)) {
    const at = outline.ring[0]!;
    const home = faces
      .filter((f) => f.piece !== outline.piece && insidePolylines([f.rings[0]!], at, "nonzero"))
      .sort((a, b) => a.area - b.area)[0];
    if (home) {
      home.loops.push(outline.segs);
      home.rings.push(outline.ring);
      home.area -= outline.area;
    }
  }
  return faces.map(({ loops, rings, area }) => ({ loops, rings, area }));
}

/** The smallest area under `p` (holes excluded), or null. */
export function faceAt(faces: readonly Face[], p: Point): Face | null {
  return faces.filter((f) => insidePolylines(f.rings, p, "evenodd")).sort((a, b) => a.area - b.area)[0] ?? null;
}

/** A point inside a face (its centroid when that is inside, else just inside one of its edges). */
function innerPoint(f: Face): Point | null {
  const ring = f.rings[0]!;
  const c = scale(ring.reduce((a, p) => add(a, p), ZERO), 1 / ring.length);
  if (insidePolylines(f.rings, c, "evenodd")) return c;
  for (let i = 0; i < ring.length; i++) {
    const a = ring[i]!;
    const b = ring[(i + 1) % ring.length]!;
    const m = scale(add(a, b), 0.5);
    const n = { x: -(b.y - a.y), y: b.x - a.x };
    const l = len(n);
    if (l < 1e-9) continue;
    for (const k of [0.01, -0.01, 0.5, -0.5]) {
      const q = add(m, scale(n, k / l));
      if (insidePolylines(f.rings, q, "evenodd")) return q;
    }
  }
  return null;
}

const sameLoop = (a: readonly number[], b: readonly number[]) => a.length === b.length && [...a].sort((x, y) => x - y).join() === [...b].sort((x, y) => x - y).join();

/** Whether the network paints at `q`: its regions (with their own or the layer's paints), or every chain when it has none. */
function paintsAt(net: VectorNetwork, layerFilled: boolean, q: Point): boolean {
  if (!net.regions.length) return layerFilled && fillPaths(net).some((f) => insidePolylines(pathPolylines(f.els), q, f.rule));
  return fillPaths(net).some((f, i) => {
    const r = net.regions[i];
    const visible = r?.fills ? r.fills.some((p) => p.visible) : layerFilled;
    return visible && insidePolylines(pathPolylines(f.els), q, f.rule);
  });
}

/** The paint a bucket fill uses on a layer without fills (Figma's default shape gray). */
const BUCKET_PAINT: Paint = { type: "solid", color: { r: 217 / 255, g: 217 / 255, b: 217 / 255, a: 1 }, opacity: 1, visible: true };

/**
 * The paint bucket on `face`: fill it if it's empty, empty it if it's filled (Figma's ⇧B). The
 * network's regions become one per area, each keeping how it looks now. Filled areas use the
 * layer's fills (or `BUCKET_PAINT` when it has none); emptied ones get `fills: []`.
 */
export function bucketToggle(net: VectorNetwork, faces: readonly Face[], face: Face, layerFilled: boolean): VectorNetwork {
  const fillWith = (on: boolean): Paint[] | undefined => (on ? (layerFilled ? undefined : [BUCKET_PAINT]) : []);
  const regions: VectorRegion[] = faces.map((f) => {
    const existing = net.regions.find((r) => r.loops[0] && sameLoop(r.loops[0], f.loops[0]!));
    const q = innerPoint(f);
    const filled = q ? paintsAt(net, layerFilled, q) : false;
    const on = f === face ? !filled : filled;
    const keep = existing?.fills && on && existing.fills.some((p) => p.visible) ? existing.fills : fillWith(on);
    return { windingRule: "evenodd", loops: f.loops.map((l) => l.slice()), ...(keep ? { fills: keep } : {}) };
  });
  return { ...net, regions };
}

/** Whether the bucket at `face` would fill (true) or empty (false) it: hover feedback. */
export function bucketWouldFill(net: VectorNetwork, face: Face, layerFilled: boolean): boolean {
  const q = innerPoint(face);
  return !(q && paintsAt(net, layerFilled, q));
}

/** The vertices inside a lasso polygon. */
export function lassoVertices(net: VectorNetwork, lasso: readonly Point[]): number[] {
  return lasso.length < 3 ? [] : net.vertices.flatMap((v, i) => (insidePolylines([lasso as Point[]], v, "evenodd") ? [i] : []));
}
