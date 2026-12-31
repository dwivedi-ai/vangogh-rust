import type { NodeId, Rect } from "@vangogh/engine";
import { frameLike, takesLayers } from "./kinds";
import { insidePolygon, polygonPoints } from "./polygon";
import { insideEllipse } from "./shapePaths";
import { distanceToNetwork, drawnNetwork, insideNetworkFill } from "./vector";
import { firstOnTop, NO_OVERRIDES, nodeSize, paintChildren, rectsIntersect, toLocal, worldBounds, type Overrides, type Point, type SceneDoc } from "./geometry";
import { childIndex } from "./hitIndex";
import { isVisibleMask, masksOf } from "./masks";

/*
 * Hit testing and selection rules for the Move tool (doc 05). Pure functions over the document,
 * so they are unit-tested and later swapped for the Rust `vangogh-editor` R-tree without UI changes.
 */

const selectable = (doc: SceneDoc, id: NodeId): boolean => {
  const n = doc.get(id);
  return !!n && n.visible && !n.locked;
};

/** A boolean group's operands, like Rust's `booleans::outline`: children with an area (not hidden, not lines, not empty groups). */
function booleanOperands(doc: SceneDoc, id: NodeId): NodeId[] {
  return doc.children(id).filter((k) => {
    const n = doc.get(k);
    return !!n && n.visible && n.kind !== "line" && (n.kind !== "booleanOp" || booleanOperands(doc, k).length > 0);
  });
}

/** Whether page point `p` is inside a layer's area (its shape; a boolean group's combined area). */
export function areaContains(doc: SceneDoc, id: NodeId, p: Point, ov: Overrides = NO_OVERRIDES): boolean {
  const n = doc.get(id);
  if (!n || !n.visible) return false;
  if (n.kind === "booleanOp") {
    const hits = booleanOperands(doc, id).map((k) => areaContains(doc, k, p, ov));
    switch (n.boolean?.op ?? "union") {
      case "subtract":
        return !!hits[0] && !hits.slice(1).some(Boolean);
      case "intersect":
        return hits.length > 0 && hits.every(Boolean);
      case "exclude":
        return hits.filter(Boolean).length % 2 === 1;
      default:
        return hits.some(Boolean);
    }
  }
  const local = toLocal(doc, id, p, ov);
  if (!local) return false;
  const { w, h } = nodeSize(doc, id, ov);
  if (n.kind === "line") return false;
  if (n.kind === "vector") return insideNetworkFill(drawnNetwork({ vector: ov[id]?.vector ?? n.vector, size: { w, h } }), local);
  if (local.x < 0 || local.y < 0 || local.x > w || local.y > h) return false;
  if (n.kind === "polygon" || n.kind === "star") return insidePolygon(polygonPoints({ kind: n.kind, size: { w, h }, polygon: n.polygon }), local);
  // Ellipses, pies and rings (P3.2d).
  if (n.kind === "ellipse") return insideEllipse({ w, h }, ov[id]?.arc ?? n.arc, local);
  return true;
}

