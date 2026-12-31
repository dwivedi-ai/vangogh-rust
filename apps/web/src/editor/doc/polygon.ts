import type { Node } from "@vangogh/engine";
import constants from "../../../../../packages/engine/contracts/constants.json";
import type { Point } from "./geometry";

/*
 * Polygon and star geometry (P1.4.2), Figma's way: a regular shape whose first corner/point is at
 * the top, stretched so its bounds fill the layer's box exactly (a triangle's base sits on the
 * bottom edge). Shared by the renderer, SVG export and hit testing.
 */

export const STAR_INNER_RADIUS = constants.starInnerRadius;
export const POLYGON_POINTS_MIN = constants.polygonPointsMin;
export const POLYGON_POINTS_MAX = constants.polygonPointsMax;

/** Corners in local space (0,0)–(w,h). */
export function polygonPoints(n: Pick<Node, "kind" | "size" | "polygon">): Point[] {
  const count = Math.max(POLYGON_POINTS_MIN, n.polygon?.pointCount ?? (n.kind === "star" ? 5 : 3));
  const star = n.kind === "star";
  const inner = Math.min(1, Math.max(0.01, n.polygon?.innerRadius ?? STAR_INNER_RADIUS));
  const steps = star ? count * 2 : count;
  const unit: Point[] = [];
  for (let i = 0; i < steps; i++) {
    const a = -Math.PI / 2 + (i * 2 * Math.PI) / steps;
    const r = star && i % 2 === 1 ? inner : 1;
    unit.push({ x: Math.cos(a) * r, y: Math.sin(a) * r });
  }
  const xs = unit.map((p) => p.x);
  const ys = unit.map((p) => p.y);
  const [minX, maxX, minY, maxY] = [Math.min(...xs), Math.max(...xs), Math.min(...ys), Math.max(...ys)];
  const sx = maxX - minX || 1;
  const sy = maxY - minY || 1;
  return unit.map((p) => ({ x: ((p.x - minX) / sx) * n.size.w, y: ((p.y - minY) / sy) * n.size.h }));
}

/** SVG `points` attribute. */
export function pointsAttr(pts: readonly Point[]): string {
  return pts.map((p) => `${round(p.x)},${round(p.y)}`).join(" ");
}

const round = (v: number) => Math.round(v * 1000) / 1000;

/** Even-odd point-in-polygon test (local space). */
export function insidePolygon(pts: readonly Point[], p: Point): boolean {
  let inside = false;
  for (let i = 0, j = pts.length - 1; i < pts.length; j = i++) {
    const a = pts[i]!;
    const b = pts[j]!;
    if (a.y > p.y !== b.y > p.y && p.x < ((b.x - a.x) * (p.y - a.y)) / (b.y - a.y) + a.x) inside = !inside;
  }
  return inside;
}
