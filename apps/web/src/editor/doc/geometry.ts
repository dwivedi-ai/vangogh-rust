import { IDENTITY, apply, boundsOf, invert, multiply, type Affine, type Node, type NodeId, type Rect } from "@vangogh/engine";

/** What the editor needs from a document: `DocMirror` satisfies it, tests can fake it. */
/** Where a layer's stroke sits: its own setting, else Figma's default (centered on lines and vectors, inside otherwise). */
export function strokeAlignOf(n: Pick<Node, "kind" | "strokeStyle">): "inside" | "center" | "outside" {
  return n.strokeStyle?.align ?? (n.kind === "line" || n.kind === "vector" ? "center" : "inside");
}

/** Corner radius clamped the way Figma draws it (never more than half the short side). */
export function clampRadius(n: Pick<Node, "cornerRadius" | "size">): number {
  return Math.max(0, Math.min(n.cornerRadius, n.size.w / 2, n.size.h / 2));
}

export interface SceneDoc {
  get(id: NodeId): Node | undefined;
  children(id: NodeId): readonly NodeId[];
  /** Changes whenever the content does (a `DocMirror`'s); without it, the content never changes. */
  readonly revision?: number;
}

/** A local, uncommitted change drawn on top of the document (drag previews, scrubbing). */
export type NodeOverride = Partial<Pick<Node, "kind" | "arc" | "cornerSmoothing" | "layoutGrids" | "transform" | "size" | "opacity" | "cornerRadius" | "fills" | "strokes" | "strokeWeight" | "strokeStyle" | "text" | "page" | "blendMode" | "polygon" | "vector" | "effects" | "autoLayout" | "layout">> & {
  /** Hide the node while an in-place editor draws it instead. */
  editing?: boolean;
};

export type Overrides = Readonly<Record<NodeId, NodeOverride | undefined>>;

export const NO_OVERRIDES: Overrides = Object.freeze({});

export interface Point {
  x: number;
  y: number;
}

export interface Viewport {
  zoom: number;
  panX: number;
  panY: number;
}

export function effectiveNode(n: Node, o: NodeOverride | undefined): Node {
  if (!o) return n;
  const { editing: _editing, ...rest } = o;
  return { ...n, ...rest };
}

export function firstOnTop(doc: SceneDoc, parent: NodeId, ov: Overrides = NO_OVERRIDES): boolean {
  const n = doc.get(parent);
  return !!n && !!effectiveNode(n, ov[parent]).autoLayout?.reverseZ;
}

/** Back to front, including a preview's stacking change. Layout and the Layers panel use the original children. */
export function paintChildren(doc: SceneDoc, parent: NodeId, ov: Overrides = NO_OVERRIDES): readonly NodeId[] {
  const kids = doc.children(parent);
  return kids.length > 1 && firstOnTop(doc, parent, ov) ? [...kids].reverse() : kids;
}

const isScene = (n: Node | undefined): n is Node => !!n && n.kind !== "page" && n.kind !== "document";

/** Local → page transform, with previews applied along the ancestor chain. */
export function worldTransform(doc: SceneDoc, id: NodeId, ov: Overrides = NO_OVERRIDES): Affine {
  const chain: Affine[] = [];
  let cur = doc.get(id);
  while (isScene(cur)) {
    chain.push(ov[cur.id]?.transform ?? cur.transform);
    cur = cur.parent ? doc.get(cur.parent) : undefined;
  }
  return chain.reduceRight((acc, t) => multiply(acc, t), IDENTITY);
}

export function nodeSize(doc: SceneDoc, id: NodeId, ov: Overrides = NO_OVERRIDES): { w: number; h: number } {
  return ov[id]?.size ?? doc.get(id)?.size ?? { w: 0, h: 0 };
}

/** The node's four corners in page space (clockwise from its local origin). */
export function worldCorners(doc: SceneDoc, id: NodeId, ov: Overrides = NO_OVERRIDES): [Point, Point, Point, Point] {
  const m = worldTransform(doc, id, ov);
  const { w, h } = nodeSize(doc, id, ov);
  return [apply(m, 0, 0), apply(m, w, 0), apply(m, w, h), apply(m, 0, h)];
}

export function worldBounds(doc: SceneDoc, id: NodeId, ov: Overrides = NO_OVERRIDES): Rect {
  const { w, h } = nodeSize(doc, id, ov);
  return boundsOf(worldTransform(doc, id, ov), w, h);
}

