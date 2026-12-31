import type { Handle } from "./commands";
import type { Point } from "./geometry";

/*
 * Where the resize handles of a selection box can be grabbed (TODO P1.2.5), in screen space.
 * Each zone reaches outside the box freely but only a little inside it, less the smaller the box
 * is on screen, so the middle of a small selection still moves it (Figma): at low zoom a
 * 60×60 layer is ~14 px wide, and centered 14 px corner squares and 8 px edge strips used to
 * cover all of it. Zones follow the box's rotation.
 */

/** How far a zone reaches outside the box, px. */
export const HANDLE_REACH = 7;
/** Edge strips reach this far outside (they're invisible; corners win where they overlap). */
const EDGE_REACH = 4;

/**
 * How far handles may reach into a box whose shorter side is `side` px on screen: up to the
 * full reach on big boxes; a quarter of the side, so at least half of it stays movable; nothing
 * on boxes under 10 px, which move from anywhere inside and resize from just outside.
 */
export function inwardReach(side: number): number {
  return side < 10 ? 0 : Math.min(HANDLE_REACH, side / 4);
}

const sub = (a: Point, b: Point): Point => ({ x: a.x - b.x, y: a.y - b.y });
const add = (a: Point, b: Point, k = 1): Point => ({ x: a.x + b.x * k, y: a.y + b.y * k });
function unit(v: Point, fallback: Point): Point {
  const len = Math.hypot(v.x, v.y);
  return len > 1e-9 ? { x: v.x / len, y: v.y / len } : fallback;
}

/**
 * Hit polygons of the 4 corner and 4 edge handles of the quad `corners` (nw, ne, se, sw on
 * screen). A corner's zone spans from `HANDLE_REACH` outside to the inward reach inside, along
 * both of its edges; an edge's strip spans its length, `EDGE_REACH` outside and at most as far
 * inside as the corners do.
 */
export function handleZones(corners: readonly Point[]): Record<Handle, Point[]> {
  const [nw, ne, se, sw] = corners as [Point, Point, Point, Point];
  // Directions along the box's own axes (screen y down); a flat box falls back to the screen's.
  const ux = unit(sub(ne, nw), unit(sub(se, sw), { x: 1, y: 0 }));
  const uy = unit(sub(sw, nw), unit(sub(se, ne), { x: -ux.y, y: ux.x }));
  const w = Math.hypot(ne.x - nw.x, ne.y - nw.y);
  const h = Math.hypot(sw.x - nw.x, sw.y - nw.y);
  const inner = inwardReach(Math.min(w, h));
  // Corner zone: c + a·dx + b·dy for a, b ∈ [−reach, inner], dx/dy pointing into the box.
  const corner = (c: Point, dx: Point, dy: Point): Point[] => [
    add(add(c, dx, -HANDLE_REACH), dy, -HANDLE_REACH),
    add(add(c, dx, inner), dy, -HANDLE_REACH),
    add(add(c, dx, inner), dy, inner),
    add(add(c, dx, -HANDLE_REACH), dy, inner),
  ];
  const neg = (p: Point): Point => ({ x: -p.x, y: -p.y });
  // Edge strip from a to b, `inward` pointing into the box.
  const edgeIn = Math.min(EDGE_REACH, inner);
  const edge = (a: Point, b: Point, inward: Point): Point[] => [add(a, inward, -EDGE_REACH), add(b, inward, -EDGE_REACH), add(b, inward, edgeIn), add(a, inward, edgeIn)];
  return {
    nw: corner(nw, ux, uy),
    ne: corner(ne, neg(ux), uy),
    se: corner(se, neg(ux), neg(uy)),
    sw: corner(sw, ux, neg(uy)),
    n: edge(nw, ne, uy),
    e: edge(ne, se, neg(ux)),
    s: edge(se, sw, neg(uy)),
    w: edge(sw, nw, ux),
  };
}

const RESIZE_CURSORS = ["ew-resize", "nwse-resize", "ns-resize", "nesw-resize"] as const;
/** Screen direction (degrees, y down) of each handle from the centre of an unrotated box. */
const HANDLE_ANGLE: Record<Handle, number> = { e: 0, se: 45, s: 90, sw: 135, w: 180, nw: 225, n: 270, ne: 315 };

/**
 * The resize cursor of a handle on the quad `corners` (nw, ne, se, sw on screen): its direction
 * turned with the box, to the nearest of the four double-arrow cursors (Figma: cursors follow the
 * layer's rotation).
 */
export function handleCursor(handle: Handle, corners: readonly Point[]): (typeof RESIZE_CURSORS)[number] {
  const [nw, ne] = corners as [Point, Point];
  const turn = (Math.atan2(ne.y - nw.y, ne.x - nw.x) * 180) / Math.PI;
  const a = (((HANDLE_ANGLE[handle] + turn) % 180) + 180) % 180;
  return RESIZE_CURSORS[Math.round(a / 45) % 4]!;
}
