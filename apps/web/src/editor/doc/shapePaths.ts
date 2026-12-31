import type { ArcData, LineCap, Node } from "@vangogh/engine";
import { frameLike } from "./kinds";
import type { Point } from "./geometry";
import { insidePolylines, pathPolylines, type PathEl } from "./vectorPath";

/*
 * Shape outlines beyond plain boxes and ovals (P3.2b–d): smoothed corners, ellipse arcs and end
 * caps. Mirrors `vangogh_schema::shapes` (`smooth_rect_path`, `ellipse_arc_path`, `cap_path`) — the
 * same cases run on both sides (crates/vangogh-schema/tests/fixtures/shape-paths.json).
 */

const TAU = Math.PI * 2;

/** Arc from `a0` to `a1` (radians, clockwise with y down) around `c`, as cubics of at most a quarter turn. */
function arcEls(c: Point, rx: number, ry: number, a0: number, a1: number, out: PathEl[]) {
  const n = Math.max(1, Math.ceil(Math.abs(a1 - a0) / (Math.PI / 2) - 1e-9));
  const step = (a1 - a0) / n;
  const k = (4 / 3) * Math.tan(step / 4);
  const at = (a: number, dx: number, dy: number): Point => ({ x: c.x + rx * (Math.cos(a) + dx), y: c.y + ry * (Math.sin(a) + dy) });
  for (let i = 0; i < n; i++) {
    const s = a0 + step * i;
    const e = a0 + step * (i + 1);
    out.push({ t: "C", c1: at(s, -k * Math.sin(s), k * Math.cos(s)), c2: at(e, k * Math.sin(e), -k * Math.cos(e)), p: at(e, 0, 0) });
  }
}

/** Whether an arc draws the whole ellipse. */
export const isFullArc = (a: ArcData | undefined | null): boolean => !a || (Math.abs(a.endingAngle - a.startingAngle) >= TAU - 1e-9 && a.innerRadius <= 0);

/** An ellipse's pie or ring filling (0,0)–size, or null when the arc draws the whole ellipse. */
export function ellipseArcPath(size: { w: number; h: number }, arc: ArcData): PathEl[] | null {
  if (isFullArc(arc)) return null;
  const c = { x: size.w / 2, y: size.h / 2 };
  const rx = size.w / 2;
  const ry = size.h / 2;
  const ir = Math.min(1, Math.max(0, arc.innerRadius));
  const sweep = Math.min(TAU, Math.max(-TAU, arc.endingAngle - arc.startingAngle));
  const a0 = arc.startingAngle;
  const a1 = a0 + sweep;
  const at = (a: number, r: number): Point => ({ x: c.x + rx * r * Math.cos(a), y: c.y + ry * r * Math.sin(a) });
  const out: PathEl[] = [{ t: "M", p: at(a0, 1) }];
  arcEls(c, rx, ry, a0, a1, out);
  if (Math.abs(sweep) >= TAU - 1e-9) {
    out.push({ t: "Z" });
    out.push({ t: "M", p: at(a1, ir) });
    arcEls(c, rx * ir, ry * ir, a1, a0, out);
  } else if (ir > 0) {
    out.push({ t: "L", p: at(a1, ir) });
    arcEls(c, rx * ir, ry * ir, a1, a0, out);
  } else {
    out.push({ t: "L", p: c });
  }
  out.push({ t: "Z" });
  return out;
}

/** A rectangle with smoothed corners (Figma's corner smoothing), or null without radius or smoothing. */
export function smoothRectPath(size: { w: number; h: number }, radius: number, smoothing: number): PathEl[] | null {
  const budget = Math.min(size.w, size.h) / 2;
  const r = Math.max(Math.min(radius, budget), 0);
  if (r <= 0 || smoothing <= 0) return null;
  const s = Math.max(Math.min(smoothing, 1, budget / r - 1), 0);
  if (s <= 1e-9) return null;
  const p = Math.min((1 + s) * r, budget);
  const deg = (d: number) => (d * Math.PI) / 180;
  const arcMeasure = 90 * (1 - s);
  const arcLen = Math.sin(deg(arcMeasure / 2)) * r * Math.SQRT2;
  const alpha = (90 - arcMeasure) / 2;
  const p34 = r * Math.tan(deg(alpha / 2));
  const beta = 45 * s;
  const c = p34 * Math.cos(deg(beta));
  const d = c * Math.tan(deg(beta));
  const b = (p - arcLen - c - d) / 3;
  const a = 2 * b;
  const { w, h } = size;
  const corners: [Point, Point, Point][] = [
    [{ x: 0, y: 0 }, { x: 0, y: -1 }, { x: 1, y: 0 }],
    [{ x: w, y: 0 }, { x: 1, y: 0 }, { x: 0, y: 1 }],
    [{ x: w, y: h }, { x: 0, y: 1 }, { x: -1, y: 0 }],
    [{ x: 0, y: h }, { x: -1, y: 0 }, { x: 0, y: -1 }],
  ];
  const out: PathEl[] = [];
  corners.forEach(([k, e1, e2], i) => {
    const pt = (u: number, v: number): Point => ({ x: k.x + u * e1.x + v * e2.x, y: k.y + u * e1.y + v * e2.y });
    const start = pt(-p, 0);
    out.push(i === 0 ? { t: "M", p: start } : { t: "L", p: start });
    out.push({ t: "C", c1: pt(-p + a, 0), c2: pt(-p + a + b, 0), p: pt(-p + a + b + c, d) });
    if (arcLen > 1e-9) {
      const o = pt(-r, r);
      const q0 = pt(-p + a + b + c, d);
      const q1 = pt(-d, p - a - b - c);
      const ang = (q: Point) => Math.atan2(q.y - o.y, q.x - o.x);
      const s0 = ang(q0);
      let s1 = ang(q1);
      while (s1 < s0) s1 += TAU;
      arcEls(o, r, r, s0, s1, out);
    }
    out.push({ t: "C", c1: pt(0, p - a - b), c2: pt(0, p - a), p: pt(0, p) });
  });
  out.push({ t: "Z" });
  return out;
}

