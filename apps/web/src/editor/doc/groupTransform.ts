import { IDENTITY, invert, multiply, type Affine, type NodeId, type Rect } from "@vangogh/engine";
import { worldTransform, type SceneDoc } from "./geometry";

/*
 * Resizing a multi-selection (Figma): every layer keeps its place relative to the selection's
 * bounds and is resized by the same factors. Layers turned by a right angle swap the factors;
 * other rotations scale uniformly (their shape is kept). Dragging a handle through the opposite
 * edge flips: every layer is mirrored about the new bounds' centre, as ⇧H / ⇧V would.
 */

export interface GeometryItem {
  id: NodeId;
  transform: Affine;
  size: { w: number; h: number };
}

export function groupResize(doc: SceneDoc, ids: readonly NodeId[], from: Rect, to: Rect, flip: { x?: boolean; y?: boolean } = {}): GeometryItem[] {
  const sx = from.w > 0 ? to.w / from.w : 1;
  const sy = from.h > 0 ? to.h / from.h : 1;
  return ids.flatMap((id) => {
    const n = doc.get(id);
    if (!n) return [];
    const world = worldTransform(doc, id);
    const ox = to.x + (world.e - from.x) * sx;
    const oy = to.y + (world.f - from.y) * sy;
    const len = Math.hypot(world.a, world.b) || 1;
    const cos = world.a / len;
    const sin = world.b / len;
    let kx: number;
    let ky: number;
    if (Math.abs(sin) < 1e-6) [kx, ky] = [sx, sy];
    else if (Math.abs(cos) < 1e-6) [kx, ky] = [sy, sx];
    else kx = ky = Math.sqrt(sx * sy);
    const size = { w: Math.max(1, Math.round(n.size.w * kx * 100) / 100), h: Math.max(1, Math.round(n.size.h * ky * 100) / 100) };
    const parent = n.parent ? doc.get(n.parent) : undefined;
    const parentInv = parent && parent.kind !== "page" && parent.kind !== "document" ? (invert(worldTransform(doc, parent.id)) ?? IDENTITY) : IDENTITY;
    let placed: Affine = { ...world, e: ox, f: oy };
    if (flip.x) placed = mirror(placed, "x", to.x + to.w / 2);
    if (flip.y) placed = mirror(placed, "y", to.y + to.h / 2);
    const transform = multiply(parentInv, { ...placed, e: Math.round(placed.e * 100) / 100, f: Math.round(placed.f * 100) / 100 });
    return [{ id, transform, size }];
  });
}

const neg = (v: number) => -v || 0; // no -0 in documents

/** `m` mirrored about the vertical (`x`) or horizontal (`y`) page line at `at`. */
function mirror(m: Affine, axis: "x" | "y", at: number): Affine {
  return axis === "x" ? { ...m, a: neg(m.a), c: neg(m.c), e: 2 * at - m.e } : { ...m, b: neg(m.b), d: neg(m.d), f: 2 * at - m.f };
}
