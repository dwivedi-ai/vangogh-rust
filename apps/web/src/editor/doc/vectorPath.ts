import type { WindingRule } from "@vangogh/engine";
import type { Point } from "./geometry";

/*
 * Path math shared by vectors (P3.1): cubic Béziers with tight bounds, SVG path data parsing and
 * formatting. Mirrors `vangogh_geometry::path` in Rust (same element model, same number format) so
 * the canvas, export and the server agree on every path.
 */

export type PathEl =
  | { t: "M"; p: Point }
  | { t: "L"; p: Point }
  | { t: "C"; c1: Point; c2: Point; p: Point }
  | { t: "Z" };

export interface Cubic {
  p0: Point;
  p1: Point;
  p2: Point;
  p3: Point;
}

export interface Box {
  x: number;
  y: number;
  w: number;
  h: number;
}

const lerp = (a: Point, b: Point, t: number): Point => ({ x: a.x + (b.x - a.x) * t, y: a.y + (b.y - a.y) * t });

export function cubicAt(c: Cubic, t: number): Point {
  const mt = 1 - t;
  const a = mt * mt * mt;
  const b = 3 * mt * mt * t;
  const d = 3 * mt * t * t;
  const e = t * t * t;
  return { x: a * c.p0.x + b * c.p1.x + d * c.p2.x + e * c.p3.x, y: a * c.p0.y + b * c.p1.y + d * c.p2.y + e * c.p3.y };
}

/** The two halves of a cubic at `t` (de Casteljau). */
export function splitCubic(c: Cubic, t: number): [Cubic, Cubic] {
  const ab = lerp(c.p0, c.p1, t);
  const bc = lerp(c.p1, c.p2, t);
  const cd = lerp(c.p2, c.p3, t);
  const abc = lerp(ab, bc, t);
  const bcd = lerp(bc, cd, t);
  const m = lerp(abc, bcd, t);
  return [
    { p0: c.p0, p1: ab, p2: abc, p3: m },
    { p0: m, p1: bcd, p2: cd, p3: c.p3 },
  ];
}

function unitQuadraticRoots(a: number, b: number, c: number): number[] {
  const E = 1e-12;
  const out: number[] = [];
  if (Math.abs(a) < E) {
    if (Math.abs(b) > E) out.push(-c / b);
  } else {
    const disc = b * b - 4 * a * c;
    if (disc >= 0) {
      const s = Math.sqrt(disc);
      out.push((-b + s) / (2 * a), (-b - s) / (2 * a));
    }
  }
  return out.filter((t) => t > 0 && t < 1);
}

export function pointsBounds(pts: readonly Point[]): Box | null {
  if (!pts.length) return null;
  let x0 = Infinity;
  let y0 = Infinity;
  let x1 = -Infinity;
  let y1 = -Infinity;
  for (const p of pts) {
    x0 = Math.min(x0, p.x);
    y0 = Math.min(y0, p.y);
    x1 = Math.max(x1, p.x);
    y1 = Math.max(y1, p.y);
  }
  return { x: x0, y: y0, w: x1 - x0, h: y1 - y0 };
}

/** Tight bounds: end points plus the curve's extrema (not its control points). */
export function cubicBounds(c: Cubic): Box {
  const axis = (p0: number, p1: number, p2: number, p3: number) => {
    const a = p1 - p0;
    const b = p2 - p1;
    const d = p3 - p2;
    return unitQuadraticRoots(a - 2 * b + d, 2 * (b - a), a);
  };
  const ts = [...axis(c.p0.x, c.p1.x, c.p2.x, c.p3.x), ...axis(c.p0.y, c.p1.y, c.p2.y, c.p3.y)];
  return pointsBounds([c.p0, c.p3, ...ts.map((t) => cubicAt(c, t))])!;
}

export function unionBox(a: Box, b: Box): Box {
  const x = Math.min(a.x, b.x);
  const y = Math.min(a.y, b.y);
  return { x, y, w: Math.max(a.x + a.w, b.x + b.w) - x, h: Math.max(a.y + a.h, b.y + b.h) - y };
}

/** Path data number: ≤ 3 decimals, no trailing zeros, never "-0" (same as Rust `fmt_num`: halves round away from zero). */
export function fmtNum(v: number): string {
  const r = (Math.sign(v) * Math.round(Math.abs(v) * 1000)) / 1000;
  if (r === 0 || Object.is(r, -0)) return "0";
  return String(r);
}

/** SVG path data with absolute M/L/C/Z. */
export function toSvgD(els: readonly PathEl[]): string {
  const pt = (p: Point) => `${fmtNum(p.x)} ${fmtNum(p.y)}`;
  return els
    .map((e) => (e.t === "Z" ? "Z" : e.t === "C" ? `C${pt(e.c1)} ${pt(e.c2)} ${pt(e.p)}` : `${e.t}${pt(e.p)}`))
    .join(" ");
}

