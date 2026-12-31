import type { Affine } from "@vangogh/engine";
import type { Point } from "./geometry";

/*
 * Lines run from their local origin to (size.w, 0); the transform places and turns them
 * (mirrors `line_geometry` in vangogh-commands).
 */

export function lineGeometry(x1: number, y1: number, x2: number, y2: number): { transform: Affine; length: number } {
  const dx = x2 - x1;
  const dy = y2 - y1;
  const length = Math.hypot(dx, dy);
  const angle = length > 0 ? Math.atan2(dy, dx) : 0;
  const c = Math.cos(angle);
  const s = Math.sin(angle);
  return { transform: { a: c, b: s, c: -s, d: c, e: x1, f: y1 }, length };
}

/** `to`, moved so the line from `from` points in a multiple of 45° (Shift while drawing lines). */
export function snapAngle(from: Point, to: Point): Point {
  const dx = to.x - from.x;
  const dy = to.y - from.y;
  const len = Math.hypot(dx, dy);
  const step = Math.PI / 4;
  const angle = Math.round(Math.atan2(dy, dx) / step) * step;
  return { x: from.x + Math.cos(angle) * len, y: from.y + Math.sin(angle) * len };
}