export function unionRects(rects: readonly Rect[]): Rect | null {
  if (!rects.length) return null;
  let x0 = Infinity, y0 = Infinity, x1 = -Infinity, y1 = -Infinity;
  for (const r of rects) {
    x0 = Math.min(x0, r.x);
    y0 = Math.min(y0, r.y);
    x1 = Math.max(x1, r.x + r.w);
    y1 = Math.max(y1, r.y + r.h);
  }
  return { x: x0, y: y0, w: x1 - x0, h: y1 - y0 };
}

export function selectionBounds(doc: SceneDoc, ids: readonly NodeId[], ov: Overrides = NO_OVERRIDES): Rect | null {
  return unionRects(ids.filter((id) => isScene(doc.get(id))).map((id) => worldBounds(doc, id, ov)));
}

export function rectFromPoints(a: Point, b: Point): Rect {
  return { x: Math.min(a.x, b.x), y: Math.min(a.y, b.y), w: Math.abs(b.x - a.x), h: Math.abs(b.y - a.y) };
}

export function rectsIntersect(a: Rect, b: Rect): boolean {
  return a.x <= b.x + b.w && b.x <= a.x + a.w && a.y <= b.y + b.h && b.y <= a.y + a.h;
}

/** Page point → the node's local coordinates (null if its transform is degenerate). */
export function toLocal(doc: SceneDoc, id: NodeId, p: Point, ov: Overrides = NO_OVERRIDES): Point | null {
  const inv = invert(worldTransform(doc, id, ov));
  return inv ? apply(inv, p.x, p.y) : null;
}

/** A page-space vector expressed in a node's local axes (ignores translation). */
export function vectorToLocal(m: Affine, dx: number, dy: number): Point {
  const inv = invert({ ...m, e: 0, f: 0 });
  return inv ? apply(inv, dx, dy) : { x: dx, y: dy };
}

/** A page-space offset expressed in `id`'s parent space, i.e. what to add to its transform's e/f. */
export function parentDelta(doc: SceneDoc, id: NodeId, dx: number, dy: number, ov: Overrides = NO_OVERRIDES): Point {
  const parent = doc.get(id)?.parent;
  if (!parent || !isScene(doc.get(parent))) return { x: dx, y: dy };
  return vectorToLocal(worldTransform(doc, parent, ov), dx, dy);
}

export function translated(t: Affine, dx: number, dy: number): Affine {
  return { ...t, e: t.e + dx, f: t.f + dy };
}

export const screenToWorld = (v: Viewport, p: Point): Point => ({ x: (p.x - v.panX) / v.zoom, y: (p.y - v.panY) / v.zoom });
export const worldToScreen = (v: Viewport, p: Point): Point => ({ x: p.x * v.zoom + v.panX, y: p.y * v.zoom + v.panY });

export function rectToScreen(v: Viewport, r: Rect): Rect {
  return { x: r.x * v.zoom + v.panX, y: r.y * v.zoom + v.panY, w: r.w * v.zoom, h: r.h * v.zoom };
}

/** A layer's rotation as the panel shows it (Figma's convention): degrees, counter-clockwise positive, in (-180, 180]. */
export function rotationDegrees(t: Affine): number {
  const d = (-Math.atan2(t.b, t.a) * 180) / Math.PI;
  const r = d <= -180 ? d + 360 : d;
  return Math.abs(r) < 1e-9 ? 0 : r;
}

/** The layer's center in page space. */
export function worldCenter(doc: SceneDoc, id: NodeId, ov: Overrides = NO_OVERRIDES): Point {
  const { w, h } = nodeSize(doc, id, ov);
  return apply(worldTransform(doc, id, ov), w / 2, h / 2);
}

/**
 * The layer's local transform after turning it by `ccwDegrees` (counter-clockwise positive)
 * around a page-space pivot (default: its center). Mirrors the server's `node.rotate`.
 */
export function rotatedTransform(doc: SceneDoc, id: NodeId, ccwDegrees: number, pivot?: Point): Affine {
  const n = doc.get(id)!;
  const p = pivot ?? worldCenter(doc, id);
  const r = (-ccwDegrees * Math.PI) / 180;
  const cos = Math.cos(r);
  const sin = Math.sin(r);
  const turn: Affine = { a: cos, b: sin, c: -sin, d: cos, e: p.x - cos * p.x + sin * p.y, f: p.y - sin * p.x - cos * p.y };
  const world = multiply(turn, worldTransform(doc, id));
  const parentInv = n.parent && doc.get(n.parent) && doc.get(n.parent)!.kind !== "page" ? invert(worldTransform(doc, n.parent)) : IDENTITY;
  return multiply(parentInv ?? IDENTITY, world);
}