function hitNode(doc: SceneDoc, id: NodeId, p: Point, ov: Overrides, tol: number): NodeId[] | null {
  const n = doc.get(id);
  // Slices are export areas: picked in Layers, not on the canvas.
  if (!n || !n.visible || n.locked || n.kind === "slice") return null;
  if (n.kind === "booleanOp") {
    // The group is hit on its combined area; the topmost child under the point is the dive target.
    if (!areaContains(doc, id, p, ov)) return null;
    const kids = doc.children(id);
    for (let i = kids.length - 1; i >= 0; i--) {
      const k = kids[i]!;
      const kn = doc.get(k);
      if (kn && kn.visible && !kn.locked && areaContains(doc, k, p, ov)) return [id, k];
    }
    return [id];
  }
  const local = toLocal(doc, id, p, ov);
  if (!local) return null;
  const { w, h } = nodeSize(doc, id, ov);
  if (n.kind === "line") {
    // Lines are hit within a few pixels of the segment (0,0)–(w,0), or their stroke.
    const t = Math.max(tol, n.strokeWeight / 2);
    return Math.abs(local.y) <= t && local.x >= -t && local.x <= w + t ? [id] : null;
  }
  if (n.kind === "vector") {
    // Vectors are hit on their strokes (within a few pixels) and inside a visible fill (Figma).
    const net = drawnNetwork({ vector: n.vector, size: { w, h } });
    const t = Math.max(tol, n.strokes.some((p) => p.visible) ? n.strokeWeight / 2 : 0);
    if (local.x < -t || local.y < -t || local.x > w + t || local.y > h + t) return null;
    if (distanceToNetwork(net, local) <= t) return [id];
    return n.fills.some((p) => p.visible) && insideNetworkFill(net, local) ? [id] : null;
  }
  const inside = local.x >= 0 && local.y >= 0 && local.x <= w && local.y <= h;
  if (frameLike(n) && n.clipsContent && !inside) return null;
  const sub = hitChildren(doc, id, p, ov, tol);
  if (sub) return [id, ...sub];
  // Groups have no surface of their own: they are hit through their children.
  if (n.kind === "group" || !inside) return null;
  if (n.kind === "polygon" || n.kind === "star") return insidePolygon(polygonPoints({ kind: n.kind, size: { w, h }, polygon: n.polygon }), local) ? [id] : null;
  if (n.kind === "ellipse" && !insideEllipse({ w, h }, ov[id]?.arc ?? n.arc, local)) return null;
  return [id];
}

/** The index excludes locked layers and preview overrides. The context menu includes
 * locked layers in panel order, but clips to exactly the same masks as a canvas hit. */
function* pointChildren(doc: SceneDoc, parent: NodeId, p: Point, ov: Overrides, tol: number | "panel") {
  const panel = tol === "panel";
  const indexed = !panel && (ov === NO_OVERRIDES || Object.keys(ov).length === 0) ? childIndex(doc, parent) : null;
  const kids = indexed?.kids ?? paintChildren(doc, parent, ov);
  if (!kids.length) return;
  const masks = indexed?.masks ?? masksOf(doc, kids);
  const order = panel ? undefined : indexed?.candidates(p, tol);
  const count = order?.length ?? kids.length;
  const ascending = panel && firstOnTop(doc, parent, ov);
  for (let j = 0; j < count; j++) {
    const i = order ? order[j]! : ascending ? j : count - 1 - j;
    const k = kids[i]!;
    if (isVisibleMask(doc, k)) continue;
    const mask = masks[i];
    if (!mask || areaContains(doc, mask, p, ov)) yield k;
  }
}

function hitChildren(doc: SceneDoc, parent: NodeId, p: Point, ov: Overrides, tol: number): NodeId[] | null {
  for (const k of pointChildren(doc, parent, p, ov, tol)) {
    const sub = hitNode(doc, k, p, ov, tol);
    if (sub) return sub;
  }
  return null;
}

/**
 * The topmost visible, unlocked layer under a page point, as a path from the top-level layer down
 * to the deepest hit (reverse paint order; clipped frames and masks hide what's outside them).
 */
export function hitTest(doc: SceneDoc, pageId: NodeId, p: Point, ov: Overrides = NO_OVERRIDES, tolerance = 3): NodeId[] | null {
  return hitChildren(doc, pageId, p, ov, tolerance);
}

/**
 * Every visible layer whose box holds page point `p`, in Layers-panel order (each
 * layer before what's inside it) — Figma's right-click "Select layer ▸". Locked layers are
 * listed too; a clipping frame hides the parts of its children outside it.
 */
export function layersAt(doc: SceneDoc, pageId: NodeId, p: Point): NodeId[] {
  const out: NodeId[] = [];
  const visit = (parent: NodeId) => {
    for (const id of pointChildren(doc, parent, p, NO_OVERRIDES, "panel")) {
      const n = doc.get(id);
      if (!n || !n.visible) continue;
      const local = toLocal(doc, id, p, NO_OVERRIDES);
      const { w, h } = nodeSize(doc, id, NO_OVERRIDES);
      const inside = !!local && local.x >= 0 && local.y >= 0 && local.x <= w && local.y <= h;
      if (inside) out.push(id);
      if (frameLike(n) && n.clipsContent && !inside) continue;
      visit(id);
    }
  };
  visit(pageId);
  return out;
}