/** Parse SVG path data (`d`): every command, absolute and relative, with implicit repeats. Throws on bad data. */
export function parseSvgPath(d: string): PathEl[] {
  const s = d;
  let i = 0;
  const ws = () => {
    // Rust's `is_ascii_whitespace` (space, tab, LF, FF, CR) and commas: not \v or Unicode spaces.
    while (i < s.length && /[ \t\n\f\r,]/.test(s[i]!)) i++;
  };
  const peekCommand = (): string | null => {
    ws();
    const c = s[i];
    return c && /[A-Za-z]/.test(c) && c !== "e" && c !== "E" ? c : null;
  };
  const atNumber = () => {
    ws();
    return i < s.length && /[0-9.+-]/.test(s[i]!);
  };
  const num = (): number => {
    ws();
    const m = /^[+-]?(\d+\.?\d*|\.\d+)([eE][+-]?\d+)?/.exec(s.slice(i));
    if (!m) throw new Error(`expected a number at character ${i}`);
    i += m[0].length;
    const v = Number(m[0]);
    if (!Number.isFinite(v)) throw new Error(`number ${JSON.stringify(m[0])} is out of range`);
    return v;
  };
  const flag = (): boolean => {
    ws();
    const c = s[i];
    if (c !== "0" && c !== "1") throw new Error(`expected an arc flag (0 or 1) at character ${i}`);
    i++;
    return c === "1";
  };
  const out: PathEl[] = [];
  let cur: Point = { x: 0, y: 0 };
  let start: Point = { x: 0, y: 0 };
  let lastCubic: Point | null = null;
  let lastQuad: Point | null = null;
  let cmd: string | null = null;
  for (;;) {
    const c0 = peekCommand();
    if (c0) {
      i++;
      cmd = c0;
    } else if (i >= s.length) break;
    else if (!atNumber()) throw new Error(`unexpected character ${JSON.stringify(s[i])} at ${i}`);
    const c: string | null = cmd;
    if (!c) throw new Error("path data must start with a command (M)");
    if (!out.length && c !== "M" && c !== "m") throw new Error("path data must start with M");
    const rel: boolean = c === c.toLowerCase();
    const base = rel ? cur : { x: 0, y: 0 };
    const pt = (b: Point): Point => {
      const x = num();
      const y = num();
      return { x: b.x + x, y: b.y + y };
    };
    let cubicCtrl: Point | null = null;
    let quadCtrl: Point | null = null;
    switch (c.toUpperCase()) {
      case "M":
        cur = pt(base);
        start = cur;
        out.push({ t: "M", p: cur });
        cmd = rel ? "l" : "L";
        break;
      case "L":
        cur = pt(base);
        out.push({ t: "L", p: cur });
        break;
      case "H": {
        const x = num();
        cur = { x: rel ? cur.x + x : x, y: cur.y };
        out.push({ t: "L", p: cur });
        break;
      }
      case "V": {
        const y = num();
        cur = { x: cur.x, y: rel ? cur.y + y : y };
        out.push({ t: "L", p: cur });
        break;
      }
      case "C": {
        const c1 = pt(base);
        const c2 = pt(base);
        const p = pt(base);
        out.push({ t: "C", c1, c2, p });
        cubicCtrl = c2;
        cur = p;
        break;
      }
      case "S": {
        const c1 = lastCubic ? { x: 2 * cur.x - lastCubic.x, y: 2 * cur.y - lastCubic.y } : cur;
        const c2 = pt(base);
        const p = pt(base);
        out.push({ t: "C", c1, c2, p });
        cubicCtrl = c2;
        cur = p;
        break;
      }
      case "Q":
      case "T": {
        const q: Point = c.toUpperCase() === "Q" ? pt(base) : lastQuad ? { x: 2 * cur.x - lastQuad.x, y: 2 * cur.y - lastQuad.y } : cur;
        const p = pt(base);
        out.push({ t: "C", c1: lerp(cur, q, 2 / 3), c2: lerp(p, q, 2 / 3), p });
        quadCtrl = q;
        cur = p;
        break;
      }
      case "A": {
        const rx = num();
        const ry = num();
        const rot = num();
        const large = flag();
        const sweep = flag();
        const p = pt(base);
        arcToCubics(cur, p, rx, ry, rot, large, sweep, out);
        cur = p;
        break;
      }
      case "Z":
        out.push({ t: "Z" });
        cur = start;
        cmd = null;
        break;
      default:
        throw new Error(`unknown path command ${JSON.stringify(c)}`);
    }
    lastCubic = cubicCtrl;
    lastQuad = quadCtrl;
    if (cmd === null && !peekCommand() && atNumber()) throw new Error("numbers after Z need a command");
  }
  return out;
}

