import type { Guide, NodeId, Rect } from "@vangogh/engine";
import { frameLike } from "./kinds";
import { worldTransform, type SceneDoc } from "./geometry";

/*
 * Guides (P4.5a; Figma "Add guides to the canvas or frames"): lines a page keeps (from its origin,
 * across the whole canvas) or a top-level frame keeps (from its top-left, across the frame). The
 * rulers make and move them (`Rulers.tsx`); moves and resizes snap to them while they show.
 */

/** A guide where it is on the page: `at` is x for vertical guides, y for horizontal ones. */
export interface PlacedGuide {
  owner: NodeId;
  index: number;
  axis: "x" | "y";
  at: number;
  /** A frame guide's extent across (page); page guides run across the canvas. */
  span: [number, number] | null;
}

/** Top-level frames' guides need their frame upright (not rotated) to be lines on the page. */
function frameOrigin(doc: SceneDoc, id: NodeId): { x: number; y: number; w: number; h: number } | null {
  const n = doc.get(id);
  if (!n || !frameLike(n)) return null;
  const m = worldTransform(doc, id);
  if (Math.abs(m.b) > 1e-9 || Math.abs(m.c) > 1e-9) return null;
  return { x: m.e, y: m.f, w: n.size.w * m.a, h: n.size.h * m.d };
}

/** Every guide on a page: its own, then its top-level frames'. */
export function placedGuides(doc: SceneDoc, pageId: NodeId): PlacedGuide[] {
  const out: PlacedGuide[] = [];
  (doc.get(pageId)?.page?.guides ?? []).forEach((g, index) => out.push({ owner: pageId, index, axis: g.axis, at: g.offset, span: null }));
  for (const id of doc.children(pageId)) {
    const n = doc.get(id);
    if (!n?.visible || !n.guides?.length) continue;
    const o = frameOrigin(doc, id);
    if (!o) continue;
    n.guides.forEach((g, index) =>
      out.push({ owner: id, index, axis: g.axis, at: g.axis === "x" ? o.x + g.offset : o.y + g.offset, span: g.axis === "x" ? [o.y, o.y + o.h] : [o.x, o.x + o.w] }),
    );
  }
  return out;
}

/** The owner's guides as stored. */
export function guidesOf(doc: SceneDoc, owner: NodeId): Guide[] {
  const n = doc.get(owner);
  return (n?.kind === "page" ? n.page?.guides : n?.guides) ?? [];
}

/** An offset from `owner`'s origin for page coordinate `at`. */
export function ownerOffset(doc: SceneDoc, owner: NodeId, axis: "x" | "y", at: number): number {
  const n = doc.get(owner);
  if (!frameLike(n)) return at;
  const o = frameOrigin(doc, owner);
  return o ? at - (axis === "x" ? o.x : o.y) : at;
}

/** Guides as snap targets: zero-width (or zero-height) rects along each guide. */
export function guideTargets(doc: SceneDoc, pageId: NodeId): Rect[] {
  const far = 1e6;
  return placedGuides(doc, pageId).map((g) => {
    const [a, b] = g.span ?? [-far, far];
    return g.axis === "x" ? { x: g.at, y: a, w: 0, h: b - a } : { x: a, y: g.at, w: b - a, h: 0 };
  });
}

/** Nice ruler steps (page px between labelled ticks) so labels stay ~`minPx` screen px apart. */
export function rulerStep(zoom: number, minPx = 60): number {
  const raw = minPx / zoom;
  const pow = 10 ** Math.floor(Math.log10(raw));
  for (const k of [1, 2, 5, 10]) if (k * pow >= raw) return k * pow;
  return 10 * pow;
}