/** An end cap for a stroke of `weight`, ending at the origin heading along +x; `filled` false = a stroked line arrow. */
export function capPath(cap: LineCap, weight: number): { els: PathEl[]; filled: boolean } | null {
  const s = Math.max(weight * 3.5, 6);
  const h = s * 0.6;
  const half = Math.max(weight, 0) / 2;
  const poly = (pts: Point[]): PathEl[] => [{ t: "M", p: pts[0]! }, ...pts.slice(1).map((p): PathEl => ({ t: "L", p })), { t: "Z" }];
  const tri = h * Math.sqrt(3);
  const p = (x: number, y: number): Point => ({ x, y });
  switch (cap) {
    case "none":
      return null;
    case "arrow":
      return { els: [{ t: "M", p: p(-s, -h) }, { t: "L", p: p(0, 0) }, { t: "L", p: p(-s, h) }], filled: false };
    case "triangleArrow":
      return { els: poly([p(0, -h), p(tri, 0), p(0, h)]), filled: true };
    case "reversedTriangle":
      return { els: poly([p(tri, -h), p(tri, h), p(0, 0)]), filled: true };
    case "circleArrow": {
      const els: PathEl[] = [{ t: "M", p: p(h, 0) }];
      arcEls(p(0, 0), h, h, 0, TAU, els);
      els.push({ t: "Z" });
      return { els, filled: true };
    }
    case "diamondArrow":
      return { els: poly([p(-h, 0), p(0, -h), p(h, 0), p(0, h)]), filled: true };
    case "round": {
      const els: PathEl[] = [{ t: "M", p: p(0, -half) }];
      arcEls(p(0, 0), half, half, -Math.PI / 2, Math.PI / 2, els);
      els.push({ t: "Z" });
      return { els, filled: true };
    }
    case "square":
      return { els: poly([p(0, -half), p(half, -half), p(half, half), p(0, half)]), filled: true };
  }
}

/** A cap placed at `pos` heading along unit `dir` (rotation + translation of `capPath`). */
export function placeEls(els: readonly PathEl[], pos: Point, dir: Point): PathEl[] {
  const m = (q: Point): Point => ({ x: pos.x + q.x * dir.x - q.y * dir.y, y: pos.y + q.x * dir.y + q.y * dir.x });
  return els.map((e) => (e.t === "Z" ? e : e.t === "C" ? { t: "C", c1: m(e.c1), c2: m(e.c2), p: m(e.p) } : { t: e.t, p: m(e.p) }));
}

/** How far caps reach past a layer's ends (Rust `cap_reach`). */
export function capReach(weight: number, caps: readonly LineCap[]): number {
  const s = Math.max(weight * 3.5, 6);
  return caps.some((c) => c === "triangleArrow" || c === "reversedTriangle") ? s * 0.6 * Math.sqrt(3) : s;
}

/** A rectangle's or frame's smoothed outline, if corner smoothing applies. */
export function smoothedRect(n: Pick<Node, "kind" | "size" | "cornerRadius" | "cornerSmoothing">): PathEl[] | null {
  if (n.kind !== "rectangle" && !frameLike(n)) return null;
  return smoothRectPath(n.size, n.cornerRadius, n.cornerSmoothing ?? 0);
}

/** An ellipse's pie or ring outline, if it has a (partial) arc. */
export function ellipseArc(n: Pick<Node, "kind" | "size" | "arc">): PathEl[] | null {
  return n.kind === "ellipse" && n.arc ? ellipseArcPath(n.size, n.arc) : null;
}

/** Whether local point `p` is inside an ellipse of `size` with `arc` (pies and rings too). */
export function insideEllipse(size: { w: number; h: number }, arc: ArcData | undefined, p: Point): boolean {
  const els = arc ? ellipseArcPath(size, arc) : null;
  if (els) return insidePolylines(pathPolylines(els), p, "nonzero");
  const rx = size.w / 2;
  const ry = size.h / 2;
  if (rx <= 0 || ry <= 0) return false;
  const nx = (p.x - rx) / rx;
  const ny = (p.y - ry) / ry;
  return nx * nx + ny * ny <= 1;
}