/** An SVG elliptical arc as cubics (SVG 1.1 implementation notes F.6), like the Rust version. */
function arcToCubics(p0: Point, p1: Point, rx0: number, ry0: number, rotDeg: number, large: boolean, sweep: boolean, out: PathEl[]) {
  let rx = Math.abs(rx0);
  let ry = Math.abs(ry0);
  if (Math.abs(p0.x - p1.x) < 1e-12 && Math.abs(p0.y - p1.y) < 1e-12) return;
  if (rx < 1e-12 || ry < 1e-12) {
    out.push({ t: "L", p: p1 });
    return;
  }
  const phi = (rotDeg * Math.PI) / 180;
  const sin = Math.sin(phi);
  const cos = Math.cos(phi);
  const dx = (p0.x - p1.x) / 2;
  const dy = (p0.y - p1.y) / 2;
  const x1 = cos * dx + sin * dy;
  const y1 = -sin * dx + cos * dy;
  const lambda = (x1 * x1) / (rx * rx) + (y1 * y1) / (ry * ry);
  if (lambda > 1) {
    const sq = Math.sqrt(lambda);
    rx *= sq;
    ry *= sq;
  }
  const numr = rx * rx * ry * ry - rx * rx * y1 * y1 - ry * ry * x1 * x1;
  const den = rx * rx * y1 * y1 + ry * ry * x1 * x1;
  let k = Math.sqrt(Math.max(0, numr / den));
  if (large === sweep) k = -k;
  const cx1 = (k * rx * y1) / ry;
  const cy1 = (-k * ry * x1) / rx;
  const cx = cos * cx1 - sin * cy1 + (p0.x + p1.x) / 2;
  const cy = sin * cx1 + cos * cy1 + (p0.y + p1.y) / 2;
  const angle = (ux: number, uy: number, vx: number, vy: number) => Math.atan2(ux * vy - uy * vx, ux * vx + uy * vy);
  const ux = (x1 - cx1) / rx;
  const uy = (y1 - cy1) / ry;
  const vx = (-x1 - cx1) / rx;
  const vy = (-y1 - cy1) / ry;
  const theta1 = angle(1, 0, ux, uy);
  let delta = angle(ux, uy, vx, vy);
  if (!sweep && delta > 0) delta -= 2 * Math.PI;
  else if (sweep && delta < 0) delta += 2 * Math.PI;
  const n = Math.max(1, Math.ceil(Math.abs(delta) / (Math.PI / 2)));
  const step = delta / n;
  const t = (4 / 3) * Math.tan(step / 4);
  const map = (x: number, y: number): Point => ({ x: cos * rx * x - sin * ry * y + cx, y: sin * rx * x + cos * ry * y + cy });
  for (let j = 0; j < n; j++) {
    const a0 = theta1 + step * j;
    const a1 = a0 + step;
    const c1 = map(Math.cos(a0) - t * Math.sin(a0), Math.sin(a0) + t * Math.cos(a0));
    const c2 = map(Math.cos(a1) + t * Math.sin(a1), Math.sin(a1) - t * Math.cos(a1));
    out.push({ t: "C", c1, c2, p: j + 1 === n ? p1 : map(Math.cos(a1), Math.sin(a1)) });
  }
}

/** Points along a cubic (including both ends). */
function flattenCubic(c: Cubic, steps = 16): Point[] {
  const out: Point[] = [];
  for (let i = 0; i <= steps; i++) out.push(cubicAt(c, i / steps));
  return out;
}

/** Polylines of a path, one per subpath (closed ones repeat their first point). */
export function pathPolylines(els: readonly PathEl[], steps = 16): Point[][] {
  const out: Point[][] = [];
  let cur: Point[] | null = null;
  let start: Point = { x: 0, y: 0 };
  let last: Point = { x: 0, y: 0 };
  for (const e of els) {
    if (e.t === "M") {
      cur = [e.p];
      out.push(cur);
      start = last = e.p;
    } else if (e.t === "L") {
      cur?.push(e.p);
      last = e.p;
    } else if (e.t === "C") {
      cur?.push(...flattenCubic({ p0: last, p1: e.c1, p2: e.c2, p3: e.p }, steps).slice(1));
      last = e.p;
    } else {
      cur?.push(start);
      last = start;
    }
  }
  return out;
}

export function distToSegment(p: Point, a: Point, b: Point): number {
  const dx = b.x - a.x;
  const dy = b.y - a.y;
  const len2 = dx * dx + dy * dy;
  const t = len2 ? Math.max(0, Math.min(1, ((p.x - a.x) * dx + (p.y - a.y) * dy) / len2)) : 0;
  return Math.hypot(p.x - (a.x + t * dx), p.y - (a.y + t * dy));
}

/** Whether `p` is inside the fill area of polylines (implicitly closed) under `rule`. */
export function insidePolylines(lines: readonly Point[][], p: Point, rule: WindingRule): boolean {
  let winding = 0;
  let crossings = 0;
  for (const line of lines) {
    const n = line.length;
    for (let i = 0; i < n; i++) {
      const a = line[i]!;
      const b = line[(i + 1) % n]!;
      if (a.y <= p.y !== b.y <= p.y) {
        const x = a.x + ((p.y - a.y) * (b.x - a.x)) / (b.y - a.y);
        if (x > p.x) {
          crossings++;
          winding += b.y > a.y ? 1 : -1;
        }
      }
    }
  }
  return rule === "evenodd" ? crossings % 2 === 1 : winding !== 0;
}