/** Depth a plain click selects at: children of a top-level frame (screens act as containers). */
function defaultDepth(doc: SceneDoc, path: readonly NodeId[]): number {
  // Instances act as one layer: their layers are reached by double-click or ⌘-click (Figma).
  const top = doc.get(path[0]!);
  return path.length > 1 && frameLike(top) && top!.kind !== "instance" ? 1 : 0;
}

/**
 * Which layer of a hit path a Move-tool click selects:
 * - ⌘/Ctrl (`deep`) → the deepest layer;
 * - a selected layer on the path (at or below the default depth) stays selected, so it can be dragged;
 * - siblings of the current selection are picked "in context" after diving into a container;
 * - otherwise the child of the top-level frame (or the top-level layer itself).
 */
export function pickTarget(doc: SceneDoc, path: readonly NodeId[], selection: readonly NodeId[], deep: boolean): NodeId {
  if (deep) return path[path.length - 1]!;
  const d = defaultDepth(doc, path);
  for (let i = path.length - 1; i >= d; i--) if (selection.includes(path[i]!)) return path[i]!;
  for (const s of selection) {
    const parent = doc.get(s)?.parent;
    const j = parent ? path.indexOf(parent) : -1;
    if (j >= 0 && j + 1 > d && j + 1 < path.length) return path[j + 1]!;
  }
  // The default never lands inside an instance: the outermost instance on the way stands for it.
  const inst = path.findIndex((id, i) => i < d && doc.get(id)?.kind === "instance");
  return path[inst >= 0 ? inst : d]!;
}

/** Double-click / Enter-like dive: the next layer below the selected one along the path. */
export function diveTarget(path: readonly NodeId[], selection: readonly NodeId[]): NodeId | null {
  for (let i = path.length - 2; i >= 0; i--) if (selection.includes(path[i]!)) return path[i + 1]!;
  return null;
}

/**
 * Layers a marquee selects among `scope`'s children: anything it touches, except frames, which
 * must be fully enclosed — otherwise the marquee reaches into them and picks their children.
 * With `contain` (Alt held) only fully enclosed layers are selected.
 */
export function marqueeHits(doc: SceneDoc, scope: NodeId, rect: Rect, ov: Overrides = NO_OVERRIDES, contain = false): NodeId[] {
  const out: NodeId[] = [];
  for (const id of doc.children(scope)) {
    if (!selectable(doc, id)) continue;
    const b = worldBounds(doc, id, ov);
    if (!rectsIntersect(rect, b)) continue;
    const enclosed = rect.x <= b.x && rect.y <= b.y && rect.x + rect.w >= b.x + b.w && rect.y + rect.h >= b.y + b.h;
    const box = doc.get(id);
    if (frameLike(box) && box!.kind !== "instance" && !enclosed && doc.children(id).length) out.push(...marqueeHits(doc, id, rect, ov, contain));
    else if (enclosed || !contain) out.push(id);
  }
  return out;
}

/**
 * Tab / ⇧Tab: the next / previous selectable sibling of each selected layer, in layers-panel
 * order (Tab goes down the list), wrapping around.
 */
export function siblingSelection(doc: SceneDoc, ids: readonly NodeId[], dir: 1 | -1): NodeId[] {
  const out: NodeId[] = [];
  for (const id of ids) {
    const parent = doc.get(id)?.parent;
    if (!parent) continue;
    // Panel order is reverse document order, independent of canvas stacking.
    const sibs = [...doc.children(parent)].reverse();
    const at = sibs.indexOf(id);
    let next = id;
    for (let step = 1; step < sibs.length; step++) {
      const cand = sibs[(at + dir * step + sibs.length * step) % sibs.length]!;
      if (selectable(doc, cand)) {
        next = cand;
        break;
      }
    }
    if (!out.includes(next)) out.push(next);
  }
  return out;
}

export function ancestorsOf(doc: SceneDoc, id: NodeId): NodeId[] {
  const out: NodeId[] = [];
  let p = doc.get(id)?.parent ?? null;
  while (p) {
    out.push(p);
    p = doc.get(p)?.parent ?? null;
  }
  return out;
}

/** Drop ids that are inside other selected ids (commands act on the outermost layers). */
export function topLevelIds(doc: SceneDoc, ids: readonly NodeId[]): NodeId[] {
  const set = new Set(ids);
  return ids.filter((id) => !ancestorsOf(doc, id).some((a) => set.has(a)));
}

/** Enter: select the children of the selection (falls back to the selection when it has none). */
export function childrenSelection(doc: SceneDoc, ids: readonly NodeId[]): NodeId[] {
  const kids = ids.flatMap((id) => doc.children(id).filter((c) => selectable(doc, c)));
  return kids.length ? kids : [...ids];
}

/** ⇧Enter: select the parents of the selection (pages are not selectable). */
export function parentSelection(doc: SceneDoc, ids: readonly NodeId[]): NodeId[] {
  const out: NodeId[] = [];
  for (const id of ids) {
    const p = doc.get(id)?.parent;
    const pn = p ? doc.get(p) : undefined;
    const next = pn && pn.kind !== "page" && pn.kind !== "document" ? pn.id : id;
    if (!out.includes(next)) out.push(next);
  }
  return out;
}

/** Shift-click: add or remove one layer. */
export function toggleInSelection(selection: readonly NodeId[], id: NodeId): NodeId[] {
  return selection.includes(id) ? selection.filter((s) => s !== id) : [...selection, id];
}

/**
 * ⇧-marquee (Figma, UF2.29): it toggles against the selection as it was when the drag started —
 * layers in the box that were selected leave the selection, the others join it.
 */
export function toggleMarquee(base: readonly NodeId[], hits: readonly NodeId[]): NodeId[] {
  const hit = new Set(hits);
  return [...base.filter((id) => !hit.has(id)), ...hits.filter((id) => !base.includes(id))];
}

/** Where moving sections can go: the container itself if it's a page or section, else the section or page around it. */
export function sectionHome(doc: SceneDoc, container: NodeId, moving: boolean): NodeId {
  if (!moving) return container;
  let cur = doc.get(container);
  while (cur && cur.kind !== "page" && cur.kind !== "section") cur = cur.parent ? doc.get(cur.parent) : undefined;
  return cur?.id ?? container;
}

/** The deepest visible, unlocked frame containing a page point: where new layers are created. */
export function containerAt(
  doc: SceneDoc,
  pageId: NodeId,
  p: Point,
  ov: Overrides = NO_OVERRIDES,
  exclude?: ReadonlySet<NodeId>,
  fit?: { w: number; h: number; keep?: NodeId | null },
): NodeId {
  // Figma (M13/C1): layers go into a frame only if they are smaller than it; the frame they are
  // already in (`keep`) still holds them.
  const tooSmall = (id: NodeId, w: number, h: number) => !!fit && id !== fit.keep && (w < fit.w || h < fit.h);
  const visit = (parent: NodeId): NodeId | null => {
    for (const id of pointChildren(doc, parent, p, ov, 0)) {
      const n = doc.get(id);
      if (!n || !n.visible || n.locked || exclude?.has(id) || (!takesLayers(n) && n.kind !== "group" && n.kind !== "section")) continue;
      const local = toLocal(doc, id, p, ov);
      if (!local) continue;
      const { w, h } = nodeSize(doc, id, ov);
      const inside = local.x >= 0 && local.y >= 0 && local.x <= w && local.y <= h;
      // Sections hold layers like frames do (P4.5c).
      const box = takesLayers(n) || n.kind === "section";
      if (box && (!inside || tooSmall(id, w, h))) continue;
      const deeper = visit(id);
      if (deeper) return deeper;
      if (box) return id;
    }
    return null;
  };
  return visit(pageId) ?? pageId;
}

const COMBINABLE = new Set(["rectangle", "ellipse", "polygon", "star", "line", "vector", "booleanOp"]);

/** Two or more shapes with one parent: they can become a boolean group. */
export function canCombine(doc: SceneDoc, ids: readonly NodeId[]): boolean {
  if (ids.length < 2) return false;
  const nodes = ids.map((id) => doc.get(id));
  if (nodes.some((n) => !n || !COMBINABLE.has(n.kind))) return false;
  return nodes.every((n) => n!.parent === nodes[0]!.parent);
}
